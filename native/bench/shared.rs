//! Measurement harness only. Verified neighbors pass a sealed memfd
//! and a return pipe via SCM_RIGHTS at setup. Each slot has exactly one owner.
//! We deliberately restrict this to the benchmark schema and operations.
use super::{Action, Plan};
use crate::{expr::truth, flat::Cache, handoff, value::Value};
use std::{
    fs::File,
    io::{self, BufRead, Read, Write},
    mem::MaybeUninit,
    os::{
        fd::{AsFd, AsRawFd},
        unix::net::UnixStream,
    },
};

const RING: usize = 8;
const ROWS: usize = 256;
#[repr(C)]
struct Row {
    value: i64,
    start: u32,
    end: u32,
    len: u32,
    changed: u32,
    edit: [u8; 32],
    data: [u8; 768],
}
#[repr(C)]
struct Batch {
    count: u32,
    records: [Row; ROWS],
}

struct Mapping(*mut Batch);
impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: release the entire successful mapping exactly once.
        unsafe { libc::munmap(self.0.cast(), RING * size_of::<Batch>()) };
    }
}

fn invalid() -> io::Error {
    io::Error::other("outside shared ring benchmark contract")
}

use rustix::{
    fs::{fcntl_add_seals, memfd_create, MemfdFlags, SealFlags},
    net::{
        recvmsg, sendmsg, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags,
        SendAncillaryBuffer, SendAncillaryMessage, SendFlags,
    },
    pipe::{pipe_with, PipeFlags},
};

fn send(next: &UnixStream, ring: &File, ack: &File) -> Option<()> {
    let fds = [ring.as_fd(), ack.as_fd()];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(2))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !control.push(SendAncillaryMessage::ScmRights(&fds)) {
        return None;
    }
    (sendmsg(
        next,
        &[io::IoSlice::new(b"B")],
        &mut control,
        SendFlags::NOSIGNAL,
    )
    .ok()?
        == 1)
        .then_some(())
}

fn receive(prev: &UnixStream) -> Option<(File, File)> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(2))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut byte = [0];
    let msg = recvmsg(
        prev,
        &mut [io::IoSliceMut::new(&mut byte)],
        &mut control,
        RecvFlags::CMSG_CLOEXEC,
    )
    .ok()?;
    if msg.bytes != 1 || byte != *b"B" {
        return None;
    }
    let RecvAncillaryMessage::ScmRights(mut fds) = control.drain().next()? else {
        return None;
    };
    Some((File::from(fds.next()?), File::from(fds.next()?)))
}

fn prepare(
    prev: Option<&UnixStream>,
    next: Option<&UnixStream>,
    size: usize,
) -> Option<(File, Option<File>)> {
    let (file, mut release, ack) = if let Some(prev) = prev {
        let (file, ack) = receive(prev)?;
        (file, None, ack)
    } else {
        let file = File::from(
            memfd_create("recs-ring", MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING).ok()?,
        );
        file.set_len(size as u64).ok()?;
        fcntl_add_seals(&file, SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL).ok()?;
        let (rd, wr) = pipe_with(PipeFlags::CLOEXEC).ok()?;
        (file, Some(File::from(rd)), File::from(wr))
    };
    if let Some(next) = next {
        send(next, &file, &ack)?;
    } else {
        release = Some(ack);
    }
    Some((file, release))
}

