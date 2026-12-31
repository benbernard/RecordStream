//! No participant consumes stdin,
//! writes stdout or reports a speculative error before commitment.
#[cfg(unix)]
mod descriptor;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::{self as platform, self as descriptor, Channel, Output};
#[cfg(target_os = "macos")]
type Output = File;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(unix)]
type Channel = UnixStream;
#[cfg(target_os = "macos")]
use std::os::{fd::AsFd, unix::fs::FileExt};
#[cfg(target_os = "linux")]
mod live;
#[cfg(target_os = "linux")]
pub(super) use live::run;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
use super::Plan;
#[cfg(any(target_os = "macos", windows))]
use super::{parallel, Action, Verdict};
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
use std::{
    fs::File,
    io::{self, Read, Write},
};

#[cfg(any(target_os = "macos", windows))]
use std::{
    io::{Seek, SeekFrom},
    time::Duration,
};
#[cfg(any(target_os = "macos", windows))]
const MAX_BYTES: u64 = 512 << 20;
const MAX_STAGES: usize = 32;
const MAX_PLAN: usize = 8192;

// Admit only literal string assignments and simple numeric tests. No
// callbacks, dynamic paths, per-stage state or diagnostic side effects.
#[cfg(any(target_os = "macos", windows))]
fn field(args: &[String]) -> Option<&str> {
    let [cmd, expr] = args else { return None };
    if expr.len() > 200 {
        return None;
    }
    let expr = expr.trim();
    if cmd == "grep" && matches!(expr, "0" | "1") {
        return Some("");
    }
    let (key, rest) = expr.strip_prefix("{{")?.split_once("}}")?;
    if key.is_empty() || !key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
        return None;
    }
    let rest = rest.trim();
    match cmd.as_str() {
        "xform" => {
            let text = rest
                .strip_prefix('=')?
                .trim()
                .strip_prefix('"')?
                .strip_suffix('"')?;
            if !text
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b" _-".contains(&c))
            {
                return None;
            }
        }
        "grep" if rest.is_empty() => (),
        "grep" => {
            let n = ["==", "!=", ">=", "<=", ">", "<"]
                .into_iter()
                .find_map(|op| rest.strip_prefix(op))?
                .trim();
            if !n.bytes().all(|b| b.is_ascii_digit()) || n.parse::<u32>().ok()?.to_string() != n {
                return None;
            }
        }
        _ => return None,
    }
    Some(key)
}

#[cfg(any(target_os = "macos", windows))]
#[derive(Default)]
struct Batch {
    bytes: Vec<u8>,
    passed: usize,
    valid: bool,
}

