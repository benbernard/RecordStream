use crate::expr::{key, scalar, truth, Expr, Row};
use crate::value::Value;
use rayon::prelude::*;
use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
};

/// Do not keep a complete record in the output buffer while the next
/// input line may block. Flush once per input chunk, not per record.
pub fn before_line(reader: &BufReader<impl Read>, out: &mut impl Write) -> io::Result<()> {
    let pending = reader.buffer();
    if !pending.ends_with(b"\n") && memchr::memchr(10, pending).is_none() {
        out.flush()?;
    }
    Ok(())
}

enum Action {
    Grep(Expr, bool),
    Eval(Expr),
    Xform(Expr),
    Input {
        csv: bool,
        fields: Vec<String>,
        delimiter: u8,
        order: Vec<usize>,
    },
    Csv(Vec<String>, u8, bool),
    Join(String, HashMap<String, Vec<Row>>),
    Array,
}

// Keep the valid prefix with the first error. Re-evaluating the block on
// the reporting thread can change a scalar reference's address and even
// turn a previously failing expression into a successful one.
struct Chunk<'a> {
    bytes: Vec<u8>,
    failure: Option<(&'a [u8], Option<&'static str>)>,
}
impl Chunk<'_> {
    fn emit(self, out: &mut impl Write, emitted: &mut bool, fast: bool) -> io::Result<Option<i32>> {
        *emitted |= !self.bytes.is_empty();
        out.write_all(&self.bytes)?;
        Ok(self.failure.map(|(line, error)| {
            crate::json::take_operand_error();
            if let Some(message) = error {
                crate::json::operand_error(message);
            }
            crate::json::invalid(line, fast)
        }))
    }
}

pub struct Plan {
    actions: Vec<Action>,
    pub(crate) file: Option<String>,
    fast: bool,
    pub typescript: bool,
}

pub fn keys(s: &str) -> Option<Vec<String>> {
    Some(s.split(',').map(str::to_owned).collect())
}

fn snippet(cmd: &str, args: &[String], fast: bool) -> Option<Action> {
    let (invert, code) = match args {
        [code] => (false, code),
        [flag, code] if cmd == "grep" && flag == "-v" => (true, code),
        [flag, code] if flag == "-e" => (false, code),
        _ => return None,
    };
    if code.starts_with('-') && !fast && !code[1..].starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let mut code = code.trim();
    if !fast {
        // Constant, side-effect-free statements before a predicate or
        // after a transform assignment do not affect the emitted record.
        if let Some((_, next)) = code
            .split_once(';')
            .filter(|(first, _)| first.trim() == "1")
        {
            if !next.trim().is_empty() {
                code = next.trim();
            }
        }
        if cmd == "xform" {
            if let Some((body, last)) = code.trim_end_matches(';').rsplit_once(';') {
                if last.trim() == "1" {
                    code = body.trim();
                }
            }
        }
    }
    let expr = Expr::parse(code, fast)?;
    match cmd {
        "grep" => Some(Action::Grep(expr, invert)),
        "eval" => Some(Action::Eval(expr)),
        "xform" => Some(Action::Xform(expr)),
        _ => None,
    }
}