impl Plan {
    pub(super) fn shared_bench(
        &self,
        config: &str,
        out: &mut impl Write,
    ) -> io::Result<Option<i32>> {
        let fused = config == "fused";
        let (mut upstream, mut downstream) = if fused {
            handoff::trace("ring=fused");
            (None, None)
        } else if config == "shared" {
            handoff::controls()
        } else {
            return Ok(None);
        };
        let first = upstream.is_none();
        let last = downstream.is_none();
        if !fused
            && ((first && last)
                || (first && !matches!(self.actions.first(), Some(Action::Xform(_)))))
        {
            return Ok(None);
        }
        let size = RING * size_of::<Batch>();
        let Some((file, mut release)) = prepare(upstream.as_ref(), downstream.as_ref(), size)
        else {
            return Ok(None);
        };
        // SAFETY: check the size after checking the permanent shrink seal.
        let seals = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GET_SEALS) };
        if seals < 0 || seals & libc::F_SEAL_SHRINK == 0 || file.metadata()?.len() < size as u64 {
            return Ok(None);
        }
        // SAFETY: the sealed memfd covers every batch. The trusted benchmark
        // uses one process per stage. A slot passes forward by socket byte
        // and returns to the producer only after the sink releases it.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if ptr == libc::MAP_FAILED || ptr.is_null() {
            return Ok(None);
        }
        let map = Mapping(ptr.cast());
        // Propagate readiness back from the sink before consuming any input.
        if let Some(next) = &mut downstream {
            let mut ready = [0];
            if next.read_exact(&mut ready).is_err() || ready != [1] {
                return Ok(None);
            }
        }
        if let Some(prev) = &mut upstream {
            if prev.write_all(&[1]).is_err() {
                return Ok(None);
            }
            handoff::trace("stdin=shared");
        }
        let mut cache = Cache::default();
        self.bind(br#"{"id":0,"team":"team-1","value":1}"#);
        let mut source = io::stdin().lock();
        let mut line = Vec::new();
        let mut emitted = false;
        for seq in 0usize.. {
            let slot = seq % RING;
            let mut token = [0];
            if let Some(prev) = &mut upstream {
                if let Err(error) = prev.read_exact(&mut token) {
                    if seq == 0 {
                        return Ok(None);
                    }
                    return Err(error);
                }
                if token == [255] {
                    break;
                }
                if token[0] as usize != slot {
                    return Err(invalid());
                }
            } else if !fused && seq >= RING {
                release.as_mut().unwrap().read_exact(&mut token)?;
                if token[0] as usize != slot {
                    return Err(invalid());
                }
            }
            // SAFETY: slot is in bounds, exclusively owned until publication.
            // All bit patterns are valid for these integers and byte arrays.
            let batch = unsafe { &mut *map.0.add(slot) };
            if first {
                batch.count = 0;
                for row in &mut batch.records {
                    line.clear();
                    if source.read_until(10, &mut line)? == 0 {
                        break;
                    }
                    let bytes = line.strip_suffix(b"\n").ok_or_else(invalid)?;
                    if bytes.len() > row.data.len() {
                        return Err(invalid());
                    }
                    row.data[..bytes.len()].copy_from_slice(bytes);
                    row.len = bytes.len() as u32;
                    let data = &row.data[..bytes.len()];
                    if seq == 0 && batch.count == 0 {
                        cache.parse(data, false);
                    }
                    let record = cache.parse(data, false).ok_or_else(invalid)?;
                    (row.start, row.end) = record.canonical_span("team").ok_or_else(invalid)?;
                    let Some(Value::Number(crate::value::Number::Int(n))) = record.get("value")
                    else {
                        return Err(invalid());
                    };
                    row.value = n.try_into().map_err(|_| invalid())?;
                    row.changed = 0;
                    batch.count += 1;
                }
                if batch.count == 0 {
                    if fused {
                        return Ok(Some(0));
                    }
                    downstream.as_mut().unwrap().write_all(&[255])?;
                    for _ in 0..seq.min(RING - 1) {
                        release.as_mut().unwrap().read_exact(&mut token)?;
                    }
                    return Ok(Some(0));
                }
            }
            for (i, action) in self.actions.iter().enumerate() {
                for row in &mut batch.records[..batch.count as usize] {
                    if row.len == 0 {
                        continue;
                    }
                    match action {
                        Action::Grep(expr, invert) => {
                            let result = expr
                                .evaluate(|key| (key == "value").then(|| Value::from(row.value)))
                                .ok_or_else(invalid)?;
                            if truth(&result.value) == *invert {
                                row.len = 0;
                                continue;
                            }
                        }
                        Action::Xform(expr) => {
                            let result = expr.evaluate(|_| None).ok_or_else(invalid)?;
                            let Some(("team", Value::String(s))) = result.change(expr) else {
                                return Err(invalid());
                            };
                            if s.len() > row.edit.len() {
                                return Err(invalid());
                            }
                            row.edit[..s.len()].copy_from_slice(s.as_bytes());
                            row.changed = s.len() as u32;
                        }
                        _ => return Err(invalid()),
                    }
                    emitted = true;
                    if last && i + 1 == self.actions.len() {
                        out.write_all(&row.data[..row.start as usize])?;
                        let s = std::str::from_utf8(&row.edit[..row.changed as usize])
                            .map_err(|_| invalid())?;
                        serde_json::to_writer(&mut *out, s)?;
                        out.write_all(&row.data[row.end as usize..row.len as usize])?;
                        out.write_all(b"\n")?;
                    }
                }
            }
            if fused {
                continue;
            }
            if let Some(next) = &mut downstream {
                next.write_all(&[slot as u8])?
            } else {
                release.as_mut().unwrap().write_all(&[slot as u8])?
            }
        }
        if let Some(next) = &mut downstream {
            next.write_all(&[255])?
        }
        Ok(Some(i32::from(
            !emitted && matches!(self.actions.last(), Some(Action::Grep(..))),
        )))
    }
}
