//! Stateful streaming operations retain only operation state and the current line.
use crate::value::{Number, Value};
use crate::{
    expr::{scalar, truth, Expr, Row},
    stream::decode,
};
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
};

pub enum Flow {
    Next,
    Exit(i32),
}
pub type Operation = Box<dyn FnMut(Option<&[u8]>, &mut Vec<u8>) -> Option<Flow>>;
pub fn json(out: &mut Vec<u8>, row: &Row) -> Option<Flow> {
    crate::value::write_row(out, row).ok()?;
    out.push(10);
    Some(Flow::Next)
}

// Retain the record identity only on private in-process frames.
fn forward(out: &mut Vec<u8>, row: Row, id: Option<u64>) -> Option<Flow> {
    if let Some(id) = id.filter(|_| crate::value::is_intermediate()) {
        Value::Shared(id, Box::new(Value::Object(row)))
            .write_frame(out)
            .ok()?;
        out.push(10);
        Some(Flow::Next)
    } else {
        json(out, &row)
    }
}

pub fn run(op: Operation, args: &[String], out: &mut impl Write) -> io::Result<i32> {
    resume(op, args, out, io::stdin())
}

pub fn resume(
    op: impl FnMut(Option<&[u8]>, &mut Vec<u8>) -> Option<Flow>,
    args: &[String],
    out: &mut impl Write,
    source: impl Read + Send + 'static,
) -> io::Result<i32> {
    resume_named(op, args, out, source, "NONE")
}

pub(crate) fn resume_named(
    op: impl FnMut(Option<&[u8]>, &mut Vec<u8>) -> Option<Flow>,
    args: &[String],
    out: &mut impl Write,
    source: impl Read + Send + 'static,
    filename: &str,
) -> io::Result<i32> {
    resume_from(op, args, out, source, filename, 0, true)
}

/// Continue an input of which `before` physical lines were consumed by
/// another reader. Messages count lines from the start of the input.
/// A handoff can also resume partway through a block that the ordinary
/// reader passes as a whole. Keep a BOM inside such a block as data.
pub(crate) fn resume_from(
    mut op: impl FnMut(Option<&[u8]>, &mut Vec<u8>) -> Option<Flow>,
    args: &[String],
    out: &mut impl Write,
    source: impl Read + Send + 'static,
    filename: &str,
    before: u64,
    block_start: bool,
) -> io::Result<i32> {
    let mut input = BufReader::with_capacity(128 * 1024, source);
    if input.fill_buf()?.starts_with(b"\xef\xbb\xbf") && block_start {
        input.consume(3);
    }
    let mut line = Vec::new();
    let mut bytes = Vec::new();
    let mut line_no = before;
    let mut last_width = 0;
    loop {
        line.clear();
        crate::stream::before_line(&input, out)?;
        let eof = input.read_until(10, &mut line)? == 0;
        if !eof {
            line_no += 1;
            last_width = line.len();
        }
        if simdutf8::basic::from_utf8(&line).is_err() {
            eprintln!("recs: input is not valid UTF-8");
            return Ok(2);
        }
        bytes.clear();
        // The stateful CSV decoder distinguishes EOF from a record
        // terminator, including on the last line of a multi-line field.
        let data = (!eof).then(|| {
            if args[0] == "fromcsv" {
                line.as_slice()
            } else {
                line.strip_suffix(b"\n").unwrap_or(&line)
            }
        });
        let Some(flow) = op(data, &mut bytes) else {
            if matches!(
                args[0].as_str(),
                "fromcsv" | "fromsplit" | "fromre" | "frommultire" | "fromkv"
            ) {
                if args[0] == "fromcsv" {
                    // The extra read that detects EOF is not a physical
                    // line. CSV_XS reports the end of an unfinished field.
                    let unfinished = eof
                        || (!line.ends_with(b"\n")
                            && line.ends_with(b"\"")
                            && !args.iter().any(|s| s == "--strict"));
                    let (message, pos) = if unfinished {
                        ("EIQ - Quoted field not terminated (2027)", last_width)
                    } else {
                        (
                            "invalid quote",
                            line.iter().position(|c| *c == b'"').unwrap_or(0) + 1,
                        )
                    };
                    eprintln!("fromcsv: parse error: {message}, roughly at position {pos}, line {line_no}, file {filename}");
                } else {
                    eprintln!("invalid input for {}", args[0]);
                }
                return Ok(255);
            }
            return Ok(crate::json::invalid(
                &line,
                crate::arguments::fast_options(&args[1..]).is_some(),
            ));
        };
        out.write_all(&bytes)?;
        if let Flow::Exit(code) = flow {
            return Ok(code);
        }
        if eof {
            return Ok(0);
        }
    }
}

pub(crate) fn options(args: &[String]) -> Vec<String> {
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
        names.extend(args.next()?.split(',').map(str::to_owned));
    }
    Some(names)
}

