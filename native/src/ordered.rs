//! Stateful streaming operations. A pipe may not be seekable, so retain a
//! rewindable copy for cases where a later value needs Perl semantics.
use crate::{
    compat,
    expr::{key, scalar, truth, Expr, Row},
    stream::{decode, keys},
};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Seek, Write},
    process::Stdio,
};
use tempfile::spooled_tempfile;

pub enum Flow {
    Next,
    Exit(i32),
}
pub type Operation = Box<dyn FnMut(Option<&[u8]>, &mut Vec<u8>) -> Option<Flow>>;
pub fn json(out: &mut Vec<u8>, row: &Row) -> Option<Flow> {
    sonic_rs::to_writer(&mut *out, row).ok()?;
    out.push(10);
    Some(Flow::Next)
}

pub fn run(op: Operation, args: &[String], out: &mut impl Write) -> io::Result<i32> {
    resume(op, args, out, io::stdin())
}

pub fn resume(
    mut op: Operation,
    args: &[String],
    out: &mut impl Write,
    source: impl Read + Send + 'static,
) -> io::Result<i32> {
    let mut history = spooled_tempfile(8 * 1024 * 1024);
    let mut input = BufReader::with_capacity(128 * 1024, source);
    if input.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
        input.consume(3);
    }
    let mut line = Vec::new();
    let mut bytes = Vec::new();
    let mut written = 0u64;
    loop {
        line.clear();
        let eof = input.read_until(10, &mut line)? == 0;
        if simdutf8::basic::from_utf8(&line).is_err() {
            eprintln!("recs: input is not valid UTF-8");
            return Ok(2);
        }
        history.write_all(&line)?;
        bytes.clear();
        let data = (!eof).then(|| line.strip_suffix(b"\n").unwrap_or(&line));
        let Some(flow) = op(data, &mut bytes) else {
            out.flush()?;
            history.rewind()?;
            let source = history.chain(input);
            if written == 0 {
                return compat::replay(args, source);
            }
            // Restore operation state without printing the committed prefix
            // twice. Read and write concurrently to avoid pipe backpressure.
            let mut child = compat::text(args)?
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            let mut pipe = child.stdin.take().unwrap();
            let mut response = child.stdout.take().unwrap();
            let sender = std::thread::spawn(move || io::copy(&mut { source }, &mut pipe));
            io::copy(&mut response.by_ref().take(written), &mut io::sink())?;
            io::copy(&mut response, out)?;
            let status = child.wait()?;
            if let Err(e) = sender
                .join()
                .map_err(|_| io::Error::other("input thread failed"))?
            {
                if e.kind() != io::ErrorKind::BrokenPipe {
                    return Err(e);
                }
            }
            return Ok(status.code().unwrap_or(1));
        };
        out.write_all(&bytes)?;
        written += bytes.len() as u64;
        if let Flow::Exit(code) = flow {
            return Ok(code);
        }
        if eof {
            return Ok(0);
        }
    }
}

fn options(args: &[String]) -> Vec<String> {
    args.iter()
        .flat_map(|a| {
            if a.starts_with("--") {
                if let Some((flag, v)) = a.split_once('=') {
                    return vec![flag.to_owned(), v.to_owned()];
                }
            }
            vec![a.clone()]
        })
        .collect()
}

fn select(args: &[String]) -> Option<Vec<String>> {
    let mut names = vec![];
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        if !matches!(flag.as_str(), "-k" | "--key" | "--keys") {
            return None;
        }
        names.extend(keys(args.next()?)?);
    }
    Some(names)
}

fn flatten(row: &mut Row, name: String, value: Value, depth: i32, sep: &str) -> Option<()> {
    if depth != 0 {
        match value {
            Value::Object(obj) => {
                for (k, v) in obj {
                    if !key(&k) {
                        return None;
                    }
                    flatten(
                        row,
                        format!("{name}{sep}{k}"),
                        v,
                        depth.saturating_sub(1),
                        sep,
                    )?;
                }
                return Some(());
            }
            Value::Array(arr) => {
                for (i, v) in arr.into_iter().enumerate() {
                    flatten(
                        row,
                        format!("{name}{sep}{i}"),
                        v,
                        depth.saturating_sub(1),
                        sep,
                    )?;
                }
                return Some(());
            }
            _ => {}
        }
    }
    row.insert(name, value);
    Some(())
}

