use crate::expr::{key, scalar, truth, Expr, Row};
use crate::parallel::{self, Verdict};
use crate::value::{Number, Value};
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

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod collapse;
pub(crate) mod reduce;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod rows;

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub(crate) fn automatic(args: &[String]) -> io::Result<Option<i32>> {
    if std::env::var("RECS_PIPE_HANDOFF").as_deref() != Ok("1")
        || std::env::var_os("RECS_NO_HANDOFF").is_some()
        || args[0] != "chain" && args.iter().any(|s| s == "|")
    {
        return Ok(None);
    }
    if rows::candidate(args) || rows::fast_action(args).is_some() {
        collapse::run(args)
    } else {
        Ok(None)
    }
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
    fn emit(
        &self,
        out: &mut impl Write,
        emitted: &mut bool,
        fast: bool,
    ) -> io::Result<Option<i32>> {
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

/// What a worker returns for one piece of input: the output bytes and,
/// for a failed line, where it is in the piece. The coordinator reports
/// it in input order, as `Chunk::emit` does on a single thread.
#[derive(Default)]
struct Piece {
    bytes: Vec<u8>,
    failure: Option<(usize, usize, Option<&'static str>)>,
    /// Physical lines in the piece, counted for delimited input only.
    lines: u64,
}

/// What the reader has done so far, whichever thread did the work.
#[derive(Default)]
struct Progress {
    /// Some output has been written.
    emitted: bool,
    /// The tocsv header has been written. It is written once.
    header: bool,
    /// Physical lines consumed from delimited input. The stateful scanner
    /// continues the count, so its messages name the line in the input.
    lines: u64,
}

/// The input of the sequential loop. When the pool hands the input back
/// after a failed read, the error follows the bytes it returns: the
/// source itself may report the end of the input the next time.
struct Source<S> {
    failure: Option<io::Error>,
    inner: S,
}
impl<S: Read> Read for Source<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.failure.take() {
            Some(error) => Err(error),
            None => self.inner.read(buf),
        }
    }
}

fn lines(data: &[u8]) -> u64 {
    memchr::memchr_iter(10, data).count() as u64 + u64::from(data.last().is_some_and(|b| *b != 10))
}

/// A pipe is handed to the pool after this many bytes, a regular file
/// when it is at least this long. Below that the sequential loop is
/// faster than starting threads. See docs/native/multicore.md.
const POOL_AFTER: u64 = 1024 * 1024;

#[derive(Default)]
struct Worker {
    flat: crate::flat::Cache,
    memo: std::cell::OnceCell<Option<Projection>>,
}

/// Reuse only the edits, never an input row. A plan with a single
/// integer dependency can repeat arithmetic on every occurrence of a
/// category. Collisions and other scalar types use normal evaluation.
struct Projection {
    key: String,
    slots: Vec<Option<(i128, Vec<(String, Value)>)>>,
    misses: usize,
    hits: usize,
}
impl Projection {
    fn new(plan: &Plan) -> Option<Self> {
        let mut key = None;
        let mut written = Vec::new();
        let mut reads = Vec::new();
        for action in &plan.actions {
            let (Action::Grep(e, _) | Action::Xform(e)) = action else {
                return None;
            };
            e.numeric_inputs(&mut reads)?;
            for name in reads.drain(..) {
                if !written.contains(&name) && *key.get_or_insert(name) != name {
                    return None;
                }
            }
            if let Some(k) = e.dest() {
                written.push(k);
            }
        }
        if written.is_empty() || written.len() > 4 {
            return None;
        }
        Some(Self {
            key: key?.into(),
            slots: (0..256).map(|_| None).collect(),
            misses: 0,
            hits: 0,
        })
    }
    fn apply<S: crate::flat::layout::Slots>(
        &mut self,
        plan: &Plan,
        record: &crate::flat::layout::Record<'_, S>,
        out: &mut Vec<u8>,
    ) -> Option<()> {
        let Value::Number(Number::Int(i)) = record.get(&self.key)? else {
            return None;
        };
        let slot = &mut self.slots[(i as u8) as usize];
        if let Some((_, edits)) = slot.as_ref().filter(|(k, _)| *k == i) {
            self.hits += 1;
            let start = out.len();
            if record.write_edits(out, edits).is_some() {
                return Some(());
            }
            out.truncate(start);
            return None;
        }
        self.misses += 1;
        let start = out.len();
        plan.visit(record, |edits| {
            if record.write_edits(out, edits).is_none() {
                out.truncate(start);
                return None;
            }
            if slot.is_none() {
                let mut saved = Vec::with_capacity(edits.len());
                for (k, v) in edits {
                    let mut bytes = Vec::new();
                    if matches!(v,Value::String(s) if s.len()<=128) {
                        saved.push((k.to_string(), v.clone()));
                        continue;
                    }
                    if !matches!(v, Value::Number(_) | Value::Literal(_)) {
                        return Some(());
                    }
                    v.write(&mut bytes).ok()?;
                    saved.push((
                        k.to_string(),
                        Value::Literal(Box::new((v.num(), String::from_utf8(bytes).ok()?, None))),
                    ));
                }
                *slot = Some((i, saved));
            }
            Some(())
        })?;
        Some(())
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
                let row = decode(&line.ok()?, false)?;
                db.entry(row.get(right).unwrap_or(&Value::Null).key_text())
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

pub(crate) fn input(line: &[u8], fields: &[String], sep: u8, csv: bool) -> Option<Row> {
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

fn borrowed_csv<'a>(
    out: &mut Vec<u8>,
    fields: &[String],
    sep: u8,
    text: impl Fn(&str) -> Option<crate::flat::FieldText<'a>>,
) -> bool {
    use crate::flat::FieldText;
    debug_assert!(matches!(sep, b',' | b';' | b':' | b'\t'));
    let start = out.len();
    for (i, key) in fields.iter().enumerate() {
        let Some(v) = text(key) else {
            out.truncate(start);
            return false;
        };
        if i != 0 {
            out.push(sep);
        }
        match v {
            FieldText::Unquoted(bytes) => out.extend_from_slice(&bytes),
            FieldText::JsonString(bytes) => {
                if crate::delimited::csv_token(out, bytes, sep).is_none() {
                    out.truncate(start);
                    return false;
                }
            }
        }
    }
    out.push(b'\n');
    true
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
                if matches!(actions.last(), Some(Action::Csv(..) | Action::Eval(_))) {
                    return None;
                }
                let cmd = op.strip_prefix("recs-")?;
                actions.push(match cmd {
                    "tocsv" => action(cmd, opts, false)?,
                    _ => snippet(cmd, opts, false)?,
                });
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
    /// In the default mode the stages of a chain are the commands of a
    /// pipe: each reads what the one before it printed.
    fn piped(&self) -> bool {
        !self.fast && !self.typescript
    }
    /// The record as the next stage reads it from the stage that changed
    /// it: numbers as they are printed, and no value shared by two fields.
    ///
    /// A native expression writes one field at most, and every other
    /// value is as it was read or as an earlier stage left it. Testing
    /// each of them for every record cost half as much again as the
    /// two stages themselves.
    fn reread(row: &mut Row, written: Option<&str>) -> Option<()> {
        fn settled(value: &Value) -> bool {
            match value {
                // Printed and read again these are what they were.
                Value::Null | Value::Bool(_) | Value::String(_) => true,
                Value::Number(Number::Int(i)) => *i != i64::MIN as i128,
                Value::Number(Number::Float(x)) => crate::value::prints_plain(*x),
                Value::Literal(pair) => pair.2.is_some(),
                Value::Array(list) => list.iter().all(settled),
                Value::Object(map) => map.values().all(settled),
                _ => false,
            }
        }
        let only = written
            .filter(|key| !key.contains(['\\', '@', '#']))
            .map(|key| key.split('/').next().unwrap_or(key))
            .filter(|key| row.contains_key(*key));
        let mut line = Vec::new();
        for (name, value) in row.iter_mut() {
            if only.is_some_and(|key| key != name) || settled(value) {
                continue;
            }
            // A computed number, or a value only a chain holds.
            line.clear();
            line.extend_from_slice(b"{\"v\":");
            value.write(&mut line).ok()?;
            line.push(b'}');
            *value = decode(&line, false)?.remove("v")?;
        }
        Some(())
    }
    fn run_expr(&self, expr: &Expr, row: &mut Row) -> Option<Value> {
        if self.actions.len() == 1 {
            return expr.run(row);
        }
        if self.piped() {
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
            if self.piped()
                && expr.dest().is_some()
                && Self::reread(&mut row, expr.dest()).is_none()
            {
                return;
            }
        }
    }
    // Keep a validated layout over one input line. Only assignments
    // need storage. The common one-field case fits on the stack.
    fn borrowed_chain<S: crate::flat::layout::Slots>(
        &self,
        record: &crate::flat::layout::Record<'_, S>,
        out: &mut Vec<u8>,
    ) -> Option<usize> {
        self.visit(record, |edits| {
            let start = out.len();
            let result = record.write_edits(out, edits);
            if result.is_none() {
                out.truncate(start);
            }
            result
        })
    }

    fn visit<S: crate::flat::layout::Slots>(
        &self,
        record: &crate::flat::layout::Record<'_, S>,
        emit: impl FnOnce(&[(&str, Value)]) -> Option<()>,
    ) -> Option<usize> {
        let mut edits = [
            ("", Value::Null),
            ("", Value::Null),
            ("", Value::Null),
            ("", Value::Null),
        ];
        let mut len = 0;
        for (index, step) in self.actions.iter().enumerate() {
            let (expr, invert) = match step {
                Action::Grep(e, invert) => (e, Some(*invert)),
                Action::Xform(e) => (e, None),
                _ => return None,
            };
            let result =
                expr.evaluate(
                    |key| match edits[..len].iter().find(|(name, _)| *name == key) {
                        Some((_, value)) => Some(value.clone()),
                        // Wide numbers and decimals have context-dependent numeric
                        // coercion and spelling in the owned evaluator.
                        _ => match record.get(key)? {
                            Value::Number(Number::Int(i))
                                if i.unsigned_abs() < 1_000_000_000_000_000 =>
                            {
                                Some(Value::Number(Number::Int(i)))
                            }
                            v @ (Value::String(_) | Value::Bool(_) | Value::Null) => Some(v),
                            _ => None,
                        },
                    },
                )?;
            if invert.is_some_and(|invert| truth(&result.value) == invert) {
                return Some(index);
            }
            if let Some(key) = expr.dest() {
                let value = match result.value {
                    v @ (Value::String(_) | Value::Null | Value::Bool(_)) => v,
                    Value::Number(Number::Int(i)) if i.unsigned_abs() < 1_000_000_000_000_000 => {
                        result.value
                    }
                    Value::Number(n @ Number::Float(x)) if x.is_finite() && x.abs() < 1e15 => {
                        if let Some(value) = crate::value::short::fractional(x) {
                            Value::Number(Number::Float(value))
                        } else {
                            // Only a computed scalar needs public precision.
                            // Keep the exact token for later output.
                            let mut buf = [0; 64];
                            let mut dst = &mut buf[..];
                            n.write(&mut dst).ok()?;
                            let n = 64 - dst.len();
                            crate::json::number_token(&buf[..n], false)?
                        }
                    }
                    _ => return None,
                };
                match edits[..len].binary_search_by_key(&key, |(k, _)| *k) {
                    Ok(pos) => edits[pos].1 = value,
                    Err(pos) => {
                        if len == edits.len() {
                            return None;
                        }
                        edits[pos..=len].rotate_right(1);
                        edits[pos] = (key, value);
                        len += 1;
                    }
                }
            }
        }
        emit(&edits[..len])?;
        Some(self.actions.len())
    }

    fn record(&self, line: &[u8], out: &mut Vec<u8>, cache: &mut Worker) -> Option<()> {
        if self.typescript
            && line.iter().all(u8::is_ascii_whitespace)
            && !matches!(self.actions[0], Action::Input { .. })
        {
            return Some(());
        }
        if self.fast && self.actions.len()>1 {
            if let Some(record)=cache.flat.parse(line,true) {
                for step in &self.actions {
                    let Action::Grep(expr,invert)=step else {return self.owned_record(line,out)};
                    let Some(result)=record.eval(expr) else {return self.owned_record(line,out)};
                    if truth(&result.value)==*invert {return Some(());}
                }
                return record.write(out,None);
            }
        }
        if self.actions.len() > 1
            && self.piped()
            && !matches!(self.actions.last(), Some(Action::Eval(_) | Action::Csv(..)))
        {
            if let Some(record) = cache.flat.parse(line, false) {
                if cache.memo.get().is_none() && self.bound() {
                    let _ = cache.memo.set(Projection::new(self));
                }
                if let Some(Some(projection)) = cache.memo.get_mut() {
                    if (projection.misses < 1024 || projection.hits > projection.misses / 8)
                        && projection.apply(self, &record, out).is_some()
                    {
                        return Some(());
                    }
                }
                if self.borrowed_chain(&record, out).is_some() {
                    return Some(());
                }
            }
        }
        if let [Action::Grep(expr, _) | Action::Eval(expr) | Action::Xform(expr)] =
            self.actions.as_slice()
        {
            let mut emit = |v: &Value| -> Option<bool> {
                match &self.actions[0] {
                    Action::Grep(_, invert) if truth(v) == *invert => (),
                    Action::Eval(_) => {
                        out.extend_from_slice(scalar(v)?.as_bytes());
                        out.push(10);
                    }
                    _ => return Some(true),
                }
                Some(false)
            };
            if let Some(record) = cache.flat.parse(line, self.fast) {
                if let Some(v) = record.eval(expr) {
                    if emit(&v.value)? {
                        record.write(out, v.change(expr))?;
                    }
                    return Some(());
                }
            } else if let Some((flat, v)) = cache
                .flat
                .compact(line, self.fast)
                .and_then(|f| f.eval(expr).map(|v| (f, v)))
            {
                if emit(&v.value)? {
                    flat.write(out, v.change(expr))?;
                }
                return Some(());
            }
        } else if let [Action::Csv(fields, sep, _)] = self.actions.as_slice() {
            let complete = if let Some(record) = cache.flat.parse(line, false) {
                borrowed_csv(out, fields, *sep, |name| record.text(name))
            } else {
                cache
                    .flat
                    .compact(line, false)
                    .is_some_and(|flat| borrowed_csv(out, fields, *sep, |name| flat.text(name)))
            };
            if complete {
                return Some(());
            }
        }
        self.owned_record(line, out)
    }

    fn owned_record(&self, line: &[u8], out: &mut Vec<u8>) -> Option<()> {
        let row = if let Action::Input {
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
        self.apply_row(row, out)
    }

    fn apply_row(&self, mut row: Row, out: &mut Vec<u8>) -> Option<()> {
        let last = self.actions.len() - 1;
        for (index, step) in self.actions.iter().enumerate() {
            match step {
                Action::Grep(e, invert) => {
                    if truth(&self.run_expr(e, &mut row)?) == *invert {
                        return Some(());
                    }
                    if index < last && e.dest().is_some() && self.piped() {
                        Self::reread(&mut row, e.dest())?;
                    }
                }
                Action::Xform(e) => {
                    self.run_expr(e, &mut row)?;
                    if index < last && self.piped() {
                        Self::reread(&mut row, e.dest())?;
                    }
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
                            &crate::expr::shown(row.get(k).unwrap_or(&Value::Null))?,
                            char::from(*sep),
                        );
                    }
                    out.push(b'\n');
                    return Some(());
                }
                Action::Join(key, db) => {
                    if let Some(matches) = db.get(&row.get(key).unwrap_or(&Value::Null).key_text())
                    {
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

    // Exercise the same entry point with an empty cache. Any complete
    // line-aligned piece must work even if no worker saw its predecessor.
    #[cfg(test)]
    fn chunk<'a>(&self, data: &'a [u8]) -> Chunk<'a> {
        self.chunk_into(
            data,
            &mut Worker::default(),
            Vec::with_capacity(data.len()),
            false,
        )
    }

    fn chunk_into<'a>(
        &self,
        data: &'a [u8],
        cache: &mut Worker,
        mut bytes: Vec<u8>,
        single: bool,
    ) -> Chunk<'a> {
        crate::json::take_operand_error();
        bytes.clear();
        // read_until already found the boundary. A second pass over a
        // multi-megabyte field would only find the same final newline.
        if single {
            let line = data.strip_suffix(b"\n").unwrap_or(data);
            let failure = if self.record(line, &mut bytes, cache).is_none() {
                bytes.clear();
                Some((line, crate::json::take_operand_error()))
            } else {
                None
            };
            return Chunk { bytes, failure };
        }
        let mut start = 0;
        for end in memchr::memchr_iter(10, data).chain(std::iter::once(data.len())) {
            if start == data.len() {
                break;
            }
            let line = &data[start..end];
            let prefix = bytes.len();
            if self.record(line, &mut bytes, cache).is_none() {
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

    /// True when this plan can run on the worker pool at all.
    fn pooled(&self) -> bool {
        !matches!(self.actions[0], Action::Array)
    }

    fn header(&self, out: &mut impl Write, progress: &mut Progress) -> io::Result<()> {
        if let Some(Action::Csv(keys, sep, true)) = self.actions.last() {
            if !std::mem::replace(&mut progress.header, true) {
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
        Ok(())
    }

    /// A worker keeps its own predictions, never references to the
    /// previous piece. Only the coordinator may report an error.
    fn work(&self, cache: &mut Worker, data: &[u8], piece: &mut Piece) {
        let chunk = self.chunk_into(data, cache, std::mem::take(&mut piece.bytes), false);
        piece.failure = chunk.failure.map(|(line, error)| {
            (
                line.as_ptr() as usize - data.as_ptr() as usize,
                line.len(),
                error,
            )
        });
        piece.bytes = chunk.bytes;
        piece.lines = if matches!(self.actions[0], Action::Input { .. }) {
            lines(data)
        } else {
            0
        };
    }

    /// One finished piece on the coordinator, in input order.
    fn emit_piece(
        &self,
        piece: &mut Piece,
        data: &[u8],
        out: &mut impl Write,
        progress: &mut Progress,
    ) -> io::Result<Verdict> {
        if piece.failure.is_some() && matches!(self.actions[0], Action::Input { .. }) {
            // Quoted CSV can cross a physical line boundary. The
            // stateful scanner takes over from the start of this piece.
            return Ok(Verdict::Handback);
        }
        if self.actions.len() == 1 || !piece.bytes.is_empty() {
            self.header(out, progress)?;
        }
        progress.lines += piece.lines;
        let chunk = Chunk {
            bytes: std::mem::take(&mut piece.bytes),
            failure: piece
                .failure
                .take()
                .map(|(start, len, error)| (&data[start..start + len], error)),
        };
        let status = chunk.emit(out, &mut progress.emitted, self.fast)?;
        if chunk.bytes.capacity() <= 4 * 1024 * 1024 {
            piece.bytes = chunk.bytes;
        }
        Ok(match status {
            Some(status) => Verdict::Stop(status),
            None => Verdict::Next,
        })
    }

    // Each worker owns all records between two cuts of a regular file.
    // A cut is the first LF at or after a nominal offset. Adjacent workers
    // read the same overlap, so they agree on the cut without coordinating.
    // The tail and anything after an overlong line go through the same
    // pool in pieces the coordinator reads. Returns whether the BOM was
    // checked and, if the command is over, its status.
    fn parallel_file(
        &self,
        f: &mut File,
        out: &mut impl Write,
        progress: &mut Progress,
    ) -> io::Result<(bool, Option<i32>)> {
        use std::io::{Seek, SeekFrom};
        if !self.pooled() || !parallel::POSITIONAL {
            return Ok((false, None));
        }
        let forced = crate::jobs::forced();
        let stride = crate::jobs::grain(parallel::STRIDE);
        let metadata = f.metadata()?;
        if !metadata.is_file() {
            return Ok((false, None));
        }
        let mut base = f.stream_position()?;
        if !forced && metadata.len().saturating_sub(base) < POOL_AFTER.max(2 * stride as u64) {
            return Ok((false, None));
        }
        if !crate::jobs::parallel() {
            return Ok((false, None));
        }
        let mut prefix = [0; 3];
        if f.read_exact(&mut prefix).is_ok() && prefix == [0xef, 0xbb, 0xbf] {
            base += 3;
        }
        f.seek(SeekFrom::Start(base))?;
        // Bind keys in input order before any piece runs out of order.
        let mut first = vec![];
        let mut prefix_reader = BufReader::new(&mut *f);
        while !self.bound() && prefix_reader.stream_position()? - base < parallel::STRIDE as u64 {
            first.clear();
            if prefix_reader.read_until(10, &mut first)? == 0 {
                break;
            }
            self.bind(&first);
        }
        f.seek(SeekFrom::Start(base))?;
        if !self.bound() {
            return Ok((true, None));
        }
        // Give a pipe reader a chance to close before starting a
        // whole pool of long file ranges. This is also the first flush
        // for interactive consumers of a long chain.
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if self.actions.len() > 1
            && rustix::fs::fstat(io::stdout()).is_ok_and(|stat| {
                rustix::fs::FileType::from_raw_mode(stat.st_mode) == rustix::fs::FileType::Fifo
            })
        {
            // Stream up to one reader buffer before committing a pool
            // window (several MiB). A short reader may close as soon as
            // it sees the first burst, even with room in the pipe.
            let mut buf = [0; 8192];
            let mut cache = Worker::default();
            for _ in 0..16 {
                let n = f.read(&mut buf)?;
                if let Some(last) = memchr::memrchr(10, &buf[..n]) {
                    let prefix = self.chunk_into(&buf[..=last], &mut cache, vec![], false);
                    if !prefix.bytes.is_empty() {
                        self.header(out, progress)?;
                    }
                    let code = prefix.emit(out, &mut progress.emitted, self.fast)?;
                    out.flush()?;
                    if code.is_some() {
                        return Ok((true, code));
                    }
                    base += last as u64 + 1;
                } else {
                    break;
                }
                f.seek(SeekFrom::Start(base))?;
                if n < buf.len() {
                    break;
                }
            }
        }
        let file: &File = f;
        let out = std::cell::RefCell::new(out);
        let progress = std::cell::RefCell::new(progress);
        let sink = |piece: &mut Piece, data: &[u8]| {
            self.emit_piece(
                piece,
                data,
                &mut *out.borrow_mut(),
                &mut progress.borrow_mut(),
            )
        };
        let ended = parallel::scope(
            crate::jobs::threads(),
            Some(file),
            stride,
            Worker::default,
            |cache, data, piece| self.work(cache, data, piece),
            |engine| {
                let ended = engine.ranges(base, metadata.len(), sink)?;
                if ended.status.is_some() || ended.handback {
                    return Ok(ended);
                }
                // The shared cursor is free again: every range has ended.
                let mut tail = file;
                tail.seek(SeekFrom::Start(ended.offset))?;
                let mut ended = engine.stream(
                    &mut tail,
                    &|| Some(true),
                    vec![],
                    stride,
                    sink,
                    || Ok(()),
                )?;
                ended.offset = tail.stream_position()? - ended.rest.len() as u64;
                Ok(ended)
            },
        )?;
        // Leave the cursor at the first byte no piece consumed. After a
        // handback the buffered reader continues from there. It reads a
        // failed part of the file again and reports the error itself.
        f.seek(SeekFrom::Start(ended.offset))?;
        Ok((true, ended.status))
    }

    /// Run the rest of a stream on the pool: `carry`, then everything
    /// `source` still has. Returns the command's status, or the bytes to
    /// continue with sequentially after a handback.
    fn parallel_stream(
        &self,
        carry: Vec<u8>,
        source: &mut impl Read,
        ready: &dyn Fn() -> Option<bool>,
        out: &mut impl Write,
        progress: &mut Progress,
    ) -> io::Result<parallel::Ended> {
        let out = std::cell::RefCell::new(out);
        let progress = std::cell::RefCell::new(progress);
        parallel::scope(
            crate::jobs::threads(),
            None,
            parallel::STRIDE,
            Worker::default,
            |cache, data, piece| self.work(cache, data, piece),
            |engine| {
                engine.stream(
                    source,
                    ready,
                    carry,
                    crate::jobs::grain(parallel::PIPE_PIECE),
                    |piece: &mut Piece, data: &[u8]| {
                        self.emit_piece(
                            piece,
                            data,
                            &mut *out.borrow_mut(),
                            &mut progress.borrow_mut(),
                        )
                    },
                    // Nothing is in flight and the input may wait.
                    || out.borrow_mut().flush(),
                )
            },
        )
    }

    pub fn run(&self, args: &[String], out: &mut impl Write) -> io::Result<i32> {
        let _source = crate::json::named_input(self.file.is_some());
        let mut progress = Progress::default();
        // A chain returns its final operation's status. An earlier grep
        // that drops every row leaves a final xform successful.
        let filter_status = matches!(self.actions.last(), Some(Action::Grep(..)));
        #[cfg(unix)]
        let (source, checked_bom, ready) = {
            use std::os::fd::AsFd;
            let mut f = if let Some(name) = &self.file {
                File::open(name)?
            } else {
                File::from(io::stdin().as_fd().try_clone_to_owned()?)
            };
            let (checked, status) = self.parallel_file(&mut f, out, &mut progress)?;
            if let Some(status) = status {
                return Ok(status);
            }
            let ready = parallel::readiness(&f);
            (f, checked, ready)
        };
        #[cfg(not(unix))]
        let (source, checked_bom, ready): (
            Box<dyn Read + Send>,
            bool,
            Box<dyn Fn() -> Option<bool>>,
        ) = if let Some(name) = &self.file {
            let mut f = File::open(name)?;
            let (checked, status) = self.parallel_file(&mut f, out, &mut progress)?;
            if let Some(status) = status {
                return Ok(status);
            }
            (Box::new(f), checked, Box::new(|| Some(true)))
        } else {
            #[cfg(windows)]
            let ready: Box<dyn Fn() -> Option<bool>> = Box::new(parallel::readiness(&io::stdin()));
            #[cfg(not(windows))]
            let ready: Box<dyn Fn() -> Option<bool>> = Box::new(|| None);
            (Box::new(io::stdin()), false, ready)
        };
        // One thread reads small blocks: there is nothing to split.
        let mut pooled = self.pooled() && ready().is_some();
        // Small blocks keep the sequential loop in the cache. The pool
        // takes over the source itself and reads its own pieces.
        let capacity = 128 * 1024;
        let source = Source {
            failure: None,
            inner: source,
        };
        let mut reader =
            BufReader::with_capacity(capacity, io::Cursor::new(Vec::new()).chain(source));
        let mut seen = 0_u64;
        if !checked_bom && reader.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
            reader.consume(3);
        }
        if matches!(self.actions[0], Action::Array) {
            return array(reader, out);
        }
        let mut extra = vec![];
        // A pipe often supplies only one line per read. Keep the layout
        // across those reads without retaining any input bytes.
        let mut cache = Worker::default();
        let mut spare = Vec::new();

        loop {
            before_line(&reader, out)?;
            if pooled && self.bound() && (seen >= POOL_AFTER || crate::jobs::forced()) {
                pooled = crate::jobs::parallel();
            }
            if pooled && self.bound() && (seen >= POOL_AFTER || crate::jobs::forced()) {
                // Enough input to pay for threads. Workers take the rest.
                let carry = reader.buffer().to_vec();
                reader.consume(carry.len());
                let (_, source) = reader.get_mut().get_mut();
                let ended =
                    self.parallel_stream(carry, &mut source.inner, &ready, out, &mut progress)?;
                if let Some(status) = ended.status {
                    return Ok(status);
                }
                if !ended.handback {
                    break;
                }
                // Continue on this thread from the piece handed back.
                pooled = false;
                let (_, mut source) = reader.into_inner().into_inner();
                source.failure = ended.failure;
                reader = BufReader::with_capacity(
                    capacity,
                    io::Cursor::new(ended.rest).chain(source),
                );
                continue;
            }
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
            let block_len = block.len();
            if !self.bound() {
                for line in block.split_inclusive(|&c| c == 10) {
                    self.bind(line);
                    if self.bound() {
                        break;
                    }
                }
            }
            // This loop is sequential. Parallel work goes through the pool.
            let chunk =
                self.chunk_into(block, &mut cache, std::mem::take(&mut spare), consumed == 0);
            if matches!(self.actions[0], Action::Input { .. }) && chunk.failure.is_some() {
                // Continue the uncommitted block in the stateful Rust
                // CSV scanner when quoted records span physical lines.
                let opts = &args[..args.len() - usize::from(self.file.is_some())];
                if let Some(op) = crate::ordered::parse(opts) {
                    if consumed != 0 {
                        extra.clear();
                    }
                    return crate::ordered::resume_from(
                        op,
                        opts,
                        out,
                        io::Cursor::new(extra).chain(reader),
                        "NONE",
                        progress.lines,
                    );
                }
            }
            if self.actions.len() == 1 || !chunk.bytes.is_empty() {
                self.header(out, &mut progress)?;
            }
            if matches!(self.actions[0], Action::Input { .. }) {
                progress.lines += lines(block);
            }
            if let Some(status) = chunk.emit(out, &mut progress.emitted, self.fast)? {
                return Ok(status);
            }
            if chunk.bytes.capacity() <= 4 * 1024 * 1024 {
                spare = chunk.bytes;
            }
            reader.consume(consumed);
            seen += consumed.max(block_len) as u64;
        }
        Ok(i32::from(!progress.emitted && filter_status))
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

#[test]
fn independent_chunks_keep_their_output_and_error_together() {
    let plan = Plan::parse(&["grep".into(), "10 / {{v}} > 1".into()], false).unwrap();
    plan.bind(br#"{"v":2}"#);
    assert!(plan.bound());
    let first = br#"{"z":1,"v":2}
{"z":2,"v":0}
{"z":3,"v":4}
"#;
    let later = br#"{"z":4,"v":2}
{"z":5,"v":3}
{"z":6,"v":}"#;
    let (a, b) = std::thread::scope(|scope| {
        let worker = scope.spawn(|| plan.chunk(later));
        (plan.chunk(first), worker.join().unwrap())
    });
    assert_eq!(a.bytes, b"{\"v\":2,\"z\":1}\n");
    assert_eq!(
        a.failure,
        Some((
            br#"{"z":2,"v":0}"#.as_slice(),
            Some("Illegal division by zero")
        ))
    );
    assert_eq!(b.bytes, b"{\"v\":2,\"z\":4}\n{\"v\":3,\"z\":5}\n");
    assert_eq!(b.failure, Some((br#"{"z":6,"v":}"#.as_slice(), None)));
    assert!(crate::json::take_operand_error().is_none());
}

#[test]
fn borrowed_chain_matches_owned_rows() {
    let inputs = [
        r#"{"v":2,"s":"first","nest":{"z":1,"a":[true,null]}}"#,
        r#"{"v":0,"s":"escape\n","nest":{"z":1,"a":[true,null]}}"#,
        r#"{"s":"café","v":1.50}"#,
        r#"{"v":9007199254740993,"s":null}"#,
        r#"{"v":true,"s":"0"}"#,
        r#"{"v":"10","s":false}"#,
        r#"{"v":-0,"s":"a"}"#,
        r#"{"s":"missing"}"#,
        r#"{"v":1,"v":2}"#,
        r#"{"v":}"#,
    ];
    for command in [
        r#"chain recs-xform {{s}}="ok" | recs-grep {{v}}>0 | recs-grep {{s}}"#,
        r#"chain recs-xform {{s}}="0" | recs-grep -v {{s}}"#,
        r#"chain recs-xform {{s}}="a" | recs-xform {{s}}="b""#,
        r#"chain recs-xform {{s}}="a" | recs-xform {{t}}={{s}}"#,
        "chain recs-xform {{x}}={{v}}/3 | recs-grep {{x}}*3==1",
        "chain recs-grep 10/{{v}}>1 | recs-grep 1",
        "chain recs-grep {{v}} | recs-grep {{s}}",
    ] {
        let args: Vec<_> = command.split_whitespace().map(String::from).collect();
        let plan = Plan::parse(&args, false).unwrap();
        let reference = Plan::parse(&args, false).unwrap();
        let mut cache = Worker::default();
        for input in inputs {
            let line = input.as_bytes();
            for _ in 0..3 {
                let mut expected = vec![0];
                let mut actual = vec![0];
                let success = reference.owned_record(line, &mut expected);
                let error = crate::json::take_operand_error();
                assert_eq!(plan.record(line, &mut actual, &mut cache), success, "{command} {input}");
                assert_eq!(crate::json::take_operand_error(), error, "{command} {input}");
                assert_eq!(actual, expected, "{command} {input}");
            }
        }
    }
}

#[test]
fn repeated_chain_layout_uses_pending_edit() {
    let args = r#"chain recs-xform {{s}}="ok" | recs-grep {{s}}"#;
    let args: Vec<_> = args.split_whitespace().map(String::from).collect();
    let plan = Plan::parse(&args, false).unwrap();
    let line = br#"{"v":2,"s":"0"}"#;
    plan.bind(line);
    let mut cache = Worker::default();
    let _ = cache.flat.parse(line, false);
    let record = cache.flat.parse(line, false).unwrap();
    let mut out = Vec::new();
    plan.borrowed_chain(&record, &mut out).unwrap();
    assert_eq!(out, b"{\"s\":\"ok\",\"v\":2}\n");
}

#[test]
fn fractional_handoff_matches_public_decode() {
    for i in -1000..=1000 {
        for power in -16..=16 {
            let x = (i as f64 / 3.) * 10f64.powi(power);
            if let Some(short) = crate::value::short::fractional(x) {
                let mut buf = vec![];
                Number::Float(x).write(&mut buf).unwrap();
                assert!(
                    matches!(crate::json::number_token(&buf, false),
                     Some(Value::Number(Number::Float(y))) if y.to_bits()==short.to_bits()),
                    "{x:?}"
                );
            }
        }
    }
}

#[test]
fn cached_projection_preserves_other_fields_and_type_changes() {
    let args: Vec<_> =
        "chain recs-xform {{q}}={{v}}/3 | recs-xform {{r}}={{q}}*2 | recs-grep {{v}}>0"
            .split_whitespace()
            .map(String::from)
            .collect();
    let plan = Plan::parse(&args, false).unwrap();
    let reference = Plan::parse(&args, false).unwrap();
    let mut worker = Worker::default();
    for v in [
        "1", "1", "1", "257", "1", "0", "-1", "1", "\"1\"", "1.1", "1",
    ] {
        for s in ["x", "y"] {
            let line = format!(r#"{{"s":"{s}","v":{v}}}"#);
            plan.bind(line.as_bytes());
            let mut actual = Vec::new();
            let mut expected = Vec::new();
            plan.record(line.as_bytes(), &mut actual, &mut worker)
                .unwrap();
            reference
                .owned_record(line.as_bytes(), &mut expected)
                .unwrap();
            assert_eq!(actual, expected);
        }
    }
    assert!(worker.memo.get().unwrap().as_ref().unwrap().hits > 0);
}