fn flatten(row: &mut Row, name: String, value: Value, depth: i32, sep: &str) -> Option<()> {
    if depth != 0 {
        match value {
            Value::Shared(_, v) => return flatten(row, name, *v, depth, sep),
            // A record made by an earlier chain stage is a hash as well.
            Value::Object(obj) | Value::Record(obj) => {
                for (k, v) in obj {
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
    let name = crate::expr::flattened_name(name);
    *crate::expr::path_mut(row, &name)? = value;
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
            "--separator" => sep = arg.clone(),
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
                fields.push((arg.clone(), depth, None));
            }
        }
    }
    Some(Box::new(move |line, out| {
        let Some(data) = line else {
            return Some(Flow::Next);
        };
        let mut row = decode(data, false)?;
        let id = crate::json::row_id(data);
        let prior = id.map(|_| row.clone());
        // Each option owns a key group. Bind it to the first record as
        // modified by the options before it, then reuse that binding.
        for (spec, d, bound) in &mut fields {
            let binding = bound.is_none();
            if binding {
                *bound = Some(if spec.contains(['/', '@']) {
                    crate::groups::select_keys(spec, &mut row, false).ok()?
                } else {
                    // Flatten deletes a direct key without compiling a
                    // reader. A later fuzzy lookup still resolves anew.
                    for key in spec.split(',').filter(|key| !key.starts_with('!')) {
                        crate::expr::probe_literal(key);
                    }
                    crate::groups::available(spec, &row).ok()?
                });
                crate::groups::annotation_keys(&row, bound.as_mut()?, id);
            }
            for k in bound.as_ref()? {
                let val = if let Some((parent, leaf)) = k.rsplit_once('/') {
                    if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                        if let Err(e) = crate::groups::container_exists(&row, k) {
                            eprintln!("{e}");
                            return Some(Flow::Exit(255));
                        }
                    }
                    if crate::expr::absent_parent(&row, k).is_some()
                        && crate::expr::chain_alias(k).is_some_and(|alias| alias != *k)
                    {
                        flatten(&mut row, k.clone(), Value::Null, *d, &sep)?;
                        continue;
                    }
                    let node = crate::expr::path_mut(&mut row, parent)?;
                    if node.is_null() {
                        *node = Row::new().into();
                    }
                    let Some(obj) = node.as_object_mut() else {
                        eprintln!("Cannot flatten into non-hash reference, skipping spec {k}");
                        continue;
                    };
                    obj.remove(leaf)
                } else if !binding
                    && !row.contains_key(k)
                    && row.contains_key("")
                    && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
                {
                    // Once the group has bound, a missing path yields an
                    // empty component list. Perl pops undef and deletes
                    // the empty-string key, if present.
                    row.remove("")
                } else {
                    row.remove(k)
                };
                let value = val.unwrap_or(Value::Null);
                // Only a scalar or null writes the selected key back.
                // Never cache every child name from an arbitrary schema.
                if *d == 0 || !matches!(value.inner(), Value::Object(_) | Value::Array(_)) {
                    crate::expr::bind_chain_key(k, k);
                }
                flatten(&mut row, k.clone(), value, *d, &sep)?;
            }
        }
        // A later write through a lookbehind reference must see the
        // flattened shape, including the removal of the source key.
        if let Some((tag, original)) = id.zip(prior) {
            // Deleting and reconstructing a parent through a slash
            // separator is a STORE on a tied annotation even when all
            // the nested values compare equal.
            let recreated = |key: &str| {
                sep == "/"
                    && Value::is_annotation(tag)
                    && fields.iter().any(|(_, _, keys)| {
                        keys.as_ref()
                            .is_some_and(|names| names.iter().any(|name| name == key))
                    })
            };
            let fields: Vec<_> = original
                .keys()
                .filter(|k| !row.contains_key(*k))
                .chain(
                    row.keys()
                        .filter(|k| row.get(*k) != original.get(*k) || recreated(k)),
                )
                .map(|k| k.replace('/', r"\/"))
                .collect();
            crate::snippets::ChainPerl::patch(tag, &row, fields.iter()).ok()?;
            if tag & SUBSTREAM_ROW != 0 {
                crate::snippets::revise(tag, &row);
            }
        }
        forward(out, row, id)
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
            "--key" | "-k" => fields.push(it.next()?.clone()),
            "--topn" | "-n" => n = it.next()?.parse::<i64>().ok()?,
            "--delimiter" => sep = it.next()?.clone(),
            _ => return None,
        }
    }
    if n == 0 {
        return None;
    }
    let mut seen = HashMap::new();
    let spec = fields.join(",");
    let mut bound = false;
    Some(Box::new(move |line, out| {
        let Some(data) = line else {
            return Some(Flow::Next);
        };
        let mut row = decode(data, false)?;
        if !bound {
            fields = if spec.is_empty() {
                vec![]
            } else {
                let selected = match crate::groups::written_out(|| {
                    crate::groups::select(&spec, &mut row)
                }) {
                    Ok(keys) => keys,
                    Err(e) => {
                        eprintln!("{e}");
                        return Some(Flow::Exit(crate::json::record_error()));
                    }
                };
                selected
            };
            crate::groups::annotation_keys(&row, &mut fields, crate::json::row_id(data));
            bind_group_names(&mut fields, &mut row)?;
            bound = true;
        }
        let mut group = String::new();
        let mut reference = false;
        for k in &fields {
            let mut missing = Value::Null;
            let value = if crate::json::row_id(data).is_some_and(Value::is_annotation)
                && !k.contains('/')
                && !row.contains_key(k)
            {
                &mut missing
            } else {
                crate::expr::path_mut(&mut row, k)?
            };
            if value.is_null() {
                eprintln!("Use of uninitialized value in concatenation (.) or string");
            }
            reference |= value.is_fresh_container();
            let str_value = value.text();
            group.push_str(&str_value);
            if matches!(value, Value::Compared(_) | Value::ExactKey(_))
                || matches!(value, Value::Number(Number::Float(n)) if !n.is_finite())
                || *crate::value::PURE
                    && matches!(value, Value::Number(crate::value::Number::Int(_)))
            {
                *value = str_value.into();
            }
            group.push_str(&sep);
        }
        // Each record owns fresh references. Reusing an allocation
        // must not suppress a later group, even with identical contents.
        let position = if reference && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
        {
            1
        } else {
            let count = seen.entry(group).or_insert(0i64);
            *count += 1;
            *count
        };
        if position <= n {
            forward(out, row, crate::json::row_id(data))?;
        }
        Some(Flow::Next)
    }))
}

// KeyGroups probes a literal on the first row before returning
// the path cached by an earlier in-memory snippet.
fn bind_group_names(names: &mut [String], row: &mut Row) -> Option<()> {
    for name in names {
        if let Some(resolved) = crate::expr::chain_alias(name) {
            crate::expr::path_mut(row, name)?;
            *name = resolved;
        } else {
            crate::expr::bind_chain_key(name, name);
        }
    }
    Some(())
}

fn delta(args: &[String]) -> Option<Operation> {
    let mut fields = select(args)?;
    if fields.is_empty() {
        return None;
    }
    let mut previous: Option<(Row, Option<u64>, bool)> = None;
    let mut bound = false;
    Some(Box::new(move |line, out| {
        let Some(data) = line else {
            return Some(Flow::Next);
        };
        let mut row = decode(data, false)?;
        let current = crate::json::row_id(data);
        let mut repeated = false;
        if let Some((mut last, id, duplicate)) = previous.take() {
            // Delta selects fields on the first complete pair. A lone
            // row never invokes KeySpec, even for an invalid path.
            if !bound {
                fields = crate::groups::select(&fields.join(","), &mut last).ok()?;
                crate::groups::annotation_keys(&last, &mut fields, id);
                bind_group_names(&mut fields, &mut last)?;
                bound = true;
            }
            repeated = id.is_some() && id == current;
            if id.is_some() {
                crate::snippets::consume_revision(&mut last, id);
            }
            for k in &fields {
                let next = crate::expr::path_mut(&mut row, k)?;
                let old = crate::expr::path_mut(&mut last, k)?;
                // Perl tested truth here, so a counter at 0 lost its
                // delta. Only a missing value has no difference.
                let absent = |v: &Value| match v.inner() {
                    Value::Null => true,
                    Value::String(s) => s.is_empty(),
                    _ => false,
                };
                *old = if absent(next) || absent(old) {
                    Value::Null
                } else if matches!(old, Value::PerlRef(_)) || matches!(next, Value::PerlRef(_)) {
                    crate::snippets::ChainPerl::operand("subtract", next, old).ok()?
                } else {
                    let (to, from) = (crate::expr::numeric(next), crate::expr::numeric(old));
                    let difference = to.math(from, "-")?;
                    // Floating subtraction can lose the entire difference
                    // between adjacent counters. Keep an exact delta as
                    // an integer if an NV calculation would change it.
                    let as_float = (next.wide_decimal() || old.wide_decimal())
                        && difference.float() == to.float() - from.float();
                    Value::arithmetic_result(difference, as_float)
                };
            }
            if let Some(id) = id {
                crate::snippets::ChainPerl::patch(id, &last, fields.iter()).ok()?;
                // If two consecutive inputs are the same reference, both
                // see the delta write. A later collector sees its final edit.
                if repeated {
                    row.clone_from(&last);
                }
                if duplicate && crate::value::is_intermediate() {
                    crate::snippets::revise(id, &last);
                }
            }
            forward(out, last, id)?;
        }
        previous = Some((row, current, repeated));
        Some(Flow::Next)
    }))
}

fn duration(s: &str) -> Option<i64> {
    if let Ok(x) = s.parse::<i64>() {
        return Some(x);
    }
    let mut rest = s.trim();
    let mut total = 0_i64;
    while !rest.is_empty() {
        let split = rest.find(|c: char| !c.is_ascii_digit())?;
        let n = rest[..split].parse::<i64>().ok()?;
        rest = rest[split..].trim_start();
        let unit = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let scale = match rest[..unit].to_ascii_lowercase().trim_end_matches('s') {
            "" | "second" | "sec" => 1,
            "m" | "min" | "minute" => 60,
            "h" | "hr" | "hour" => 3600,
            "d" | "day" => 86400,
            "w" | "week" => 604800,
            _ => return None,
        };
        total = total.checked_add(n.checked_mul(scale)?)?;
        rest = rest[unit..].trim_start();
    }
    Some(total)
}
fn resolve_key(row: &Row, spec: &str, bound: &mut Option<String>) -> Option<String> {
    crate::expr::chain_alias(spec).or_else(|| {
        let fuzzy = spec.strip_prefix('@')?;
        Some(
            if crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                crate::expr::fuzzy(row, fuzzy)
            } else {
                bound
                    .get_or_insert_with(|| crate::expr::fuzzy(row, fuzzy))
                    .clone()
            },
        )
    })
}