fn transform(args: &[String]) -> Option<Operation> {
    let mut depth = 1;
    let mut sep = String::from("-");
    let mut fields = vec![];
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let arg = it.next()?;
        match flag.as_str() {
            "--depth" => depth = arg.parse().ok()?,
            "--separator" if !arg.contains(['/', '@', '\\']) => sep = arg.clone(),
            f => {
                let depth = match f {
                    "--key" | "-k" | "--field" | "-f" => depth,
                    "--deep" => -1,
                    _ => {
                        let n = f.strip_prefix('-')?.parse::<i32>().ok()?;
                        if !(1..=9).contains(&n) {
                            return None;
                        }
                        n
                    }
                };
                for k in keys(arg)? {
                    fields.push((k, depth));
                }
            }
        }
    }
    Some(records(move |mut row, out| {
        for (k, d) in &fields {
            let val = row.remove(k).unwrap_or(Value::Null);
            flatten(&mut row, k.clone(), val, *d, &sep)?;
        }
        json(out, &row)
    }))
}

fn records(mut apply: impl FnMut(Row, &mut Vec<u8>) -> Option<Flow> + 'static) -> Operation {
    Box::new(move |line, out| match line {
        Some(data) => apply(decode(data, false)?, out),
        None => Some(Flow::Next),
    })
}

fn top(args: &[String]) -> Option<Operation> {
    let mut n = 10;
    let mut fields = vec![];
    let mut sep = String::from("9t%7Oz%]");
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--key" | "-k" => fields.extend(keys(it.next()?)?),
            "--topn" | "-n" => n = it.next()?.parse::<i64>().ok()?,
            "--delimiter" => sep = it.next()?.clone(),
            _ => return None,
        }
    }
    if n == 0 {
        return None;
    }
    let mut seen = HashMap::new();
    Some(records(move |row, out| {
        let mut group = String::new();
        for k in &fields {
            group.push_str(&scalar(row.get(k).filter(|v| !v.is_null())?)?);
            group.push_str(&sep);
        }
        let count = seen.entry(group).or_insert(0i64);
        *count += 1;
        if *count <= n {
            json(out, &row)?;
        }
        Some(Flow::Next)
    }))
}

fn delta(args: &[String]) -> Option<Operation> {
    let fields = select(args)?;
    if fields.is_empty() {
        return None;
    }
    let mut previous: Option<Row> = None;
    Some(records(move |mut row, out| {
        if let Some(mut last) = previous.take() {
            for k in &fields {
                let next = row.entry(k).or_insert(Value::Null);
                let old = last.entry(k).or_insert(Value::Null);
                *old = if truth(next) && truth(old) {
                    next.as_i64()?.checked_sub(old.as_i64()?)?.into()
                } else {
                    Value::Null
                };
            }
            json(out, &last)?;
        }
        previous = Some(row);
        Some(Flow::Next)
    }))
}

fn normalize(args: &[String]) -> Option<Operation> {
    let (mut epoch, mut strict, mut field, mut threshold) = (false, false, None, None);
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "-e" | "--epoch" => epoch = true,
            "-s" | "--strict" => strict = true,
            "-k" | "--key" => field = Some(it.next()?.clone()),
            "-n" | "--threshold" => threshold = Some(it.next()?.parse::<i64>().ok()?),
            _ => return None,
        }
    }
    let (k, t) = (field?, threshold?);
    if !epoch || !key(&k) || t <= 0 {
        return None;
    }
    let mut prior = None;
    Some(records(move |mut row, out| {
        let time = row.get(&k)?.as_i64()?;
        let current = time / t * t;
        if strict || prior.is_none() || prior != current.checked_sub(t) {
            prior = Some(current);
        }
        row.insert(format!("n_{k}"), prior?.into());
        json(out, &row)
    }))
}

fn substream(args: &[String]) -> Option<Operation> {
    let mut begin = None;
    let mut end = None;
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let expr = Expr::parse(it.next()?, false)?;
        match flag.as_str() {
            "--begin" | "-b" => begin = Some(expr),
            "--end" | "-e" => end = Some(expr),
            _ => return None,
        }
    }
    let mut active = false;
    Some(Box::new(move |line, out| {
        let Some(line) = line else {
            return Some(Flow::Exit(i32::from(!active)));
        };
        let mut row = decode(line, false)?;
        if !active {
            active = match &begin {
                None => true,
                Some(expr) => truth(&expr.run(&mut row)?),
            };
        }
        if active {
            json(out, &row)?;
            if let Some(expr) = &end {
                if truth(&expr.run(&mut row)?) {
                    return Some(Flow::Exit(0));
                }
            }
        }
        Some(Flow::Next)
    }))
}

