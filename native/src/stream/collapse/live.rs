//! Only the final public bytes travel from source to sink. On a layout
//! miss, resume independent processes at the first unpublished piece.
use super::*;
use std::os::fd::{AsFd, OwnedFd};

#[derive(Default)]
pub(in crate::stream) struct Resume {
    pub active: bool,
    pub started: bool,
    pub emitted: bool,
    pub rest: Vec<u8>,
    pub failure: Option<io::Error>,
}

struct Group {
    prev: Option<UnixStream>,
    next: Option<UnixStream>,
    ops: Vec<Vec<String>>,
    data: Option<File>,
}

fn prepare(args: &[String]) -> Option<Group> {
    field(args)?;
    if !platform::eligible() {
        return None;
    }
    let mut prev = platform::incoming();
    let mut next = if platform::sink() {
        None
    } else {
        Some(platform::outgoing()?)
    };
    if prev.is_none() && next.is_none() {
        return None;
    }
    let mut ops = vec![args.to_vec()];
    let (writer, reader) = if let Some(n) = &mut next {
        ops.extend(collect(n)?);
        (descriptor::receive(n)?.0, None)
    } else {
        let (w, r) = UnixStream::pair().ok()?;
        (
            File::from(OwnedFd::from(w)),
            Some(File::from(OwnedFd::from(r))),
        )
    };
    let data = if let Some(p) = &mut prev {
        let buf = serde_json::to_vec(&ops).ok()?;
        if buf.len() > MAX_PLAN {
            return None;
        }
        p.write_all(&(buf.len() as u32).to_le_bytes()).ok()?;
        p.write_all(&buf).ok()?;
        p.set_read_timeout(None).ok()?;
        descriptor::send(p, &writer, 0)?;
        expect(p, b'C')?;
        reader
    } else {
        compile(&ops)?;
        Some(writer)
    };
    Some(Group {
        prev,
        next,
        ops,
        data,
    })
}

pub(in crate::stream) fn run(
    original: &Plan,
    args: &[String],
    out: &mut impl Write,
    resume: &mut Resume,
) -> io::Result<Option<i32>> {
    let Some(mut g) = prepare(args) else {
        return Ok(None);
    };
    if let Some(n) = &mut g.next {
        n.write_all(b"C")?;
    }
    // How many stages saw any input, including the first rejecting filter.
    const FINISHED: u8 = 0;
    const RESUME: u8 = 1;
    const CLOSED: u8 = 2;
    let mut source_error = None;
    let (outcome, reached) = if let Some(prev) = &mut g.prev {
        if let Some(mut data) = g.data.take() {
            let mut buf = vec![0; 128 * 1024];
            loop {
                let n = data.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])?;
                out.flush()?;
            }
        }
        let mut result = [0; 2];
        prev.read_exact(&mut result)?;
        (result[0], result[1])
    } else {
        let (plan, keys) = compile(&g.ops).ok_or(io::ErrorKind::InvalidData)?;
        let mut input = File::from(io::stdin().as_fd().try_clone_to_owned()?);
        let watcher = input.try_clone()?;
        let ready = parallel::readiness(&watcher);
        let mut writer = g.data.take().unwrap();
        let mut reached = 0;
        let mut closed = false;
        let ended = parallel::scope(
            crate::jobs::threads(),
            None,
            parallel::STRIDE,
            crate::flat::Cache::default,
            |cache, data, batch| process(&plan, &keys, cache, data, batch),
            |engine| {
                engine.stream(
                    &mut input,
                    &ready,
                    vec![],
                    crate::jobs::grain(parallel::PIPE_PIECE),
                    |batch, _| {
                        if !batch.valid {
                            return Ok(Verdict::Handback);
                        }
                        if let Err(e) = writer.write_all(&batch.bytes) {
                            // The receiving process died before delivery.
                            // Propagate a real broken pipe through every
                            // upstream process, including idle participants.
                            closed = matches!(
                                e.kind(),
                                io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
                            );
                            return Err(e);
                        }
                        reached = reached.max(1 + batch.passed as u8);
                        Ok(Verdict::Next)
                    },
                    || Ok(()),
                )
            },
        );
        match ended {
            Ok(end) => {
                resume.rest = end.rest;
                resume.failure = end.failure;
                (if end.handback { RESUME } else { FINISHED }, reached)
            }
            Err(_) if closed => (CLOSED, reached),
            Err(e) => {
                // A failed source still sends final counts. Its successors
                // observed an ordinary EOF and must keep their own statuses.
                source_error = Some(e);
                (FINISHED, reached)
            }
        }
    };
    if let Some(n) = &mut g.next {
        // Once all data has been delivered, a peer exiting before the
        // bookkeeping message must not turn a successful stage into SIGPIPE.
        if let Err(e) = n.write_all(&[outcome, reached.saturating_sub(1)]) {
            if outcome == RESUME
                || !matches!(
                    e.kind(),
                    io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
                )
            {
                return Err(e);
            }
        }
    }
    if outcome == CLOSED {
        return Err(io::ErrorKind::BrokenPipe.into());
    }
    let retry = outcome == RESUME;
    let emitted = reached > 1;
    if std::env::var_os("RECS_TRACE_HANDOFF").is_some() {
        let _ = writeln!(
            io::stderr(),
            "recs-collapse pid={} resume={retry}",
            std::process::id()
        );
    }
    if let Some(e) = source_error {
        return Err(e);
    }
    if !retry {
        return Ok(Some(i32::from(args[0] == "grep" && !emitted)));
    }
    resume.active = true;
    resume.started = reached > 0;
    resume.emitted = emitted;
    // Earlier pieces only used exact keys. Preserve that first binding
    // when later input would otherwise make a fuzzy match.
    if resume.started {
        let key = field(args).unwrap();
        let mut row = crate::expr::Row::default();
        row.insert(key.to_owned(), 1.into());
        if let Action::Xform(expr) | Action::Grep(expr, _) = &original.actions[0] {
            expr.run(&mut row);
        }
    }
    Ok(None)
}