fn normalize(args: &[String]) -> Option<Operation> {
    let (mut epoch, mut strict, mut field, mut threshold) = (false, false, None, None);
    let mut seconds = None;
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "-e" | "--epoch" => epoch = true,
            "-s" | "--strict" => strict = true,
            "-k" | "--key" => field = Some(it.next()?.clone()),
            "-n" | "--n" | "--threshold" => {
                let raw = it.next()?;
                if raw.parse::<i64>().is_err()
                    && raw.bytes().any(|b| b.is_ascii_digit())
                    && raw.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                {
                    // Digits and dots are a number of seconds, such as 1.5.
                    seconds = Some(raw.parse::<f64>().ok().filter(|x| *x > 0.0)?);
                    threshold = Some((1, true));
                } else {
                    threshold = Some((duration(raw)?, raw.parse::<i64>().is_err()));
                }
            }
            _ => return None,
        }
    }
    let (k, (t, fractional)) = (field?, threshold?);
    crate::expr::register_nested_key(&k);
    if t <= 0 {
        return None;
    }
    let mut prior = None;
    let mut fractional_prior: Option<f64> = None;
    let mut bound = None;
    Some(Box::new(move |line, out| {
        let Some(data) = line else {
            return Some(Flow::Next);
        };
        let mut row = decode(data, false)?;
        let id = crate::json::row_id(data);
        let name = resolve_key(&row, &k, &mut bound);
        let key = name.as_deref().unwrap_or(&k);
        crate::expr::bind_chain_key(k.trim_start_matches('@'), key);
        let v = if crate::groups::missing_tied(&row, key, id) {
            &Value::Null
        } else {
            &*crate::expr::path_mut(&mut row, key)?
        };
        let exact = v.num().float();
        let time = if epoch {
            exact as i64
        } else if let Some(n) = crate::dates::timestamp(&v.text()).filter(|n| *n != 0) {
            n
        } else {
            eprintln!("I can't understand Key: {k}, with value: {}", v.text());
            return Some(Flow::Exit(25));
        };
        let current = time / t * t;
        let reuse = !strict && prior.is_some() && prior == current.checked_sub(t);
        if !reuse {
            prior = Some(current);
        }
        // Date::Manip yields a floating threshold. Comparing the previous
        // period as an integer changes the scalar reused for this row.
        let value = if let Some(step) = seconds {
            // A fractional period needs the unrounded time and threshold.
            let time = if epoch { exact } else { time as f64 };
            let current = (time / step).trunc() * step;
            if strict || fractional_prior != Some(current - step) {
                fractional_prior = Some(current);
            }
            // A whole number of seconds prints without a fraction.
            match fractional_prior? {
                whole if whole.fract() == 0.0 && whole.abs() < 9e15 => (whole as i64).into(),
                other => Value::from(other),
            }
        } else if fractional && !reuse {
            Value::from(prior? as f64)
        } else {
            prior?.into()
        };
        let dest = format!("n_{}", k.replacen('/', "_", 1));
        row.insert(dest.clone(), value);
        if let Some(tag) = id {
            let path = dest.replace('/', r"\/");
            crate::snippets::ChainPerl::patch(tag, &row, std::iter::once(&path)).ok()?;
        }
        forward(out, row, id)
    }))
}

// Annotation ties the first record in each group. A FETCH on that
// record is a copy. Coercing the copy must never register a STORE
// that would overwrite a later member's field.
fn evaluate(expr: &Expr, row: &mut Row, line: u64, id: Option<u64>) -> Option<Value> {
    if id.is_some_and(Value::is_annotation) {
        expr.run_tied(row, line, |row, key| {
            if key.contains('/') {
                crate::groups::missing_tied(row, key, None)
            } else {
                !row.contains_key(key)
            }
        })
    } else {
        expr.run_at(row, line)
    }
}

pub(crate) fn substream(
    args: &[String],
    filename: std::rc::Rc<std::cell::RefCell<String>>,
) -> Option<Operation> {
    let (mut push, mut finish) = substream_stage(args, filename, Default::default())?;
    Some(Box::new(move |line, out| match push(line, out)? {
        Flow::Next => finish(out),
        exit => Some(exit),
    }))
}

// Private tag on a row still needed by a substream end predicate.
const SUBSTREAM_ROW: u64 = 1 << 52;
pub(crate) type AfterPush = Box<dyn FnMut(&mut Vec<u8>) -> Option<Flow>>;