fn annotate(args: &[String]) -> Option<Operation> {
    let (code, opts) = args.split_last()?;
    let mut fields = select(opts)?;
    if fields.is_empty() {
        return None;
    }
    fields.sort();
    let expr = Expr::ordered(code)?;
    let dest = expr.dest()?.to_owned();
    if dest.contains('/') {
        return None;
    }
    let mut cache: HashMap<String, Value> = HashMap::new();
    Some(records(move |mut row, out| {
        let group = fields
            .iter()
            .map(|k| scalar(row.get(k)?))
            .collect::<Option<Vec<_>>>()?
            .join("\x1e");
        if let Some(v) = cache.get(&group) {
            row.insert(dest.clone(), v.clone());
        } else {
            // Perl's annotation executor only runs for previously unseen keys.
            let v = expr.run_at(&mut row, cache.len() as u64 + 1)?;
            cache.insert(group, v);
        }
        json(out, &row)
    }))
}

fn pivot(args: &[String]) -> Option<Operation> {
    let [flag, k] = args else {
        return None;
    };
    if !matches!(flag.as_str(), "-f" | "--field") || !key(k) {
        return None;
    }
    let k = k.clone();
    let mut columns: HashMap<String, usize> = HashMap::new();
    let mut rows = vec![];
    Some(Box::new(move |line, out| {
        if let Some(data) = line {
            let mut row = decode(data, false)?;
            let name = scalar(&row.remove(&k).unwrap_or(Value::Null))?;
            let n = columns.entry(name.clone()).or_default();
            if *n == rows.len() {
                rows.push(Row::new());
            }
            rows[*n].insert(name, Value::Object(row));
            *n += 1;
        } else {
            for row in rows.drain(..) {
                json(out, &row)?;
            }
        }
        Some(Flow::Next)
    }))
}

fn decollate(args: &[String]) -> Option<Operation> {
    let [flag, spec] = args else {
        return None;
    };
    if !matches!(flag.as_str(), "-d" | "--deaggregator") || spec.contains(':') {
        return None;
    }
    let fields = spec.split(',').map(str::to_owned).collect::<Vec<_>>();
    let (src, dest, sep) = match fields.as_slice() {
        [op, k, d] if op == "unarray" => (k.clone(), d.clone(), None),
        [op, k, s, d] if op == "split" && !s.starts_with('/') && !s.is_empty() => {
            (k.clone(), d.clone(), Some(s.clone()))
        }
        _ => return None,
    };
    if !key(&src) || !key(&dest) {
        return None;
    }
    Some(records(move |mut row, out| {
        let values = match &sep {
            None => row.get(&src)?.as_array()?.clone(),
            Some(sep) => {
                let text = row.get(&src)?.as_str()?;
                if text.is_empty() {
                    return Some(Flow::Next);
                }
                text.split(sep).map(Value::from).collect()
            }
        };
        for value in values {
            row.insert(dest.clone(), value);
            json(out, &row)?;
        }
        Some(Flow::Next)
    }))
}

// The DB file is Perl's left-hand side. Within a key, matches retain DB
// order. Multiple unmatched DB keys are emitted in Perl hash order, so that
// case requires the original runtime to resolve the final ordering.
fn join(args: &[String]) -> Option<Operation> {
    let (mut left, mut right, mut accumulate) = (false, false, false);
    let mut fields = vec![];
    for arg in args {
        match arg.as_str() {
            "--outer" => {
                left = true;
                right = true;
            }
            "--left" => left = true,
            "--right" => right = true,
            "--inner" => {}
            "--accumulate-right" => accumulate = true,
            s if !s.starts_with('-') => fields.push(s),
            _ => return None,
        }
    }
    let [input, db, path] = fields.as_slice() else {
        return None;
    };
    let input = keys(input)?;
    let db = keys(db)?;
    if !std::path::Path::new(path).is_file() {
        return None;
    }
    fn group(row: &Row, fields: &[String]) -> Option<String> {
        Some(
            fields
                .iter()
                .map(|k| scalar(row.get(k)?))
                .collect::<Option<Vec<_>>>()?
                .join("\x1e"),
        )
    }
    let mut lookup: HashMap<String, Vec<Row>> = HashMap::new();
    for (i, line) in BufReader::new(std::fs::File::open(path).ok()?)
        .split(10)
        .enumerate()
    {
        let line = line.ok()?;
        let bytes = if i == 0 {
            line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&line)
        } else {
            &line
        };
        let row = decode(bytes, false)?;
        lookup.entry(group(&row, &db)?).or_default().push(row);
    }
    let mut seen = std::collections::HashSet::new();
    Some(Box::new(move |line, out| {
        if let Some(line) = line {
            let row = decode(line, false)?;
            let k = group(&row, &input)?;
            if let Some(matches) = lookup.get_mut(&k) {
                for item in matches {
                    if accumulate {
                        for (name, value) in &row {
                            item.entry(name).or_insert_with(|| value.clone());
                        }
                    } else {
                        let mut merged = row.clone();
                        merged.extend(item.clone());
                        json(out, &merged)?;
                    }
                }
                if left && !accumulate {
                    seen.insert(k);
                }
            } else if right {
                json(out, &row)?;
            }
        } else if left {
            let mut remaining = lookup.iter().filter(|(name, _)| !seen.contains(*name));
            if let Some((_, rows)) = remaining.next() {
                if remaining.next().is_some() {
                    return None;
                }
                for row in rows {
                    json(out, row)?;
                }
            }
        }
        Some(Flow::Next)
    }))
}

