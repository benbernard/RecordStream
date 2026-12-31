//! Measurement harness only. The launcher gives trusted children a sealed
//! fixed-size memfd and a return pipe. Each slot has exactly one owner.
//! We deliberately restrict this to the benchmark schema and operations.
use super::{Action, Plan};
use crate::{expr::truth, flat::Cache, handoff, value::Value};
use std::{
    fs::File,
    io::{self, BufRead, Read, Write},
    os::fd::AsRawFd,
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

impl Plan {
    pub(super) fn shared_bench(
        &self,
        config: &str,
        out: &mut impl Write,
    ) -> io::Result<Option<i32>> {
        let ids = config
            .split(',')
            .map(str::parse::<u32>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| invalid())?;
        let &[fd, stage, count, ack] = ids.as_slice() else {
            return Err(invalid());
        };
        let first = stage == 0;
        let last = stage + 1 == count;
        let [action] = &self.actions[..] else {
            return Ok(None);
        };
        let file = File::options()
            .read(true)
            .write(true)
            .open(format!("/proc/self/fd/{fd}"))?;
        let size = RING * size_of::<Batch>();
        // SAFETY: check the size after checking the permanent shrink seal.
        let seals = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GET_SEALS) };
        if seals < 0 || seals & libc::F_SEAL_SHRINK == 0 || file.metadata()?.len() < size as u64 {
            return Ok(None);
        }
        // SAFETY: the sealed memfd covers every batch. The trusted launcher
        // starts one process per stage. A slot passes forward by socket byte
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
        let mut release = if first || last {
            Some(
                File::options()
                    .read(first)
                    .write(last)
                    .open(format!("/proc/self/fd/{ack}"))?,
            )
        } else {
            None
        };
        let Some((mut upstream, mut downstream)) = handoff::controls(first, last) else {
            return Ok(None);
        };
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
        self.bind(br#"{"id":0,"team":"team-0","value":0}"#);
        let mut source = io::stdin().lock();
        let mut line = Vec::new();
        let mut emitted = false;
        for seq in 0usize.. {
            let slot = seq % RING;
            let mut token = [0];
            if let Some(prev) = &mut upstream {
                prev.read_exact(&mut token)?;
                if token == [255] {
                    break;
                }
                if token[0] as usize != slot {
                    return Err(invalid());
                }
            } else if seq >= RING {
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
                    downstream.as_mut().unwrap().write_all(&[255])?;
                    for _ in 0..seq.min(RING - 1) {
                        release.as_mut().unwrap().read_exact(&mut token)?;
                    }
                    return Ok(Some(0));
                }
            }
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
                if last {
                    out.write_all(&row.data[..row.start as usize])?;
                    let s = std::str::from_utf8(&row.edit[..row.changed as usize])
                        .map_err(|_| invalid())?;
                    serde_json::to_writer(&mut *out, s)?;
                    out.write_all(&row.data[row.end as usize..row.len as usize])?;
                    out.write_all(b"\n")?;
                }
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
            !emitted && matches!(action, Action::Grep(..)),
        )))
    }
}