pub(crate) fn substream_stage(
    args: &[String],
    filename: std::rc::Rc<std::cell::RefCell<String>>,
    buffered: std::rc::Rc<std::cell::Cell<bool>>,
) -> Option<(Operation, AfterPush)> {
    enum Predicate {
        Native(Box<Expr>),
        Script(Box<crate::snippets::Evaluator>),
    }
    impl Predicate {
        fn test(
            &mut self,
            row: &mut Row,
            line: u64,
            filename: &str,
            out: &mut Vec<u8>,
            tied: Option<u64>,
        ) -> Option<bool> {
            match self {
                Self::Native(e) => Some(truth(&evaluate(e, row, line, tied)?)),
                Self::Script(vm) => vm.matches(row, line, filename, out, tied),
            }
        }
    }
    let mut begin = None;
    let mut end = None;
    let js = args.windows(2).any(|p| {
        p[0] == "--lang" && matches!(p[1].as_str(), "js" | "javascript" | "ts" | "typescript")
    });
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let code = it.next()?;
        if flag == "--lang" {
            continue;
        }
        let predicate = if let Some(e) = Expr::ordered(code).filter(|_| !js) {
            Predicate::Native(Box::new(e))
        } else {
            Predicate::Script(Box::new(
                crate::snippets::Evaluator::predicate(code.clone(), js).ok()?,
            ))
        };
        match flag.as_str() {
            "--begin" | "-b" => begin = Some(predicate),
            "--end" | "-e" => end = Some(predicate),
            _ => return None,
        }
    }
    let mut line_no = 0;
    let mut end_line = 0;
    let mut previous = None;
    let active = std::rc::Rc::new(std::cell::Cell::new(false));
    let pending = std::rc::Rc::new(std::cell::RefCell::new(None));
    let to_finish = pending.clone();
    let end_active = active.clone();
    let end_filename = filename.clone();
    let has_end = end.is_some();
    let mut seen = false;
    // The substream ends once. Perl's stage inside a chain could not stop
    // its upstream, so it began another range on the next begin match, and
    // with no begin snippet it passed every record after the end.
    let finished = std::rc::Rc::new(std::cell::Cell::new(false));
    let ended = finished.clone();
    let push: Operation = Box::new(move |line, out| {
        let Some(line) = line else {
            return Some(Flow::Exit(i32::from(!seen)));
        };
        if finished.get() {
            return Some(Flow::Next);
        }
        let id = crate::json::row_id(line);
        let mut row = match previous.take() {
            Some((tag, prior)) if id == Some(tag) => prior,
            _ => decode(line, false)?,
        };
        line_no += 1;
        let tied = id.filter(|tag| Value::is_annotation(*tag));
        let prior = id
            .filter(|_| {
                !active.get()
                    && begin.is_some()
                    && !(tied.is_some() && matches!(begin, Some(Predicate::Script(_))))
            })
            .map(|_| row.clone());
        if !active.get() {
            active.set(match &mut begin {
                None => true,
                Some(expr) => expr.test(&mut row, line_no, &filename.borrow(), out, tied)?,
            });
        }
        if let Some(tag) = id {
            if let Some(original) = prior {
                let fields = original
                    .keys()
                    .filter(|k| !row.contains_key(*k))
                    .chain(row.keys().filter(|k| row.get(*k) != original.get(*k)))
                    .map(|k| k.replace('/', r"\/"))
                    .collect::<Vec<_>>();
                crate::snippets::ChainPerl::patch(tag, &row, fields.iter()).ok()?;
            }
            previous = Some((tag, row.clone()));
        }
        if active.get() {
            seen = true;
            let track = buffered.get() && has_end;
            let id = id.or_else(|| track.then(|| Value::new_id(false) | SUBSTREAM_ROW));
            if id.is_some() && crate::value::is_intermediate() {
                forward(out, row.clone(), id)?;
            } else {
                json(out, &row)?;
            }
            if has_end {
                pending.replace(Some((id, row, track)));
            }
        }
        Some(Flow::Next)
    });
    // In a chain, push_record calls the entire downstream pipeline
    // before the predicate runs. A tied record must not expose an end
    // edit early, even when the next consumer uses the same interpreter.
    let finish: AfterPush = Box::new(move |out| {
        let Some((id, mut row, track)) = to_finish.take() else {
            return Some(Flow::Next);
        };
        let expr = end.as_mut()?;
        if id.is_some_and(|tag| tag & SUBSTREAM_ROW != 0) {
            crate::snippets::refresh_row(&mut row, id);
        }
        end_line += 1;
        let tied = id.filter(|tag| Value::is_annotation(*tag));
        let patch = tied.filter(|_| matches!(expr, Predicate::Native(_)));
        let before = (track || patch.is_some()).then(|| row.clone());
        // Buffered consumers can retain an ordinary record, too. Use
        // its live identity so their final snapshot includes end edits.
        let result = expr.test(&mut row, end_line, &end_filename.borrow(), out, id);
        if let Some((tag, original)) = patch.zip(before.as_ref()) {
            let changes = row
                .keys()
                .filter(|k| row.get(*k) != original.get(*k))
                .map(|k| k.replace('/', r"\/"))
                .collect::<Vec<_>>();
            crate::snippets::ChainPerl::patch(tag, &row, changes.iter()).ok()?;
        }
        if let Some(id) = id.filter(|_| track && before.as_ref().is_some_and(|prior| prior != &row))
        {
            crate::snippets::revise(id, &row);
        }
        match result {
            Some(true) => {
                end_active.set(false);
                ended.set(true);
                Some(Flow::Exit(0))
            }
            Some(false) => Some(Flow::Next),
            None => {
                eprintln!("substream: end predicate failed");
                Some(Flow::Exit(255))
            }
        }
    });
    Some((push, finish))
}