// Context selection must be serial, including overlaps. Perl queues a
// forced trailing row again when it is in the next match's leading context.
fn ordered_snippet(cmd: &str, opts: &[String]) -> Option<Operation> {
    use std::collections::VecDeque;
    let (mut after, mut before, mut context) = (0usize, 0usize, 0usize);
    let mut invert = false;
    let mut code = None;
    let mut diagnostic = String::new();
    let mut it = opts.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-e" if code.is_none() => code = Some(it.next()?),
            "-v" if cmd == "grep" => invert = true,
            "-d" | "--diagnostic" if cmd == "assert" => diagnostic = it.next()?.clone(),
            s if cmd == "grep"
                && (s.starts_with("-A") || s.starts_with("-B") || s.starts_with("-C")) =>
            {
                let count = if s.len() == 2 {
                    it.next()?.as_str()
                } else {
                    &s[2..]
                };
                let n = count.parse().ok()?;
                match s.as_bytes()[1] {
                    b'A' => after = n,
                    b'B' => before = n,
                    _ => context = n,
                }
            }
            s if !s.starts_with('-') && code.is_none() => code = Some(a),
            _ => return None,
        }
    }
    if context > 0 {
        after = context;
        before = context;
    }
    let code = code?.clone();
    let expr = Expr::ordered(&code)?;
    let cmd = cmd.to_owned();
    let mut previous = VecDeque::new();
    let mut forced = 0;
    let mut seen = false;
    let mut number = 0;
    Some(Box::new(move |line, out| {
        let Some(data) = line else {
            return Some(Flow::Exit(i32::from(cmd == "grep" && !seen)));
        };
        number += 1;
        let mut row = decode(data, false)?;
        let result = expr.run_at(&mut row, number)?;
        match cmd.as_str() {
            "grep" if truth(&result) == invert => {
                if forced > 0 {
                    json(out, &row)?;
                    forced -= 1;
                }
                if before > 0 {
                    if previous.len() == before {
                        previous.pop_front();
                    }
                    previous.push_back(row);
                }
                Some(Flow::Next)
            }
            "grep" => {
                for r in previous.drain(..) {
                    json(out, &r)?;
                }
                seen = true;
                forced = after;
                json(out, &row)
            }
            "eval" => {
                out.extend_from_slice(scalar(&result)?.as_bytes());
                out.push(10);
                Some(Flow::Next)
            }
            "assert" if !truth(&result) => {
                eprintln!("Assertion failed! {diagnostic}\nExpression: « {code} »\nFilename: -\nLine: {number}");
                Some(Flow::Exit(255))
            }
            _ => json(out, &row),
        }
    }))
}

pub fn parse(args: &[String]) -> Option<Operation> {
    let cmd = args[0].as_str();
    let opts = &args[1..];
    match cmd {
        "toptable" => crate::pivot::parse(opts),
        "join" => join(opts),
        "fromapache" | "fromxferlog" => crate::logs::parse(cmd, opts),
        "delta" => delta(&options(opts)),
        "flatten" => transform(&options(opts)),
        "topn" => top(&options(opts)),
        "normalizetime" => normalize(&options(opts)),
        "substream" => substream(opts),
        "annotate" => annotate(opts),
        "stream2table" => pivot(opts),
        "decollate" => decollate(opts),
        "grep" | "xform" | "eval" | "assert" => ordered_snippet(cmd, opts),
        "fromcsv" | "fromsplit" | "tocsv" => crate::delimited::parse(cmd, &options(opts)),
        _ => crate::text::parse(cmd, opts),
    }
}
