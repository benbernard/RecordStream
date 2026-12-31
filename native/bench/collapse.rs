//! Linux benchmark only. The last process runs a native, parallel stream
//! plan. Its peers keep their shell identities until it reports completion.
//! No input bytes are consumed until the prepare/commit round trip.
use super::Plan;
use crate::handoff;
use rustix::net::{
    recvmsg, sendmsg, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags,
};
use std::{
    fs::File,
    io::{self, IoSlice, IoSliceMut, Read, Write},
    mem::MaybeUninit,
    os::{fd::AsFd, unix::net::UnixStream},
    time::Duration,
};

// Never run supplied command lines, external programs or interpreter code.
// IDs cover the timed fixture and the two exit-status controls.
const OPS: [(&str, &str); 4] = [
    ("xform", r#"{{team}} = "checked""#),
    ("grep", "{{value}} > 0"),
    ("grep", "0"),
    ("xform", "{{x}} = 1 / {{value}}"),
];
fn receive(prev: &mut UnixStream) -> Option<(File, Vec<u8>)> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut len = [0];
    if recvmsg(
        &*prev,
        &mut [IoSliceMut::new(&mut len)],
        &mut control,
        RecvFlags::CMSG_CLOEXEC,
    )
    .ok()?
    .bytes
        != 1
        || !(1..32).contains(&len[0])
    {
        return None;
    }
    let RecvAncillaryMessage::ScmRights(mut fds) = control.drain().next()? else {
        return None;
    };
    let mut ops = vec![0; len[0] as usize];
    prev.read_exact(&mut ops).ok()?;
    Some((File::from(fds.next()?), ops))
}
fn send(next: &mut UnixStream, file: &File, ops: &[u8]) -> Option<()> {
    let fds = [file.as_fd()];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !control.push(SendAncillaryMessage::ScmRights(&fds)) {
        return None;
    }
    if sendmsg(
        &*next,
        &[IoSlice::new(&[ops.len() as u8])],
        &mut control,
        SendFlags::NOSIGNAL,
    )
    .ok()?
        != 1
    {
        return None;
    }
    next.write_all(ops).ok()
}
fn expect(s: &mut UnixStream, tag: u8) -> Option<()> {
    let mut byte = [0];
    s.read_exact(&mut byte).ok()?;
    (byte[0] == tag).then_some(())
}
fn setup(args: &[String]) -> Option<(Plan, File, Option<UnixStream>, Option<UnixStream>)> {
    let [op, expr] = args else { return None };
    let id = OPS.iter().position(|&(a, b)| op == a && expr == b)?;
    let (mut prev, mut next) = handoff::controls();
    if prev.is_none() && next.is_none() {
        return None;
    }
    for stream in prev.iter().chain(&next) {
        stream
            .set_read_timeout(Some(Duration::from_millis(500)))
            .ok()?;
        stream
            .set_write_timeout(Some(Duration::from_millis(500)))
            .ok()?;
    }
    let (file, mut ops) = if let Some(s) = &mut prev {
        receive(s)?
    } else {
        (
            File::from(io::stdin().as_fd().try_clone_to_owned().ok()?),
            vec![],
        )
    };
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    ops.push(id as u8);
    let mut words = vec!["chain".into()];
    for &id in &ops {
        let (name, code) = OPS.get(id as usize)?;
        if words.len() > 1 {
            words.push("|".into())
        }
        words.push(format!("recs-{name}"));
        words.push(code.to_string());
    }
    let mut plan = Plan::parse(&words, false)?;
    plan.borrow_chain = true;
    if let Some(s) = &mut next {
        send(s, &file, &ops)?;
        expect(s, b'R')?
    }
    if let Some(s) = &mut prev {
        s.write_all(b"R").ok()?;
        expect(s, b'C')?;
    }
    if let Some(s) = &mut next {
        s.write_all(b"C").ok()?
    }
    Some((plan, file, prev, next))
}

pub(super) fn run(args: &[String], out: &mut impl Write) -> io::Result<Option<i32>> {
    let Some((plan, file, mut prev, mut next)) = setup(args) else {
        return Ok(None);
    };
    if let Some(s) = &mut next {
        handoff::trace("chain=waiting");
        s.set_read_timeout(None)?;
        if expect(s, b'D').is_none() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        if let Some(s) = &mut prev {
            s.write_all(b"D")?;
        }
        return Ok(Some(0));
    }
    handoff::trace("chain=leader");
    let result = plan.run_source(args, out, Some(file))?;
    out.flush()?;
    if let Some(s) = &mut prev {
        s.write_all(b"D")?;
    }
    Ok(Some(result))
}