fn annotate(args: &[String]) -> Option<Operation> {
    if crate::snippets::ChainPerl::has_interpreter() {
        return None;
    }
    let (code, opts) = args.split_last()?;
    let opts = match opts {
        [flags @ .., flag] if flag == "-e" => flags,
        _ => opts,
    };
    let fields = select(opts)?;
    if fields.is_empty() {
        return None;
    }
    let mut groups = crate::groups::RecordKeys::default();
    let expr = Expr::ordered(code)?;
    expr.dest()?;

    let escaped: Vec<_> = fields
        .iter()
        .filter(|k| !k.starts_with(['!', '@']) && k.contains(r"\/"))
        .map(|k| (k.clone(), k.replace(r"\/", "/")))
        .collect();
    struct Annotation {
        values: Vec<(String, Value)>,
        id: Option<u64>,
    }
    let mut cache: HashMap<String, Annotation> = HashMap::new();
    let mut line = 0;
    Some(Box::new(move |input, out| {
        let Some(data) = input else {
            return Some(Flow::Next);
        };
        let mut row = decode(data, false)?;
        let keys = groups.select(&fields, &mut row).ok()?;
        // Perl probes the literal before joining its path components.
        // A missing escaped leaf appears as null even when the regrouped
        // selector reads a different nested field for the cache key.
        for (literal, joined) in &escaped {
            if keys.contains(joined)
                && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
            {
                crate::expr::path_mut(&mut row, literal)?;
            }
        }
        let mut reference = false;
        let group = keys
            .iter()
            .map(|k| {
                crate::groups::check_index(k, &row).ok()?;
                let v = crate::expr::path_mut(&mut row, k)?;
                reference |= v.is_fresh_container();
                scalar(v)
            })
            .collect::<Option<Vec<_>>>()?
            .join("\x1e");
        if reference && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
            line += 1;
            let value = expr.annotation(&mut row, line, &mut vec![])?;
            *crate::expr::path_mut(&mut row, expr.dest()?)? = value;
            return json(out, &row);
        }
        match cache.entry(group) {
            std::collections::hash_map::Entry::Occupied(e) => {
                for (key, change) in &e.get().values {
                    *crate::expr::path_mut(&mut row, key)? = change.clone();
                    crate::snippets::sync_assignment(&mut row, key);
                }
                if let Some(id) = e.get().id {
                    crate::snippets::ChainPerl::apply_writes(id, &mut row)?;
                }
            }
            std::collections::hash_map::Entry::Vacant(e) => {
                line += 1;
                // Perl's recorder recursively copies plain arrays and
                // hashes before tying them. A later write to a sibling
                // must not undo the change made to this field.
                for value in row.values_mut() {
                    value.detach_annotation();
                }
                if crate::value::is_intermediate() {
                    Value::share_fields(&mut row, true);
                }
                let id = (crate::value::is_intermediate()
                    && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default())
                .then(Value::annotation_id);
                if let Some(tag) = id {
                    crate::snippets::tie_fields(&row, tag);
                }
                let mut stores = Vec::new();
                let value = expr.annotation(&mut row, line, &mut stores)?;
                let dest = expr.dest()?;
                stores.push(
                    crate::expr::absent_parent(&row, dest)
                        .unwrap_or(dest)
                        .to_owned(),
                );
                // Perl ties each field of the first record separately.
                // Subsequent records receive the saved edits in place.
                *crate::expr::path_mut(&mut row, dest)? = value;
                let mut changes = Vec::with_capacity(stores.len());
                for key in stores {
                    // The tied recorder descends into ordinary hashes
                    // and arrays, but not a nested blessed record. Its
                    // write is live and must not become a group default.
                    if key.match_indices('/').any(|(end, _)| {
                        matches!(
                            crate::expr::lookup(&row, &key[..end]).map(Value::inner),
                            Some(Value::Record(_))
                        )
                    }) {
                        crate::snippets::sync_assignment(&mut row, &key);
                        continue;
                    }
                    let change = crate::expr::lookup(&row, &key)?.clone();
                    changes.push((key, change));
                }
                e.insert(Annotation {
                    values: changes,
                    id,
                });
                return forward(out, row, id);
            }
        }
        // Only the first row was copied by the annotation recorder.
        // A later member still belongs to an enclosing substream. Its
        // end predicate runs after a downstream consumer saves the row.
        let id = crate::json::row_id(data).filter(|tag| tag & SUBSTREAM_ROW != 0);
        if let Some(tag) = id {
            crate::snippets::revise(tag, &row);
        }
        forward(out, row, id)
    }))
}

fn pivot(args: &[String]) -> Option<Operation> {
    let [flag, k] = args else {
        return None;
    };
    if !matches!(flag.as_str(), "-f" | "--field") || k.is_empty() {
        return None;
    }
    let is_spec = k.contains(['/', '@']);
    let k = crate::groups::canonical_key(k).to_owned();
    crate::expr::register_nested_key(&k);
    let mut columns: HashMap<String, usize> = HashMap::new();
    let mut removed_keys = std::collections::HashSet::new();
    let mut ordinal = 0;
    let mut bound = None;
    let mut rows = vec![];
    Some(Box::new(move |line, out| {
        if let Some(data) = line {
            let mut row = decode(data, false)?;
            let id = crate::json::row_id(data);
            // push_output can forward the same input twice. The second
            // access sees the key already removed by the first one.
            if !is_spec && id.is_some_and(|id| !removed_keys.insert(id)) {
                row.remove(&k);
            }
            let removed;
            let value = if is_spec {
                let key = resolve_key(&row, &k, &mut bound);
                &*crate::expr::path_mut(&mut row, key.as_deref().unwrap_or(&k))?
            } else {
                removed = if let Some(alias) = crate::expr::chain_alias(&k) {
                    let value = crate::expr::lookup(&row, &alias)
                        .cloned()
                        .unwrap_or_default();
                    row.remove(&k);
                    value
                } else {
                    crate::expr::bind_chain_key(&k, &k);
                    row.remove(&k).unwrap_or(Value::Null)
                };
                &removed
            };
            if value.is_null() && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                eprintln!("Use of uninitialized value $key in hash element");
            }
            ordinal += 1;
            let name = value.group_label(ordinal);
            let n = columns.entry(name.clone()).or_default();
            if *n == rows.len() {
                rows.push(Row::new());
            }
            // Perl removes the grouping key from the original row.
            // A later snapshot must not add it back to a nested cell.
            if !is_spec {
                if let Some(id) = id {
                    crate::snippets::ChainPerl::patch(id, &row, std::iter::once(&k)).ok()?;
                }
            }
            let cell = if crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                Value::Object(row)
            } else {
                Value::Record(row)
            };
            let cell = if let Some(id) = id {
                Value::Shared(id, Box::new(cell))
            } else {
                cell
            };
            rows[*n].insert(name, cell);
            *n += 1;
        } else {
            for mut row in rows.drain(..) {
                if crate::snippets::has_revisions() {
                    crate::snippets::refresh_row(&mut row, None);
                    if !is_spec {
                        for value in row.values_mut() {
                            value.as_object_mut()?.remove(&k);
                        }
                    }
                }
                json(out, &row)?;
            }
        }
        Some(Flow::Next)
    }))
}