fn action(cmd: &str, args: &[String], fast: bool) -> Option<Action> {
    match cmd {
        "fromcsv" | "fromsplit" | "tocsv" if !fast => {
            let mut fields = vec![];
            let mut delim = b',';
            let mut header = true;
            let mut it = args.iter();
            while let Some(arg) = it.next() {
                match arg.as_str() {
                    "-k" | "--key" => fields.extend(keys(it.next()?)?),
                    "-d" | "--delim" => {
                        let s = it.next()?;
                        if s.len() != 1 || !matches!(s.as_bytes()[0], b',' | b';' | b'\t' | b':') {
                            return None;
                        }
                        delim = s.as_bytes()[0];
                    }
                    "--noheader" | "--nh" if cmd == "tocsv" => header = false,
                    _ => return None,
                }
            }
            // This tight loop uses direct field names. Let the general
            // delimited reader bind key groups and paths before any input.
            if !fields.iter().all(|k| key(k)) {
                return None;
            }
            if cmd == "tocsv" {
                if fields.is_empty() {
                    return None;
                }
                Some(Action::Csv(fields, delim, header))
            } else {
                let mut order = vec![];
                if fields.len() <= 32
                    && !fields
                        .iter()
                        .enumerate()
                        .any(|(i, k)| k == "0" || fields[..i].contains(k))
                {
                    order.extend(0..fields.len());
                    order.sort_unstable_by_key(|&i| &fields[i]);
                }
                Some(Action::Input {
                    order,
                    csv: cmd == "fromcsv",
                    fields,
                    delimiter: delim,
                })
            }
        }
        "join" if !fast => {
            let [left, right, file] = args else {
                return None;
            };
            if !key(left) || !key(right) {
                return None;
            }
            let mut db: HashMap<String, Vec<Row>> = HashMap::new();
            // Only an ordinary file can be probed here. Leave a FIFO
            // unopened for the ordered join which must consume it once.
            if !std::path::Path::new(file).is_file() {
                return None;
            }
            let f = File::open(file).ok()?;
            for line in BufReader::new(f).split(b'\n') {
                let mut row = decode(&line.ok()?, false)?;
                // Like the ordered join, Perl takes a reference to both
                // keys before merging, so absent keys become explicit nulls.
                if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
                    && !row.contains_key(right)
                {
                    row.insert(right.clone(), Value::Null);
                }
                db.entry(scalar(row.get(right).unwrap_or(&Value::Null))?)
                    .or_default()
                    .push(row);
            }
            Some(Action::Join(left.clone(), db))
        }
        "tojsonarray" if !fast && args.is_empty() => Some(Action::Array),
        _ => snippet(cmd, args, fast),
    }
}

pub use crate::json::decode;

fn json(out: &mut Vec<u8>, row: &Row) -> Option<()> {
    crate::value::write_row(out, row).ok()?;
    out.push(b'\n');
    Some(())
}

// Fast path for named, unquoted fields. Require the exact field count and
// check all strings before writing anything. Otherwise the general importer
// handles quoting, omitted names, whitespace, escapes and irregular rows.
fn simple_input(
    line: &[u8],
    fields: &[String],
    order: &[usize],
    sep: u8,
    csv: bool,
    out: &mut Vec<u8>,
) -> bool {
    if order.is_empty()
        || line.is_empty()
        || memchr::memchr2(b'"', b'\\', line).is_some()
        || (!line.is_ascii() && simdutf8::basic::from_utf8(line).is_err())
    {
        return false;
    }
    let mut ranges = [&[][..]; 32];
    let mut start = 0;
    let mut n = 0;
    for end in memchr::memchr_iter(sep, line).chain(std::iter::once(line.len())) {
        let v = &line[start..end];
        if n == fields.len()
            || v.iter().copied().min().is_some_and(|b| b < 32)
            || (csv && (v.first() == Some(&b' ') || v.last() == Some(&b' ')))
        {
            return false;
        }
        ranges[n] = v;
        n += 1;
        start = end + 1;
    }
    if n != fields.len() {
        return false;
    }
    out.push(b'{');
    for (i, &j) in order.iter().enumerate() {
        if i != 0 {
            out.push(b',');
        }
        out.push(b'"');
        out.extend_from_slice(fields[j].as_bytes());
        out.extend_from_slice(b"\":\"");
        out.extend_from_slice(ranges[j]);
        out.push(b'"');
    }
    out.extend_from_slice(b"}\n");
    true
}

fn input(line: &[u8], fields: &[String], sep: u8, csv: bool) -> Option<Row> {
    if line.contains(&b'\r') || (csv && (line.contains(&b'"') || line.contains(&b'\\'))) {
        return None;
    }
    let mut row = Row::new();
    if !csv && line.is_empty() {
        return Some(row);
    }
    for (i, s) in line.split(|&b| b == sep).enumerate() {
        let s = std::str::from_utf8(s).ok()?;
        if csv && s.trim() != s {
            return None;
        }
        let name = fields
            .get(i)
            .filter(|k| !csv || k.as_str() != "0")
            .cloned()
            .unwrap_or_else(|| i.to_string());
        row.insert(name, s.into());
    }
    Some(row)
}

impl Plan {
    pub fn parse(args: &[String], fast: bool) -> Option<Self> {
        let cmd = args[0].as_str();
        let fast_opts = fast
            .then(|| crate::arguments::fast_options(&args[1..]))
            .flatten();
        let flags = fast_opts.as_deref().unwrap_or(&args[1..]);
        let mut file = None;
        let actions = if cmd == "chain" {
            let mut actions = vec![];
            for segment in flags.split(|a| a == "|") {
                let (op, opts) = segment.split_first()?;
                let a = snippet(op.strip_prefix("recs-")?, opts, false)?;
                if matches!(a, Action::Eval(_)) {
                    return None;
                }
                actions.push(a);
            }
            actions
        } else if let Some(a) = action(cmd, flags, fast) {
            vec![a]
        } else {
            let (path, opts) = flags.split_last()?;
            if path.starts_with('-') || !crate::files::can_read(path) {
                return None;
            }
            file = Some(path.to_owned());
            vec![action(cmd, opts, fast)?]
        };
        Some(Self {
            actions,
            file,
            fast,
            typescript: false,
        })
    }

