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

// A zero-length plan identifies a verified native neighbour that wants
// plain JSON. No operation string or descriptor is needed at this edge.
pub(in crate::stream) fn boundary() {
    if platform::eligible() {
        if let Some(mut prev) = platform::incoming() {
            let _ = prev.write_all(&0_u32.to_le_bytes());
        }
    }
}

fn expression(step: &Action) -> Option<&crate::expr::Expr> {
    match step {
        Action::Xform(e) | Action::Grep(e, _) if e.direct_keys() => Some(e),
        _ => None,
    }
}

fn prepare(original: &Plan, args: &[String]) -> Option<Group> {
    if !matches!(args[0].as_str(), "grep" | "xform") {
        return None;
    }
    if expression(&original.actions[0]).is_none() {
        boundary();
        return None;
    }
    if !platform::eligible() {
        return None;
    }
    // An upstream sort may spend minutes reading before it writes.
    // Start discovery on both links together so an idle input cannot
    // exhaust the downstream listener's deadline.
    let (mut prev, mut next) = if platform::sink() {
        (platform::incoming(), None)
    } else {
        let verify = platform::outgoing()?;
        std::thread::scope(|scope| {
            let outgoing = std::thread::Builder::new()
                .spawn_scoped(scope, verify)
                .ok()?;
            let incoming = platform::incoming();
            Some((incoming, Some(outgoing.join().ok()??)))
        })?
    };
    let mut ops = vec![args.to_vec()];
    if let Some(n) = &mut next {
        let following = collect(n)?;
        if following.is_empty() {
            next = None;
        } else {
            ops.extend(following);
        }
    }
    if prev.is_none() && next.is_none() {
        return None;
    }
    let (writer, reader) = if let Some(n) = &mut next {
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
        group_plan(&ops)?;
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
    let Some(mut g) = prepare(original, args) else {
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
        let (plan, keys) = group_plan(&g.ops).ok_or(io::ErrorKind::InvalidData)?;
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
            |cache, data, batch| {
                if let Some(keys) = &keys {
                    process(&plan, keys, cache, data, batch);
                } else {
                    general(&plan, data, batch);
                }
            },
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
        expression(&original.actions[0]).unwrap().bind_exact();
    }
    Ok(None)
}

fn group_plan(ops: &[Vec<String>]) -> Option<(Plan, Option<Vec<&str>>)> {
    if let Some((plan, keys)) = compile(ops) {
        return Some((plan, Some(keys)));
    }
    let mut actions = Vec::new();
    for args in ops {
        let (cmd, flags) = args.split_first()?;
        let action = super::super::snippet(cmd, flags, false)?;
        expression(&action)?.bind_exact();
        actions.push(action);
    }
    Some((
        Plan {
            actions,
            file: None,
            fast: false,
            typescript: false,
        },
        None,
    ))
}

// Keep one owned record across arbitrary scalar assignments. Preserve
// public number spelling at each logical pipe just as explicit chain does.
fn general(plan: &Plan, data: &[u8], batch: &mut Batch) {
    batch.valid = false;
    batch.bytes.clear();
    batch.passed = 0;
    for line in data.split_inclusive(|&b| b == b'\n') {
        // Scalar and array inputs can print warnings while decoding.
        // Their owner must be the only process to evaluate them.
        if line.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
            return;
        }
        let Some(mut row) = crate::json::decode(line, false) else {
            return;
        };
        if row.values().any(|v| {
            matches!(
                v,
                crate::value::Value::Array(_) | crate::value::Value::Object(_)
            )
        }) {
            return;
        }
        for (index, step) in plan.actions.iter().enumerate() {
            let expr = match step {
                Action::Grep(e, _) | Action::Xform(e) => e,
                _ => return,
            };
            if !expr.exact(&row) {
                return;
            }
            let Some(v) = expr.run(&mut row) else { return };
            if matches!(step,Action::Grep(_,inv) if crate::expr::truth(&v)==*inv) {
                break;
            }
            batch.passed = batch.passed.max(index + 1);
            if index + 1 == plan.actions.len() {
                if super::super::json(&mut batch.bytes, &row).is_none() {
                    return;
                }
            } else if plan.reread(&mut row, None).is_none() {
                return;
            }
        }
    }
    batch.valid = true;
}