fn decollate(args: &[String]) -> Option<Operation> {
    enum Step {
        Split(crate::collate::Input, regex::Regex, String),
        Array(crate::collate::Input, String),
        Hash(crate::collate::Input, String, Option<String>),
        Unpivot(Vec<String>),
    }
    let mut steps = vec![];
    let mut only = false;
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        if flag == "--only" || flag == "-o" {
            only = true;
            continue;
        }
        if !matches!(
            flag.as_str(),
            "-d" | "-D" | "--deaggregator" | "--dldeaggregator"
        ) {
            return None;
        }
        let specs = it.next()?;
        let domain = matches!(flag.as_str(), "--dldeaggregator" | "-D");
        for s in specs.split(|ch| ch == ':' && !domain) {
            let dl = domain && s.contains('(');
            let perl = dl && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default();
            let unescaped;
            let s = if perl {
                unescaped = crate::domain::unescape_snippets(s);
                &*unescaped
            } else {
                s
            };
            // Resolve the delimiter and destination in the same setup
            // scope as the deferred input, including captured variables.
            let plan = perl.then(|| crate::domain::deferred_plan(s)).flatten();
            let factory = if let Some(source) = plan {
                Some(crate::domain::FieldFactory::new(&source)?)
            } else if perl && crate::domain::has_valuation(s) {
                Some(crate::domain::FieldFactory::new(s)?)
            } else {
                None
            };
            let lowered;
            let s = if let Some(vm) = &factory {
                lowered = std::borrow::Cow::Owned(vm.instantiate("", None)?);
                &lowered
            } else if perl {
                lowered = crate::domain::expression(s)?;
                &lowered
            } else {
                s
            };
            // A deferred valuation may capture variables initialized
            // before the deaggregator, just as a grouping key does.
            let (setup, s) = if perl && s.contains("<<") {
                let body = *crate::collate::split_terms(s, ';').last()?;
                (s.strip_suffix(body)?, body)
            } else {
                ("", s)
            };
            let (name, raw) = crate::collate::call(s, dl)?;
            // In Perl DL, split(...) calls the built-in at compile time.
            // A bare {{key}} also runs before a current record exists.
            // The <<...>> form delays the lookup until each input row.
            // Bare s and y are substitution and transliteration operators,
            // just as in aggregate expressions. Quote them to name fields.
            if perl
                && (raw.contains(&"s")
                    || raw.contains(&"y")
                    || name == "split"
                    || raw.first().is_some_and(|s| s.trim().starts_with("{{")))
            {
                return None;
            }
            let name = if perl {
                name.strip_prefix('_').unwrap_or(name)
            } else {
                name
            };
            if name == "unpivot" && !dl {
                let skip = raw.first() == Some(&"--skip-missing");
                let fields = &raw[usize::from(skip)..];
                let mut seen = std::collections::HashSet::new();
                if fields.is_empty() || fields.iter().any(|k| k.is_empty() || !seen.insert(k)) {
                    return None;
                }
                steps.push(Step::Unpivot(
                    fields.iter().map(|s| s.to_string()).collect(),
                ));
                continue;
            }
            let args = raw
                .iter()
                .map(|x| x.trim_matches(['\'', '"']))
                .collect::<Vec<_>>();
            let source = |s: &str| {
                let spec = if perl { *raw.first()? } else { s };
                if !setup.is_empty() && spec.starts_with("<<") {
                    return crate::collate::Input::dlkey(&format!("{setup} {spec}"), false);
                }
                let mut source = crate::collate::Input::parse(spec, dl, false)?;
                if let Some(factory) = &factory {
                    source.bind_closure(factory);
                }
                Some(source)
            };
            steps.push(match (name, args.as_slice()) {
                ("unarray", [src, dst]) => Step::Array(source(src)?, dst.to_string()),
                ("unhash", [src, k, ..]) if args.len() <= 3 => Step::Hash(
                    source(src)?,
                    k.to_string(),
                    args.get(2).map(|s| s.to_string()),
                ),
                ("split", [src, delim, dst]) if perl => Step::Split(
                    source(src)?,
                    if raw[1] == "undef" {
                        eprintln!(
                            "Use of uninitialized value $value in concatenation (.) or string"
                        );
                        crate::collate::field_regex("", false)?
                    } else {
                        crate::collate::field_regex(delim, false)?
                    },
                    dst.to_string(),
                ),
                ("split", [src, delim, dst]) => {
                    let pat = if let Some(body) =
                        delim.strip_prefix('/').and_then(|s| s.strip_suffix("/i"))
                    {
                        format!("(?i){body}")
                    } else if let Some(body) =
                        delim.strip_prefix('/').and_then(|s| s.strip_suffix('/'))
                    {
                        body.to_owned()
                    } else {
                        regex::escape(delim)
                    };
                    Step::Split(
                        crate::collate::Input::parse(src, false, false)?,
                        regex::Regex::new(&pat).ok()?,
                        dst.to_string(),
                    )
                }
                _ => return None,
            })
        }
    }
    fn apply(steps: &mut [Step], row: &Row, out: &mut Vec<u8>, only: bool) -> Option<Flow> {
        let Some((op, rest)) = steps.split_first_mut() else {
            return json(out, row);
        };
        let mut emit = |k: &String, v: Value, more: Option<(&String, &Value)>| -> Option<Flow> {
            let mut child = row.clone();
            child.insert(k.clone(), v);
            if let Some((key, value)) = more {
                child.insert(key.clone(), value.clone());
            }
            if only {
                // TS compares cloned JSON by strict identity, so arrays and
                // objects count as changed even if their contents are equal.
                child.retain(|key, value| value.is_container() || row.get(key) != Some(value));
            }
            apply(rest, &child, out, only)
        };
        let source = match op {
            Step::Array(src, _) | Step::Hash(src, ..) | Step::Split(src, ..) => {
                if let crate::collate::Input::Key(key) = src {
                    if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                        if let Some(spec) = key.strip_prefix('@') {
                            let resolved = crate::expr::fuzzy(row, spec);
                            crate::expr::bind_chain_key(spec, &resolved);
                            *key = resolved;
                        }
                    }
                }
                src.get(row)
            }
            Step::Unpivot(..) => Ok(std::borrow::Cow::Borrowed(&Value::Null)),
        };
        let value = match source {
            Ok(value) => value,
            Err(err) => {
                if crate::exit_code(&err).is_none() {
                    eprintln!("{err}");
                }
                return Some(Flow::Exit(crate::exit_code(&err).unwrap_or(255)));
            }
        };
        match op {
            Step::Unpivot(fields) => {
                if row.contains_key("key") || row.contains_key("value") {
                    eprintln!("unpivot: record already contains key or value");
                    return Some(Flow::Exit(1));
                }
                let mut child = if only { Row::new() } else { row.clone() };
                for field in fields.iter() {
                    child.remove(field);
                }
                for field in fields.iter() {
                    if let Some(value) = row.get(field) {
                        child.insert("value".into(), value.clone());
                    } else {
                        continue;
                    }
                    child.insert("key".into(), field.clone().into());
                    if let exit @ Flow::Exit(_) = apply(rest, &child, out, only)? {
                        return Some(exit);
                    }
                }
            }
            Step::Array(_, dst) => {
                if !value.is_null() {
                    let Some(a) = value.as_array() else {
                        if crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                            return Some(Flow::Next);
                        }
                        eprintln!("Can't use scalar as an ARRAY ref");
                        return Some(Flow::Exit(255));
                    };
                    for v in a {
                        if let exit @ Flow::Exit(_) = emit(dst, v.clone(), None)? {
                            return Some(exit);
                        }
                    }
                }
            }
            Step::Hash(_, key, val) => {
                if !value.is_null() {
                    let Some(map) = value.as_object() else {
                        if crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                            return Some(Flow::Next);
                        }
                        eprintln!("Can't use scalar as a HASH ref");
                        return Some(Flow::Exit(255));
                    };
                    for (k, v) in map {
                        if let exit @ Flow::Exit(_) =
                            emit(key, k.clone().into(), val.as_ref().map(|name| (name, v)))?
                        {
                            return Some(exit);
                        }
                    }
                }
            }
            Step::Split(_, pat, dst) => {
                if value.is_null() && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
                {
                    eprintln!("Use of uninitialized value $values in split");
                }
                let text = value.text();
                if !text.is_empty() {
                    // Perl split with a negative limit retains the trailing
                    // empty field, but suppresses a zero-width start match.
                    // Capturing groups become extra fields, including null
                    // for a group that did not participate in this match.
                    let mut start = 0;
                    for captures in pat.captures_iter(&text) {
                        let m = captures.get(0)?;
                        if m.range() == (0..0) {
                            continue;
                        }
                        if let exit @ Flow::Exit(_) =
                            emit(dst, text[start..m.start()].into(), None)?
                        {
                            return Some(exit);
                        }
                        for part in captures.iter().skip(1) {
                            let value = part.map_or(Value::Null, |m| m.as_str().into());
                            if let exit @ Flow::Exit(_) = emit(dst, value, None)? {
                                return Some(exit);
                            }
                        }
                        start = m.end();
                    }
                    if let exit @ Flow::Exit(_) = emit(dst, text[start..].into(), None)? {
                        return Some(exit);
                    }
                }
            }
        }
        Some(Flow::Next)
    }
    Some(records(move |mut row, out| {
        if crate::value::is_intermediate() {
            Value::share_fields(&mut row, false);
        }
        apply(&mut steps, &row, out, only)
    }))
}

