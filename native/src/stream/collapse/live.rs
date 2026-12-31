//! Negotiate on the original pipes before consuming any input. The last
//! participant passes a duplicate of its *actual output* upstream. Only
//! the leader runs the chain. Everyone else waits for its exit code.
use super::*;
use crate::stream::rows::{self, Execution};
#[cfg(unix)]
use std::os::fd::AsFd;
#[cfg(windows)]
use std::os::windows::io::AsHandle;

struct Group {
    prev: Option<Channel>,
    next: Option<Channel>,
    execution: Option<Execution>,
    output: File,
}

fn prepare(args: &[String]) -> Option<Group> {
    if !platform::eligible() {
        return None;
    }
    let (mut prev, mut next) =
        if platform::sink() || rows::terminal(args) && platform::pipe_output() {
            (platform::incoming(), None)
        } else if platform::pipe_output() {
            // Listen and connect concurrently. A non-recs receiver only
            // delays the last process, and never sees negotiation traffic.
            std::thread::scope(|scope| {
                let outgoing = std::thread::Builder::new()
                    .spawn_scoped(scope, platform::outgoing)
                    .ok()?;
                let incoming = platform::incoming();
                Some((incoming, outgoing.join().ok()?))
            })?
        } else {
            return None;
        };
    if prev.is_none() && next.is_none() {
        return None;
    }
    let mut ops = vec![args.to_vec()];
    let output = if let Some(n) = &mut next {
        ops.extend(collect(n)?);
        descriptor::receive(n)?.0
    } else {
        #[cfg(unix)]
        let output = File::from(io::stdout().as_fd().try_clone_to_owned().ok()?);
        #[cfg(windows)]
        let output = File::from(io::stdout().as_handle().try_clone_to_owned().ok()?);
        output
    };
    let mut chain = vec!["chain".to_owned()];
    if let Some(p) = &mut prev {
        let buf = serde_json::to_vec(&ops).ok()?;
        if buf.len() > MAX_PLAN {
            return None;
        }
        p.set_read_timeout(None).ok()?;
        p.write_all(&(buf.len() as u32).to_le_bytes()).ok()?;
        p.write_all(&buf).ok()?;
        descriptor::send(p, &output, 0)?;
        // Once ready we may only fall back if the leader disconnects
        // before committing. There is no time limit on executing a chain.
        expect(p, b'C')?;
    } else {
        for op in ops {
            if chain.len() > 1 {
                chain.push("|".into());
            }
            let (cmd, flags) = op.split_first()?;
            if cmd != "chain" {
                chain.push(format!("recs-{cmd}"));
            }
            chain.extend_from_slice(flags);
        }
    }
    let execution = if prev.is_none() {
        if chain.iter().filter(|arg| *arg == "|").count() >= MAX_STAGES {
            return None;
        }
        Some(Execution::parse(chain)?)
    } else {
        None
    };
    Some(Group {
        prev,
        next,
        execution,
        output,
    })
}

pub(in crate::stream) fn run(args: &[String]) -> io::Result<Option<i32>> {
    let Some(mut g) = prepare(args) else {
        return Ok(None);
    };
    if let Some(n) = &mut g.next {
        n.write_all(b"C")?;
    }
    if std::env::var_os("RECS_TRACE_HANDOFF").is_some() {
        // Format first so concurrent participants share stderr safely.
        let line = format!(
            "recs-collapse pid={} leader={}\n",
            std::process::id(),
            g.prev.is_none()
        );
        let _ = io::stderr().write_all(line.as_bytes());
    }
    let result: io::Result<i32> = if let Some(mut prev) = g.prev {
        drop(g.output);
        let mut status = [1];
        // A leader killed by a signal cannot report a status.
        Ok(if prev.read_exact(&mut status).is_ok() {
            i32::from(status[0])
        } else {
            1
        })
    } else {
        let mut out = io::BufWriter::with_capacity(128 * 1024, g.output);
        (|| {
            let code = g.execution.unwrap().run(&mut out)?;
            out.flush()?;
            Ok(code)
        })()
    };
    let result = match result {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Ok(crate::report_error(e)),
        other => other,
    };
    if let Some(mut n) = g.next {
        let code = result.as_ref().copied().unwrap_or(141);
        n.write_all(&[code as u8])?;
    }
    result.map(Some)
}