    fn bound(&self) -> bool {
        self.actions.iter().all(|step| match step {
            Action::Grep(e, _) | Action::Eval(e) | Action::Xform(e) => e.bound(),
            _ => true,
        })
    }
    // Visit an ordered prefix before parallel execution. Only executed
    // operands can bind, and a filtered row never reaches later stages.
    fn bind(&self, line: &[u8]) {
        if self.bound() || line.iter().find(|c| !c.is_ascii_whitespace()) != Some(&b'{') {
            return;
        }
        let previous = crate::json::take_operand_error();
        self.bind_row(line);
        // The real reader reports any failure at the correct line.
        crate::json::take_operand_error();
        if let Some(error) = previous {
            crate::json::operand_error(error);
        }
    }
    fn run_expr(&self, expr: &Expr, row: &mut Row) -> Option<Value> {
        if self.actions.len() == 1 {
            return expr.run(row);
        }
        let value = crate::value::intermediate(true, || expr.run(row))?;
        if let Some(dest) = expr.dest().filter(|key| key.contains('/')) {
            crate::snippets::sync_aliases(row, dest);
        }
        Some(value)
    }
    fn bind_row(&self, line: &[u8]) {
        let Some(mut row) = decode(line, self.fast) else {
            return;
        };
        for step in &self.actions {
            let (Action::Grep(expr, _) | Action::Eval(expr) | Action::Xform(expr)) = step else {
                return;
            };
            let Some(value) = self.run_expr(expr, &mut row) else {
                return;
            };
            if matches!(step,Action::Grep(_,invert) if truth(&value)==*invert) {
                return;
            }
        }
    }
    fn record(&self, line: &[u8], out: &mut Vec<u8>) -> Option<()> {
        if self.typescript
            && line.iter().all(u8::is_ascii_whitespace)
            && !matches!(self.actions[0], Action::Input { .. })
        {
            return Some(());
        }
        if let [Action::Grep(expr, _) | Action::Eval(expr) | Action::Xform(expr)] =
            self.actions.as_slice()
        {
            if let Some((flat, v)) =
                crate::flat::Flat::parse(line).and_then(|f| f.eval(expr).map(|v| (f, v)))
            {
                match &self.actions[0] {
                    Action::Grep(_, invert) if truth(&v) == *invert => {}
                    Action::Eval(_) => {
                        out.extend_from_slice(scalar(&v)?.as_bytes());
                        out.push(10);
                    }
                    _ => flat.write(out, expr.dest().map(|k| (k, &v))),
                }
                return Some(());
            }
        }
        let mut row = if let Action::Input {
            csv,
            fields,
            delimiter,
            order,
        } = &self.actions[0]
        {
            if simple_input(line, fields, order, *delimiter, *csv, out) {
                return Some(());
            }
            input(line, fields, *delimiter, *csv)?
        } else {
            decode(line, self.fast)?
        };
        for step in &self.actions {
            match step {
                Action::Grep(e, invert) => {
                    if truth(&self.run_expr(e, &mut row)?) == *invert {
                        return Some(());
                    }
                }
                Action::Xform(e) => {
                    self.run_expr(e, &mut row)?;
                }
                Action::Eval(e) => {
                    out.extend_from_slice(scalar(&e.run(&mut row)?)?.as_bytes());
                    out.push(b'\n');
                    return Some(());
                }
                Action::Input { .. } => {}
                Action::Csv(fields, sep, _) => {
                    for (i, k) in fields.iter().enumerate() {
                        if i > 0 {
                            out.push(*sep);
                        }
                        crate::delimited::csv_field(
                            out,
                            &scalar(row.get(k).unwrap_or(&Value::Null))?,
                            char::from(*sep),
                        );
                    }
                    out.push(b'\n');
                    return Some(());
                }
                Action::Join(key, db) => {
                    if let Some(matches) = db.get(&scalar(row.get(key).unwrap_or(&Value::Null))?) {
                        if !self.typescript && !row.contains_key(key) {
                            row.insert(key.clone(), Value::Null);
                        }
                        for r in matches {
                            let mut merged = row.clone();
                            merged.extend(r.clone());
                            json(out, &merged)?;
                        }
                    }
                    return Some(());
                }
                Action::Array => unreachable!(),
            }
        }
        json(out, &row)
    }