// The DB file is Perl's left-hand side. Within a key, matches retain DB
// order. Perl emits unmatched DB keys in randomized hash order. This
// implementation emits those groups in ascending key order.
fn join(args: &[String]) -> Option<Operation> {
    let (mut left, mut right, mut accumulate) = (false, false, false);
    let mut fields = vec![];
    let mut it = args.iter();
    let mut operation = None;
    let mut js = false;
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--lang" => {
                js = matches!(
                    it.next()?.as_str(),
                    "js" | "javascript" | "ts" | "typescript"
                )
            }
            "--outer" => {
                left = true;
                right = true;
            }
            "--left" => left = true,
            "--right" => right = true,
            "--inner" => {}
            "--operation" => operation = Some(it.next()?.clone()),
            "--accumulate-right" => accumulate = true,
            s if !s.starts_with('-') => fields.push(s),
            _ => return None,
        }
    }
    let [input, db, path] = fields.as_slice() else {
        return None;
    };
    let input = input.split(',').map(str::to_owned).collect::<Vec<_>>();
    let db = db.split(',').map(str::to_owned).collect::<Vec<_>>();
    for key in &input {
        crate::expr::register_nested_key(key);
    }
    // Perl installs the override only for a true option value.
    let mut program = if let Some(code) = operation.filter(|s| js || (!s.is_empty() && s != "0")) {
        let keys = input.iter().chain(&db).cloned().map(Value::from).collect();
        Some(crate::snippets::Evaluator::join(code, js, keys).ok()?)
    } else {
        None
    };
    if !crate::files::is_input(path) {
        return None;
    }
    // Perl fetches a reference for each join key, which leaves a null
    // in both records when a field does not exist. TS reads without writing.
    let ts = js || crate::groups::TYPESCRIPT.get().copied().unwrap_or_default();
    let mut bindings = HashMap::<String, String>::new();
    let mut group = move |row: &mut Row, fields: &[String]| -> Option<String> {
        fields
            .iter()
            .map(|key| {
                // Perl compiles a fuzzy join spec on its first lookup.
                // If a later row lacks the bound field it gets a null
                // at that path, not a new field using the short prefix.
                let name = match key.strip_prefix('@') {
                    Some(spec) if !ts => bindings
                        .entry(key.clone())
                        .or_insert_with(|| crate::expr::fuzzy(row, spec))
                        .as_str(),
                    _ => key.as_str(),
                };
                if !ts {
                    // Perl opens the lookup file while constructing the
                    // chain, before upstream snippets resolve {{field}}.
                    // Bind flat names too, or assigning {{total}} could
                    // overwrite subtotal on the first input record.
                    crate::expr::bind_chain_key(name, name);
                }
                let alias = crate::expr::chain_alias(name);
                let name = alias.as_deref().unwrap_or(name);
                if let Some(value) = crate::expr::lookup(row, name) {
                    return scalar(value);
                }
                if !ts {
                    crate::expr::path_mut(row, name)?;
                }
                Some(String::new())
            })
            .collect::<Option<Vec<_>>>()
            .map(|pieces| pieces.join("\x1e"))
    };
    let mut lookup: HashMap<String, Vec<Row>> = HashMap::new();
    let mut insertion_order = vec![];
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
        // Validate the lookup file just like the primary input. Returning
        // None here would misreport invalid data as a command-line error.
        if simdutf8::basic::from_utf8(bytes).is_err() {
            return Some(Box::new(|_, _| {
                eprintln!("recs: input is not valid UTF-8");
                Some(Flow::Exit(2))
            }));
        }
        let mut row = decode(bytes, false)?;
        let k = group(&mut row, &db)?;
        if js && !lookup.contains_key(&k) {
            insertion_order.push(k.clone());
        }
        if !ts && (program.is_some() || crate::snippets::ChainPerl::current().is_some()) {
            Value::share_fields(&mut row, true);
        }
        lookup.entry(k).or_default().push(row);
    }
    let mut seen = std::collections::HashSet::new();
    Some(Box::new(move |line, out| {
        if let Some(line) = line {
            let mut row = decode(line, false)?;
            let k = group(&mut row, &input)?;
            if let Some(matches) = lookup.get_mut(&k) {
                if matches.len() > 1
                    && !ts
                    && (program.is_some() || crate::value::is_intermediate())
                {
                    if program.is_some() {
                        crate::snippets::ChainPerl::next_record();
                    }
                    Value::share_fields(&mut row, false);
                }
                for item in matches {
                    if accumulate {
                        if let Some(vm) = &mut program {
                            *item = vm.merge(item, &row).ok()?;
                            continue;
                        }
                        for (name, value) in &row {
                            item.entry(name.clone()).or_insert_with(|| value.clone());
                        }
                    } else {
                        if let Some(vm) = &mut program {
                            let r = vm.merge(item, &row).ok()?;
                            json(out, &r)?;
                            continue;
                        }
                        let mut merged = row.clone();
                        merged.extend(item.clone());
                        json(out, &merged)?;
                    }
                }
                if js || left != accumulate {
                    seen.insert(k);
                }
            } else if right {
                json(out, &row)?;
            }
        } else if js {
            for k in &insertion_order {
                if (accumulate && seen.contains(k)) || (left && !seen.contains(k)) {
                    for item in &lookup[k] {
                        json(out, item)?;
                    }
                }
            }
        } else if left || accumulate {
            // With --left every unmatched db record follows, and with
            // --accumulate-right the accumulated ones as well. Without
            // --left Perl printed nothing: the matched records are the
            // result of the join.
            let mut remaining: Vec<_> = lookup
                .iter()
                .filter(|(name, _)| seen.contains(*name) != left)
                .collect();
            remaining.sort_unstable_by_key(|(k, _)| *k);
            for (_, rows) in remaining {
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
    let fast_opts = crate::arguments::fast_options(opts);
    let fast = fast_opts.is_some();
    // Later Perl expressions can consume overloaded objects or dualvars.
    // Plan them in the existing interpreter before reading the stream.
    if !fast && crate::snippets::ChainPerl::has_interpreter() {
        return None;
    }
    let opts = fast_opts.as_deref().unwrap_or(opts);
    let (mut after, mut before, mut context) = (0usize, 0usize, 0usize);
    let mut invert = false;
    let mut code = None;
    let mut diagnostic = String::new();
    let mut verbose = false;
    let mut chomp = false;
    let mut it = opts.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-e" if code.is_none() => code = Some(it.next()?),
            // These flags make neighbouring rows available to arbitrary
            // xform code. Expressions accepted below cannot refer to them.
            "-A" | "-B" | "-C" | "--after" | "--before" | "--context" if cmd == "xform" => {
                it.next()?.parse::<usize>().ok()?;
            }
            "-v" if cmd == "grep" => invert = true,
            "-v" | "--verbose" if cmd == "assert" => verbose = true,
            "-c" | "--chomp" if cmd == "eval" => chomp = true,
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
            s if !s.starts_with('-') && code.is_none() => {
                // Positional Perl snippets end option processing. Let the
                // input reader handle any remaining arguments as filenames.
                if !fast
                    && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
                    && it.len() != 0
                {
                    return None;
                }
                code = Some(a)
            }
            _ => return None,
        }
    }
    if context > 0 {
        after = context;
        before = context;
    }
    let code = code?.clone();
    let expr = if fast {
        Expr::parse(&code, true)?
    } else {
        Expr::ordered(&code)?
    };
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
        let mut row = decode(data, fast)?;
        if crate::json::is_internal() && crate::snippets::has_revisions() {
            crate::snippets::refresh_row(&mut row, None);
        }
        let tied = crate::json::row_id(data).filter(|id| Value::is_annotation(*id));
        let result = evaluate(&expr, &mut row, number, tied)?;
        if (crate::json::is_internal() && data.contains(&b'\t')) || crate::value::is_intermediate()
        {
            if let Some(dest) = expr.dest() {
                crate::snippets::sync_assignment(&mut row, dest);
                if let Some(tag) = tied.filter(|_| !dest.contains('/')) {
                    crate::snippets::ChainPerl::patch(tag, &row, std::iter::once(&dest.to_owned()))
                        .ok()?;
                }
            }
        }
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
                forward(out, row, tied)
            }
            "eval" => {
                if chomp && !fast && result.is_null() {
                    eprintln!("Use of uninitialized value $value in scalar chomp");
                }
                let value = scalar(&result)?;
                out.extend_from_slice(
                    if chomp {
                        value.strip_suffix('\n').unwrap_or(&value)
                    } else {
                        &value
                    }
                    .as_bytes(),
                );
                out.push(10);
                Some(Flow::Next)
            }
            "assert" if !truth(&result) => {
                eprintln!(
                    "Assertion failed! {diagnostic}\nExpression: « {code} »\nFilename: {}\nLine: {number}",
                    crate::files::current()
                );
                if verbose {
                    eprintln!("Record: $r = {}", Value::Object(row));
                }
                Some(Flow::Exit(255))
            }
            _ => forward(out, row, tied),
        }
    }))
}