#[cfg(any(target_os = "macos", windows))]
fn compile(stages: &[Vec<String>]) -> Option<(Plan, Vec<&str>)> {
    let mut keys = Vec::new();
    let mut actions = Vec::new();
    for args in stages {
        let key = field(args)?;
        if !key.is_empty() && !keys.contains(&key) {
            keys.push(key)
        }
        let step = super::snippet(&args[0], &args[1..], false)?;
        // Every key must exist exactly in every layout. A fuzzy lookup
        // would otherwise bind differently after a filter.
        let (Action::Xform(expr) | Action::Grep(expr, _)) = &step else {
            return None;
        };
        let mut row = crate::expr::Row::default();
        row.insert(key.to_owned(), 1.into());
        expr.run(&mut row)?;
        if !expr.bound() {
            return None;
        }
        actions.push(step);
    }
    let plan = Plan {
        actions,
        file: None,
        fast: false,
        typescript: false,
    };
    Some((plan, keys))
}
#[cfg(any(target_os = "macos", windows))]
fn process(
    plan: &Plan,
    keys: &[&str],
    cache: &mut crate::flat::Cache,
    data: &[u8],
    batch: &mut Batch,
) {
    batch.bytes.clear();
    batch.passed = 0;
    batch.valid = false;
    for line in data.split_inclusive(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        // A miss may teach a layout. Retry once before handing the
        // entire job back to the ordinary independent processes.
        let record = match cache.parse(line, false) {
            Some(r) => r,
            None => match cache.parse(line, false) {
                Some(r) => r,
                None => return,
            },
        };
        if keys.iter().any(|k| record.layout.index(k).is_none()) {
            return;
        }
        let Some(n) = plan.borrowed_chain(&record, &mut batch.bytes) else {
            return;
        };
        // Grep/xform never introduce a row after a filter. Thus
        // every stage before this high-water mark emitted a row.
        batch.passed = batch.passed.max(n);
        if batch.bytes.len() > 4 * parallel::STRIDE {
            return;
        }
    }
    batch.valid = true;
}
#[cfg(any(target_os = "macos", windows))]
fn evaluate(
    stages: &[Vec<String>],
    input: &File,
    base: u64,
    len: u64,
    output: &mut File,
) -> Option<usize> {
    let (plan, keys) = compile(stages)?;
    let mut passed = 0;
    let mut size = 0;
    let stride = parallel::STRIDE;
    let work = |cache: &mut crate::flat::Cache, data: &[u8], batch: &mut Batch| {
        process(&plan, &keys, cache, data, batch)
    };
    let mut sink = |batch: &mut Batch, _: &[u8]| {
        size += batch.bytes.len() as u64;
        if !batch.valid || size > MAX_BYTES {
            return Ok(Verdict::Stop(1));
        }
        output.write_all(&batch.bytes)?;
        passed = passed.max(batch.passed);
        Ok(Verdict::Next)
    };
    parallel::scope(
        crate::jobs::threads().min(1 + (len - base) as usize / stride),
        Some(input),
        stride,
        crate::flat::Cache::default,
        work,
        |engine| {
            let ended = engine.ranges(base, len, &mut sink)?;
            if ended.status.is_some() || len - ended.offset > 2 * stride as u64 {
                return Ok(false);
            }
            let mut tail = vec![0; (len - ended.offset) as usize];
            #[cfg(unix)]
            input.read_exact_at(&mut tail, ended.offset)?;
            #[cfg(windows)]
            {
                // Windows offset reads move the file pointer. Only this
                // independent description has been used by the workers.
                let mut reader = input;
                reader.seek(SeekFrom::Start(ended.offset))?;
                reader.read_exact(&mut tail)?;
            }
            let mut batch = Batch::default();
            work(&mut crate::flat::Cache::default(), &tail, &mut batch);
            Ok(matches!(sink(&mut batch, &tail)?, Verdict::Next))
        },
    )
    .ok()?
    .then_some(passed)
}

fn expect(s: &mut Channel, b: u8) -> Option<()> {
    let mut tag = [0];
    s.read_exact(&mut tag).ok()?;
    (tag[0] == b).then_some(())
}
fn collect(s: &mut Channel) -> Option<Vec<Vec<String>>> {
    let mut header = [0; 4];
    s.read_exact(&mut header).ok()?;
    let n = u32::from_le_bytes(header) as usize;
    if n > MAX_PLAN {
        return None;
    }
    let mut buf = vec![0; n];
    s.read_exact(&mut buf).ok()?;
    let stages: Vec<Vec<String>> = serde_json::from_slice(&buf).ok()?;
    if stages.is_empty() || stages.len() >= MAX_STAGES {
        return None;
    }
    Some(stages)
}

#[cfg(any(target_os = "macos", windows))]
struct Prepared {
    before: Option<Channel>,
    after: Option<Channel>,
    output: Output,
    code: i32,
}