    fn chunk<'a>(&self, data: &'a [u8]) -> Chunk<'a> {
        crate::json::take_operand_error();
        let mut bytes = Vec::with_capacity(data.len());
        let mut start = 0;
        for end in memchr::memchr_iter(10, data).chain(std::iter::once(data.len())) {
            if start == data.len() {
                break;
            }
            let line = &data[start..end];
            let prefix = bytes.len();
            if self.record(line, &mut bytes).is_none() {
                bytes.truncate(prefix);
                return Chunk {
                    bytes,
                    failure: Some((line, crate::json::take_operand_error())),
                };
            }
            start = end + 1;
        }
        Chunk {
            bytes,
            failure: None,
        }
    }

    // Each worker owns all records between two cuts. A cut is the first LF
    // at or after a nominal offset. Adjacent workers see the same 4 KiB of
    // overlap, so they agree on the cut without coordinating. If the line
    // is longer, leave the whole uncommitted batch to the buffered reader.
    #[cfg(unix)]
    fn parallel_file(
        &self,
        f: &mut File,
        out: &mut impl Write,
        emitted: &mut bool,
    ) -> io::Result<(bool, Option<i32>)> {
        use std::{
            io::{Seek, SeekFrom},
            os::unix::fs::FileExt,
        };
        const STRIDE: usize = 1024 * 1024;
        const OVERLAP: usize = 4096;
        let metadata = f.metadata()?;
        if !metadata.is_file() || metadata.len() < 2 * STRIDE as u64 {
            return Ok((false, None));
        }
        let mut base = f.stream_position()?;
        let mut prefix = [0; 3];
        if f.read_exact_at(&mut prefix, base).is_ok() && prefix == [0xef, 0xbb, 0xbf] {
            base += 3;
        }
        f.seek(SeekFrom::Start(base))?;
        let mut first = vec![];
        let mut prefix_reader = BufReader::new(&mut *f);
        while !self.bound() && prefix_reader.stream_position()? - base < STRIDE as u64 {
            first.clear();
            if prefix_reader.read_until(10, &mut first)? == 0 {
                break;
            }
            self.bind(&first);
        }
        if !self.bound() {
            f.seek(SeekFrom::Start(base))?;
            return Ok((true, None));
        }
        let workers = rayon::current_num_threads().min(32);
        let mut buffers: Vec<_> = (0..workers).map(|_| vec![0; STRIDE + OVERLAP]).collect();
        while metadata.len().saturating_sub(base) >= (2 * STRIDE) as u64 {
            let remaining = metadata.len() - base;
            let n = workers.min(((remaining - OVERLAP as u64) / STRIDE as u64) as usize);
            let ranges: Option<Vec<_>> = buffers[..n]
                .par_iter_mut()
                .enumerate()
                .map(|(i, buf)| {
                    f.read_exact_at(buf, base + (i * STRIDE) as u64).ok()?;
                    let start = if i == 0 {
                        0
                    } else {
                        memchr::memchr(10, &buf[..OVERLAP])? + 1
                    };
                    let end = STRIDE + memchr::memchr(10, &buf[STRIDE..])? + 1;
                    Some((end, &buf[start..end]))
                })
                .collect();
            let Some(ranges) = ranges else { break };
            let output: Vec<_> = ranges
                .par_iter()
                .map(|(_, bytes)| self.chunk(bytes))
                .collect();
            if matches!(self.actions[0], Action::Input { .. })
                && output.iter().any(|c| c.failure.is_some())
            {
                break; // Quoted CSV can cross a physical line boundary.
            }
            base += ((n - 1) * STRIDE + ranges[n - 1].0) as u64;
            for chunk in output {
                if let Some(status) = chunk.emit(out, emitted, self.fast)? {
                    return Ok((true, Some(status)));
                }
            }
        }
        f.seek(SeekFrom::Start(base))?;
        Ok((true, None))
    }

    pub fn run(&self, args: &[String], out: &mut impl Write) -> io::Result<i32> {
        let _source = crate::json::named_input(self.file.is_some());
        let mut emitted = false;
        // A chain returns its final operation's status. An earlier grep
        // that drops every row leaves a final xform successful.
        let filter_status = matches!(self.actions.last(), Some(Action::Grep(..)));
        #[cfg(unix)]
        let (source, checked_bom) = {
            use std::os::fd::AsFd;
            let mut f = if let Some(name) = &self.file {
                File::open(name)?
            } else {
                File::from(io::stdin().as_fd().try_clone_to_owned()?)
            };
            let checked = if matches!(
                self.actions[0],
                Action::Grep(..) | Action::Eval(..) | Action::Xform(..) | Action::Input { .. }
            ) {
                let (checked, status) = self.parallel_file(&mut f, out, &mut emitted)?;
                if let Some(status) = status {
                    return Ok(status);
                }
                checked
            } else {
                false
            };
            (f, checked)
        };
        #[cfg(not(unix))]
        let source: Box<dyn Read + Send> = if let Some(name) = &self.file {
            Box::new(File::open(name)?)
        } else {
            Box::new(io::stdin())
        };
        let mut reader = BufReader::with_capacity(4 * 1024 * 1024, source);
        #[cfg(not(unix))]
        let checked_bom = false;
        if !checked_bom && reader.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
            reader.consume(3);
        }
        if matches!(self.actions[0], Action::Array) {
            return array(reader, out);
        }
        let mut extra = vec![];

        loop {
            before_line(&reader, out)?;
            let buf = reader.fill_buf()?;
            if buf.is_empty() {
                break;
            }
            let mut consumed = 0;
            let block = if let Some(end) = memchr::memrchr(b'\n', buf) {
                consumed = end + 1;
                &buf[..consumed]
            } else {
                extra.clear();
                reader.read_until(b'\n', &mut extra)?;
                &extra[..]
            };
            if !self.bound() {
                for line in block.split_inclusive(|&c| c == 10) {
                    self.bind(line);
                    if self.bound() {
                        break;
                    }
                }
            }
            let mut parts = vec![];
            let mut rest = block;
            const TARGET: usize = 128 * 1024;
            while rest.len() > TARGET {
                let Some(n) = memchr::memchr(b'\n', &rest[TARGET..]) else {
                    break;
                };
                let (part, next) = rest.split_at(TARGET + n + 1);
                parts.push(part);
                rest = next;
            }
            if !rest.is_empty() {
                parts.push(rest);
            }
            let result: Vec<_> = if parts.len() == 1 {
                vec![self.chunk(block)]
            } else {
                parts.par_iter().map(|part| self.chunk(part)).collect()
            };
            if matches!(self.actions[0], Action::Input { .. })
                && result.iter().any(|c| c.failure.is_some())
            {
                // Continue the uncommitted block in the stateful Rust
                // CSV scanner when quoted records span physical lines.
                let opts = &args[..args.len() - usize::from(self.file.is_some())];
                if let Some(op) = crate::ordered::parse(opts) {
                    if consumed != 0 {
                        extra.clear();
                    }
                    return crate::ordered::resume(
                        op,
                        opts,
                        out,
                        io::Cursor::new(extra).chain(reader),
                    );
                }
            }
            if let Action::Csv(keys, sep, true) = &self.actions[0] {
                if !emitted {
                    let mut header = Vec::new();
                    for (i, name) in keys.iter().enumerate() {
                        if i != 0 {
                            header.push(*sep);
                        }
                        crate::delimited::csv_field(&mut header, name, char::from(*sep));
                    }
                    header.push(b'\n');
                    out.write_all(&header)?;
                }
            }
            for chunk in result {
                if let Some(status) = chunk.emit(out, &mut emitted, self.fast)? {
                    return Ok(status);
                }
            }
            reader.consume(consumed);
        }
        Ok(i32::from(!emitted && filter_status))
    }
}

fn array(mut r: impl BufRead, out: &mut impl Write) -> io::Result<i32> {
    let mut line = vec![];
    let mut first = true;
    loop {
        line.clear();
        if r.read_until(10, &mut line)? == 0 {
            break;
        }
        if simdutf8::basic::from_utf8(&line).is_err() {
            eprintln!("recs: input is not valid UTF-8");
            return Ok(2);
        }
        out.write_all(if first { b"[" } else { b"," })?;
        first = false;
        out.write_all(&line)?;
        if !line.ends_with(b"\n") {
            out.write_all(b"\n")?;
        }
    }
    out.write_all(if first { b"[]\n" } else { b"]\n" })?;
    Ok(0)
}