pub(crate) fn stage(args: &[String]) -> Option<Operation> {
    // A pipeline already separated the records and removed the LF.
    if let [cmd, opts @ ..] = args {
        if cmd == "fromcsv" {
            return crate::delimited::csv_records(&options(opts));
        }
    }
    parse(args)
}

pub fn parse(args: &[String]) -> Option<Operation> {
    let cmd = args[0].as_str();
    let opts = &args[1..];
    match cmd {
        "tojsonarray" if opts.is_empty() => {
            let mut first = true;
            Some(Box::new(move |line, out| {
                if let Some(data) = line {
                    out.push(if first { b'[' } else { b',' });
                    first = false;
                    // Untagged private floats also carry extra precision.
                    // Format them once at the public JSON boundary.
                    if crate::json::is_internal() {
                        crate::value::write_row(out, &decode(data, false)?).ok()?;
                    } else {
                        out.extend_from_slice(data);
                    }
                    out.push(10);
                } else {
                    if first {
                        out.push(b'[')
                    }
                    out.extend_from_slice(b"]\n")
                }
                Some(Flow::Next)
            }))
        }
        "validate" => crate::validate::parse(opts),
        "asofjoin" => crate::asofjoin::parse(opts),
        "toptable" => crate::pivot::parse(opts),
        "join" => join(opts),
        "fromfixed" => crate::fixed::parse(&options(opts)),
        "fromapache" | "fromxferlog" => crate::logs::parse(cmd, opts),
        "delta" => delta(&options(opts)),
        "flatten" => transform(&options(opts)),
        "topn" => top(&options(opts)),
        "normalizetime" => normalize(&options(opts)),
        "substream" => substream(opts, std::rc::Rc::new(std::cell::RefCell::new("-".into()))),
        "annotate" => annotate(opts),
        "stream2table" => pivot(opts),
        "decollate" => decollate(opts),
        "grep" | "xform" | "eval" | "assert" => ordered_snippet(cmd, opts),
        "fromcsv" | "fromsplit" | "tocsv" => crate::delimited::parse(cmd, &options(opts)),
        _ => crate::text::parse(cmd, opts),
    }
}

#[test]
fn typescript_duration() {
    assert_eq!(duration("3d 2h"), Some(266400));
    assert_eq!(duration("1 day 2 hours 30 minutes"), Some(95400));
}