#[cfg(any(target_os = "macos", windows))]
fn prepare(args: &[String]) -> Option<Prepared> {
    field(args)?;
    if !platform::eligible() {
        return None;
    }
    #[cfg(windows)]
    let mut file = platform::input()?;
    #[cfg(unix)]
    let mut file = {
        let input = File::from(io::stdin().as_fd().try_clone_to_owned().ok()?);
        let meta = input.metadata().ok()?;
        let source = meta.is_file();
        // Duplicating a pipe descriptor would itself violate exclusivity.
        if source {
            Some(input)
        } else {
            drop(input);
            None
        }
    };
    let mut before = if file.is_some() {
        None
    } else {
        Some(platform::incoming()?)
    };
    let mut after = if platform::sink() {
        None
    } else {
        Some(platform::outgoing()?)
    };
    if before.is_none() && after.is_none() {
        return None;
    }
    let mut ops = vec![args.to_vec()];
    if let Some(next) = &mut after {
        ops.extend(collect(next)?)
    }
    let mut final_offset = 0;
    let (output, passed) = if let Some(prev) = &mut before {
        let buf = serde_json::to_vec(&ops).ok()?;
        if buf.len() > MAX_PLAN {
            return None;
        }
        prev.write_all(&(buf.len() as u32).to_le_bytes()).ok()?;
        prev.write_all(&buf).ok()?;
        prev.set_read_timeout(Some(Duration::from_secs(30))).ok()?;
        descriptor::receive(prev)?
    } else {
        let f = file.as_mut()?;
        let meta = f.metadata().ok()?;
        let pos = f.stream_position().ok()?;
        let end = meta.len();
        final_offset = end;
        if pos >= end || end - pos > MAX_BYTES {
            return None;
        }
        let mut output = platform::create()?;
        #[cfg(windows)]
        let independent = platform::independent(f)?;
        #[cfg(windows)]
        let reader = &independent;
        #[cfg(unix)]
        let reader = &*f;
        let passed = evaluate(&ops, reader, pos, end, &mut output)?;
        let current = f.metadata().ok()?;
        if current.len() != end
            || meta.modified().ok()? != current.modified().ok()?
            || f.stream_position().ok()? != pos
        {
            return None;
        }
        output.rewind().ok()?;
        #[cfg(unix)]
        platform::seal(&output)?;
        #[cfg(windows)]
        let output = Output::publish(output)?;
        (output, passed)
    };
    if passed > ops.len() {
        return None;
    }
    let code = i32::from(args[0] == "grep" && passed == 0);
    if let Some(next) = &mut after {
        descriptor::send(next, &output, passed.saturating_sub(1))?;
        expect(next, b'R')?;
    } else {
        platform::reserve(&output)?;
    }
    if let Some(prev) = &mut before {
        // Ready is a promise. Only explicit commitment or closing the
        // channel can resolve it, even if the source is descheduled.
        prev.set_read_timeout(None).ok()?;
        prev.write_all(b"R").ok()?;
        expect(prev, b'C')?;
    } else {
        file.as_mut()?.seek(SeekFrom::Start(final_offset)).ok()?;
    }
    Some(Prepared {
        before,
        after,
        output,
        code,
    })
}

#[cfg(any(target_os = "macos", windows))]
pub(super) fn run(args: &[String], out: &mut impl Write) -> io::Result<Option<i32>> {
    let Some(mut p) = prepare(args) else {
        return Ok(None);
    };
    // No fallback after commit. Each participant stays alive until its
    // successor finishes, and returns its own result to the shell.
    if std::env::var_os("RECS_TRACE_HANDOFF").is_some() {
        let _ = writeln!(
            io::stderr(),
            "recs-collapse pid={} status={}",
            std::process::id(),
            p.code
        );
    }
    if let Some(next) = &mut p.after {
        next.write_all(b"C")?;
        next.set_read_timeout(None)?;
        expect(next, b'D').ok_or(io::ErrorKind::BrokenPipe)?;
    } else {
        #[cfg(unix)]
        io::copy(&mut p.output, out)?;
        #[cfg(windows)]
        p.output.emit(out)?;
        out.flush()?;
    }
    if let Some(prev) = &mut p.before {
        let _ = prev.write_all(b"D");
    }
    Ok(Some(p.code))
}
