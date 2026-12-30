//! Start a single evaluator for a user program at plan creation. The child
//! receives records on a private pipe, separate from user program stdin.
//! Rust owns the record stream, ordering, grouping and output serialization.
use crate::expr::{fuzzy, truth};
use crate::value::{write_row, Number, Row, Value};
use regex::Regex;
use std::{
    collections::{HashMap, VecDeque},
    env,
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, ChildStdout, Command, Stdio},
};

#[derive(Default, PartialEq, Clone, Copy)]
enum Language {
    #[default]
    Perl,
    PerlSdk,
    Python,
    Javascript,
}
impl Language {
    fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "perl" | "pl" => Self::PerlSdk,
            "python" | "py" => Self::Python,
            "javascript" | "js" | "typescript" | "ts" => Self::Javascript,
            _ => return None,
        })
    }
    fn validate(args: &[String]) -> io::Result<()> {
        let mut iter = args.iter().take_while(|s| s.as_str() != "--");
        while let Some(arg) = iter.next() {
            let language = if matches!(arg.as_str(), "--lang" | "-l") {
                iter.next().map(String::as_str)
            } else {
                arg.strip_prefix("--lang=")
            };
            if let Some(lang) = language {
                if Self::parse(lang).is_none() && lang != "fast" {
                    return Err(io::Error::other(format!(
                        "Unknown snippet language: {lang}"
                    )));
                }
            }
        }
        Ok(())
    }
    fn interpreter(self) -> Command {
        let (name, program) = match self {
            Self::Perl | Self::PerlSdk => (
                "perl",
                concat!(
                    include_str!("../../src/snippets/perl/RecsSDK.pm"),
                    "\n",
                    include_str!("../snippets/record.pl"),
                    include_str!("../snippets/site.pl"),
                    include_str!("../snippets/operation.pl"),
                    "\n",
                    include_str!("../snippets/worker.pl")
                ),
            ),
            Self::Python => (
                "python3",
                concat!(
                    include_str!("../../src/snippets/python/recs_sdk.py"),
                    "\n",
                    include_str!("../snippets/worker.py")
                ),
            ),
            // The SDK exceeds the Windows command-line limit. Read precisely
            // its byte count without consuming any of the JSON protocol.
            Self::Javascript => (
                "node",
                r#"import fs from 'node:fs';
                const b=Buffer.alloc(Number(process.argv[1]));
                for(let i=0;i<b.length;){
                    const n=fs.readSync(Number(process.env.RECS_REQUEST_FD||0),b,i,b.length-i,null);
                    if(!n)process.exit(1);
                    i+=n;
                }
                await import("data:text/javascript;base64,"+b.toString("base64"));"#,
            ),
        };
        if env::var_os("RECS_TRACE_BACKEND").is_some() {
            eprintln!("recs-snippet={name}");
        }
        let mut cmd = Command::new(
            env::var_os(format!("RECS_SNIPPET_{}", name.to_uppercase()))
                .unwrap_or_else(|| name.into()),
        );
        match self {
            Self::Python => cmd.args(["-u", "-c"]),
            Self::Javascript => cmd.args(["--input-type=module", "-e"]),
            _ => cmd.arg("-e"),
        };
        // The reference PP encoder inspects the scalar flags, including
        // the cached string left behind by interpolating an integer.
        if self == Self::Perl && *crate::value::PURE {
            cmd.env("PERL_JSON_PP_USE_B", "1");
        }
        cmd.arg(program);
        if self == Self::Javascript {
            cmd.arg(include_bytes!("../snippets/worker.js").len().to_string());
        }
        cmd
    }
}
#[derive(Default, Clone)]
struct Options {
    mode: String,
    language: Language,
    code: String,
    pre: String,
    post: String,
    imports: String,
    join_keys: Vec<Value>,
    record_phase: Option<&'static str>,
    files: Vec<String>,
    filename: Option<String>,
    group: Vec<String>,
    key: String,
    diagnostic: String,
    before: usize,
    after: usize,
    pass: bool,
    invert: bool,
    chomp: bool,
    typescript: bool,
    verbose: bool,
    stage: bool,
}
impl Options {
    fn parse(args: &[String]) -> io::Result<Option<Self>> {
        let mut failure = None;
        let options = Self::parse_args(args, |path| {
            std::fs::read_to_string(path)
                .map_err(|e| {
                    // Name the file. The usage text alone reads as a typo.
                    if e.kind() != io::ErrorKind::InvalidData {
                        eprintln!("Cannot read the snippet file {path}: {e}");
                    }
                    failure = Some(e)
                })
                .ok()
        });
        match failure {
            Some(err) if err.kind() == io::ErrorKind::InvalidData => Err(err),
            _ => Ok(options),
        }
    }
    fn parse_args(
        args: &[String],
        mut read_script: impl FnMut(&str) -> Option<String>,
    ) -> Option<Self> {
        let mut o = Options {
            mode: args[0].clone(),
            key: "_chain".into(),
            ..Default::default()
        };
        let mut opts = args[1..].iter().map(String::as_str);
        let mut code = vec![];
        let mut rest = vec![];
        while let Some(arg) = opts.next() {
            let (flag, inline) = if arg.starts_with("--") {
                arg.split_once('=')
                    .map(|(a, b)| (a, Some(b)))
                    .unwrap_or((arg, None))
            } else if arg.len() > 2
                && ["-M", "-m", "-A", "-B", "-C", "-e", "-E"]
                    .iter()
                    .any(|p| arg.starts_with(p))
            {
                (&arg[..2], Some(&arg[2..]))
            } else {
                (arg, None)
            };
            let mut val = || inline.or_else(|| opts.next());
            match flag {
                "--lang" | "-l" => o.language = Language::parse(val()?)?,
                "-e" | "--expr" => code.push(val()?.to_string()),
                "-E" | "--snippet-file" => {
                    let path = val()?;
                    code.push(read_script(path)?);
                }
                "-M" | "-m" => {
                    let module = val()?;
                    let plain = |name: &str| {
                        name.chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':'))
                    };
                    let (name, imports) = module
                        .split_once('=')
                        .filter(|(name, _)| plain(name))
                        .map_or((module, None), |(n, v)| (n, Some(v)));
                    if !plain(name) {
                        // As perl -M does, take any other text as the rest
                        // of the use statement: 'List::Util qw(sum)'.
                        o.imports.push_str(&format!("use {name};\n"));
                        continue;
                    }
                    let spec = match imports {
                        Some(v) => format!(
                            " (split(/,/, '{}', 0))",
                            v.replace('\\', "\\\\").replace('\'', "\\'")
                        ),
                        None if flag == "-m" => " ()".into(),
                        None => String::new(),
                    };
                    o.imports.push_str(&format!("use {name}{spec};\n"));
                }
                "--filename-key" | "--fk" => o.filename = Some(val()?.into()),
                "--pre-snippet" | "--pre" => o.pre = val()?.into(),
                "--post-snippet" | "--post" => o.post = val()?.into(),
                "-A" | "--after" | "--after-context" => o.after = val()?.parse().ok()?,
                "-B" | "--before" | "--before-context" => o.before = val()?.parse().ok()?,
                "-C" | "--context" => {
                    o.before = val()?.parse().ok()?;
                    o.after = o.before;
                }
                "-k" | "--keys" | "--key" if o.mode == "annotate" => o.group.push(val()?.into()),
                "-v" | "--invert-match" if o.mode == "grep" => o.invert = true,
                "-v" | "--verbose" if o.mode == "assert" => o.verbose = true,
                "-d" | "--diagnostic" if o.mode == "assert" => o.diagnostic = val()?.into(),
                "-c" | "--chomp" if o.mode == "eval" => o.chomp = true,
                "--keychain" if o.mode == "generate" => o.key = val()?.into(),
                "--passthrough" if o.mode == "generate" => o.pass = true,
                "--" => {
                    rest.extend(opts.map(str::to_owned));
                    break;
                }
                s if !s.starts_with('-')
                    || s == "-"
                    || (o.language == Language::Perl
                        && (!s.starts_with("--")
                            // Perl xform uses pass_through. An unrecognized
                            // switch can be the start of a Perl expression.
                            || (o.mode=="xform" && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default())
                            || s.starts_with("--{{")
                            || s.starts_with("--$"))
                        && matches!(o.mode.as_str(), "eval" | "grep" | "xform" | "assert")
                        && rest.is_empty()
                        && code.is_empty()) =>
                {
                    rest.push(arg.into());
                    if o.language == Language::Perl
                        && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
                    {
                        // Getopt::Long's require_order stops at the first positional.
                        rest.extend(opts.map(str::to_owned));
                        break;
                    }
                }
                _ => return None,
            }
        }
        if code.is_empty() {
            if rest.is_empty() {
                return None;
            }
            code.push(rest.remove(0));
        }
        if o.mode == "annotate" && o.group.is_empty() {
            return None;
        }
        // Executor::Getopt concatenates repeated -e/-E values literally.
        o.code = if o.language == Language::Perl {
            code.concat()
        } else {
            code.join(";\n")
        };
        // The default Perl executor increments its line counter before
        // the snippet. In an empty expression this is the return value.
        if o.language == Language::Perl
            && o.code.trim().is_empty()
            && matches!(o.mode.as_str(), "eval" | "grep")
        {
            o.code = "$line - 1".into();
        }
        o.files = rest;
        Some(o)
    }
}

// Dynamic SDK calls reuse the same key resolution and comparator logic as
// the command line. Literal {{...}} references take the single-message path.
fn record_method(
    stages: &mut Vec<Option<crate::pipeline::Stage>>,
    op: &str,
    msg: &Row,
) -> io::Result<Value> {
    let invalid = || io::Error::other("invalid record method arguments");
    let r = msg
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let spec = msg
        .get("spec")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    match op {
        "at_eof" => Ok(io::stdin().lock().fill_buf()?.is_empty().into()),
        "read_line" => {
            let mut line = String::new();
            if io::stdin().read_line(&mut line)? == 0 {
                Ok(Value::Null)
            } else {
                Ok(line.into())
            }
        }
        "open_stage" => {
            let mut args = vec![spec.into()];
            args.extend(
                msg.get("other")
                    .and_then(Value::as_array)
                    .ok_or_else(invalid)?
                    .iter()
                    .map(Value::text),
            );
            crate::arguments::normalize(&mut args);
            let stage = crate::pipeline::Stage::parse(&args).ok_or_else(invalid)?;
            let id = stages.len();
            stages.push(Some(stage));
            Ok(id.into())
        }
        "send_stage" | "end_stage" => {
            use std::io::Seek;
            let slot = stages
                .get_mut(spec.parse::<usize>().map_err(io::Error::other)?)
                .ok_or_else(invalid)?;
            let mut bytes = Vec::new();
            if op == "end_stage" {
                let mut out = tempfile::spooled_tempfile(1 << 20);
                slot.take().ok_or_else(invalid)?.close(&mut out)?;
                out.rewind()?;
                out.read_to_end(&mut bytes)?;
            } else {
                let input = match msg.get("other").and_then(Value::as_str) {
                    Some(line) => line.trim_end_matches('\n').as_bytes().to_vec(),
                    None => {
                        let mut data = vec![];
                        crate::value::write_operands(&mut data, r)?;
                        data
                    }
                };
                slot.as_mut()
                    .ok_or_else(invalid)?
                    .feed(&input, &mut bytes)?;
            }
            Ok(String::from_utf8(bytes).map_err(io::Error::other)?.into())
        }
        "parse_group" => Ok(crate::groups::parse(spec)?.into()),
        "sort" => {
            let sort = crate::sort::Sort::parse(&["-k".into(), spec.into()]).ok_or_else(invalid)?;
            let mut rows = msg
                .get("other")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?
                .iter()
                .map(Value::as_object)
                .collect::<Option<Vec<_>>>()
                .ok_or_else(invalid)?
                .into_iter()
                .enumerate()
                .collect::<Vec<_>>();
            rows.sort_by(|(_, a), (_, b)| sort.compare(a, b));
            Ok(Value::Array(
                rows.into_iter().map(|(i, _)| i.into()).collect(),
            ))
        }
        "compare" => {
            let other = msg
                .get("other")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let sort = crate::sort::Sort::parse(&["-k".into(), spec.into()]).ok_or_else(invalid)?;
            Ok((sort.compare(r, other) as i32).into())
        }
        "group" => Ok(Value::Array(
            crate::groups::expand(spec, r)?
                .into_iter()
                .map(Value::String)
                .collect(),
        )),
        "keys" | "vivify" => {
            let k = spec.strip_prefix('@').map(|s| fuzzy(r, s));
            let k = k.as_deref().unwrap_or(spec);
            if op == "keys" && crate::expr::lookup(r, k).is_none() {
                return Ok(Value::Array(vec![]));
            }
            Ok(Value::Array(
                crate::expr::components(k)
                    .map(|s| Value::String(s.into_owned()))
                    .collect(),
            ))
        }
        _ => Err(invalid()),
    }
}
// A codec can round a wide operand or lose a decimal flag before the
// snippet even runs. Preserve original numbers when the returned value
// is the same number. Never retype a string or reinsert a deleted key.
fn retain_numbers(source: &Row, target: &mut Row) {
    fn restore(input: &Value, output: &mut Value) {
        match (input.inner(), output.inner_mut()) {
            (Value::Object(old), Value::Object(new)) => retain_numbers(old, new),
            (Value::Array(old), Value::Array(new)) => {
                for (a, b) in old.iter().zip(new.iter_mut()) {
                    restore(a, b);
                }
            }
            // Perl reads an integer beyond 64 bits as a string of its digits.
            (input, Value::String(digits)) if input.long_integer() == Some(digits.as_str()) => {
                *output = input.clone();
            }
            (
                Value::Literal(_) | Value::Number(Number::Float(_)),
                Value::Number(_) | Value::Literal(_),
            ) => {
                if input != output
                    && input.num().cmp_numeric(output.num()) == Some(std::cmp::Ordering::Equal)
                {
                    *output = input.clone();
                }
            }
            _ => {}
        }
    }
    for (name, new) in target.iter_mut() {
        if let Some(old) = source.get(name) {
            restore(old, new)
        }
    }
}

/// Whether Perl's 15 digits may not give this number back: a decimal
/// the input wrote with more digits than that, or a whole number of
/// sixteen digits or more. Perl holds such an integer exactly, but
/// Cpanel::JSON::XS prints it as a float once it was read as one.
fn long_decimal(value: &Value) -> bool {
    let pair = match value {
        Value::Number(Number::Int(i)) => return i.unsigned_abs() >= 1_000_000_000_000_000,
        Value::Literal(pair) => pair,
        _ => return false,
    };
    if let Number::Int(i) = pair.0 {
        // Also one that Perl holds as a float, such as the product
        // 1700000000123456 of an earlier stage.
        return value.wide_decimal() || i.unsigned_abs() >= 1_000_000_000_000_000;
    }
    if matches!(pair.0, Number::NegativeZero) {
        // Cpanel::JSON::XS prints -0.0 as the string "0" once it was
        // read as a number and as text.
        return true;
    }
    if !matches!(pair.0, Number::Float(_)) {
        return false;
    }
    let float = value.num().float();
    if !float.is_finite() || float == 0. && float.is_sign_negative() {
        // 1e400: a reply has no number for it, and Cpanel::JSON::XS
        // prints null. -0.0 is the string "0" to it, as above.
        return true;
    }
    let token = pair.2.as_deref().unwrap_or(&pair.1).as_bytes();
    let mantissa = token
        .iter()
        .take_while(|c| !matches!(c, b'e' | b'E'))
        .filter(|c| c.is_ascii_digit())
        .skip_while(|c| **c == b'0');
    mantissa.count() > 15
}

/// The places of the numbers in a record that a reply of 15 digits
/// would not give back. The worker is asked which of them the snippet
/// left as they were, because a number it rounded reads the same.
fn exact_paths(row: &Row) -> Vec<Value> {
    fn visit(value: &Value, path: &mut Vec<Value>, paths: &mut Vec<Value>) {
        match value.inner() {
            Value::Object(map) | Value::Record(map) => {
                for (key, child) in map {
                    path.push(key.clone().into());
                    visit(child, path, paths);
                    path.pop();
                }
            }
            Value::Array(list) => {
                for (index, child) in list.iter().enumerate() {
                    path.push(index.into());
                    visit(child, path, paths);
                    path.pop();
                }
            }
            leaf if long_decimal(leaf) => paths.push(Value::Array(path.clone())),
            _ => (),
        }
    }
    let mut paths = vec![];
    let mut path = vec![];
    for (key, child) in row {
        match child {
            Value::Null | Value::Bool(_) | Value::String(_) | Value::Number(Number::Float(_)) => {
                continue
            }
            Value::Number(_) if !long_decimal(child) => continue,
            _ => (),
        }
        path.push(key.clone().into());
        visit(child, &mut path, &mut paths);
        path.pop();
    }
    paths
}

/// Give the long numbers their input form, but for those the worker
/// reports as changed.
fn retain_kept(source: &Row, target: &mut Row, paths: &[Value], changed: Option<&Value>) {
    fn at<'a>(mut value: &'a Value, path: &[Value]) -> Option<&'a Value> {
        for part in path {
            value = match (value.inner(), part) {
                (Value::Object(map) | Value::Record(map), Value::String(key)) => map.get(key)?,
                (Value::Array(list), part) => list.get(part.text().parse::<usize>().ok()?)?,
                _ => return None,
            };
        }
        Some(value)
    }
    fn at_mut<'a>(mut value: &'a mut Value, path: &[Value]) -> Option<&'a mut Value> {
        for part in path {
            value = match (value.inner_mut(), part) {
                (Value::Object(map) | Value::Record(map), Value::String(key)) => {
                    map.get_mut(key)?
                }
                (Value::Array(list), part) => list.get_mut(part.text().parse::<usize>().ok()?)?,
                _ => return None,
            };
        }
        Some(value)
    }
    let changed = changed.and_then(Value::as_array);
    for (index, path) in paths.iter().enumerate() {
        if changed.is_some_and(|list| {
            list.iter().any(|i| i.text().parse::<usize>().ok() == Some(index))
        }) {
            continue;
        }
        let Value::Array(path) = path else {
            continue;
        };
        let Some((Value::String(name), rest)) = path.split_first() else {
            continue;
        };
        let (Some(old), Some(new)) = (source.get(name), target.get_mut(name)) else {
            continue;
        };
        let (Some(old), Some(new)) = (at(old, rest), at_mut(new, rest)) else {
            continue;
        };
        // The places stay from one record to the next, and this record
        // may have something else there.
        if !long_decimal(old) {
            continue;
        }
        // The worker's number is this one when both read the same. It
        // names a place where the snippet stored a string as changed, so
        // a string here is the number as Cpanel::JSON::XS prints one
        // that was read as text.
        let was = old.num().float();
        let reads_same = |now: f64| {
            was == now
                || was.is_finite()
                    && crate::value::decimal(was, false) == crate::value::decimal(now, false)
        };
        let same = match new.inner() {
            Value::Number(_) | Value::Literal(_) => reads_same(new.num().float()),
            Value::String(text) => text.parse::<f64>().is_ok_and(reads_same),
            Value::Null => !was.is_finite(),
            _ => false,
        };
        if same {
            *new = old.clone();
        }
    }
}

fn wire_path(key: &str) -> Value {
    let mut parts = vec![];
    for part in crate::expr::components(key) {
        parts.push(
            match part.strip_prefix('#').and_then(|v| v.parse::<usize>().ok()) {
                Some(i) => Value::Array(vec![i.into()]),
                None => part.into_owned().into(),
            },
        );
    }
    Value::Array(parts)
}

fn restore_record_classes(response: &mut Row) {
    // Type metadata travels separately so a user key can never
    // be mistaken for a type annotation.
    for key in ["record_paths", "shared_paths"] {
        let Some(Value::Array(paths)) = response.remove(key) else {
            continue;
        };
        for path in paths {
            let Some(parts) = path.as_array() else {
                continue;
            };
            let (tag, parts) = if key == "shared_paths" {
                let Some((id, parts)) = parts.split_first() else {
                    continue;
                };
                (id.text().parse::<u64>().ok(), parts)
            } else {
                (None, parts.as_slice())
            };
            let Some((field, rest)) = parts.split_first() else {
                continue;
            };
            let mut current = response.get_mut(&field.text());
            for part in rest {
                current = current.and_then(|node| match node.inner_mut() {
                    Value::Array(list) => list.get_mut(part.text().parse::<usize>().ok()?),
                    value => value.as_object_mut()?.get_mut(&part.text()),
                });
            }
            if let Some(id) = tag {
                if let Some(slot) = current.filter(|v| v.is_fresh_container()) {
                    *slot = Value::Shared(id, Box::new(std::mem::take(slot)));
                }
            } else if let Some(slot @ Value::Object(_)) = current {
                if let Value::Object(row) = std::mem::take(slot) {
                    *slot = Value::Record(row);
                }
            }
        }
    }
}

/// Whether an encoded message has a tag other than a float's. A float is
/// written with a point or an exponent, as serde_json writes it, and one
/// tab. A tagged integer has neither, or two tabs.
fn tagged(message: &[u8]) -> bool {
    memchr::memchr_iter(b'\t', message).any(|at| {
        let token = message[..at]
            .iter()
            .rev()
            .take_while(|c| c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E' | b'+' | b'-'))
            .count();
        let float = message[at - token..at]
            .iter()
            .any(|c| matches!(c, b'.' | b'e' | b'E'));
        !float || message.get(at + 1) == Some(&b'\t')
    })
}
// A non-finite literal cannot appear as a bare word in the RPC protocol.
// The exponent communicates infinity without confusing it with user text.
fn write_message(buf: &mut Vec<u8>, msg: &Row) -> io::Result<()> {
    let start = buf.len();
    crate::value::write_operands(buf, msg)?;
    // No user string contains a literal tab after JSON encoding.
    // Restore private scalar and record tags after Perl decodes the JSON.
    // The tag of a float is not one of those: Perl reads past it.
    if tagged(&buf[start..]) {
        fn visit(
            v: &Value,
            path: &mut Vec<Value>,
            paths: &mut Vec<Value>,
            records: &mut Vec<Value>,
            refs: &mut Vec<Value>,
            aliases: &mut Vec<Value>,
        ) {
            if let Value::Shared(id, _) = v {
                let mut marked = vec![Value::from(*id)];
                marked.extend_from_slice(path);
                aliases.push(Value::Array(marked));
            }
            match v.inner() {
                Value::PerlRef(_) => refs.push(Value::Array(path.clone())),
                Value::Comparison(_) | Value::Compared(_) | Value::ExactKey(_) => {
                    paths.push(Value::Array(path.clone()))
                }
                Value::Number(Number::Float(x)) if x.is_nan() => {
                    paths.push(Value::Array(path.clone()))
                }
                Value::Object(map) | Value::Record(map) => {
                    if matches!(v.inner(), Value::Record(_)) {
                        records.push(Value::Array(path.clone()));
                    }
                    for (key, child) in map {
                        path.push(key.clone().into());
                        visit(child, path, paths, records, refs, aliases);
                        path.pop();
                    }
                }
                Value::Array(list) => {
                    for (index, child) in list.iter().enumerate() {
                        path.push(index.into());
                        visit(child, path, paths, records, refs, aliases);
                        path.pop();
                    }
                }
                _ => (),
            }
        }
        let mut paths = Vec::new();
        let mut records = Vec::new();
        let mut refs = Vec::new();
        let mut aliases = Vec::new();
        for (key, child) in msg {
            visit(
                child,
                &mut vec![key.clone().into()],
                &mut paths,
                &mut records,
                &mut refs,
                &mut aliases,
            );
        }
        buf.pop();
        if !aliases.is_empty() {
            write!(buf, ",\"batch\":{},\"shared_paths\":", EPOCH.get())?;
            Value::Array(aliases).write(buf)?;
        }
        if !refs.is_empty() {
            buf.extend_from_slice(br#","ref_paths":"#);
            Value::Array(refs).write(buf)?;
        }
        if !records.is_empty() {
            buf.extend_from_slice(br#","record_paths":"#);
            Value::Array(records).write(buf)?;
        }
        buf.extend_from_slice(b",\"comparison_paths\":");
        Value::Array(paths).write(buf)?;
        buf.push(b'}');
    }
    let inf = if *crate::value::JSON_XS {
        b"inf"
    } else {
        b"Inf"
    };
    if *crate::value::PURE && memchr::memmem::find(&buf[start..], inf).is_some() {
        let original = buf.split_off(start);
        let (mut quoted, mut escape) = (false, false);
        let mut index = 0;
        while index < original.len() {
            let b = original[index];
            if !quoted && original[index..].starts_with(inf) {
                buf.extend_from_slice(b"1e999");
                index += 3;
                continue;
            }
            if escape {
                escape = false
            } else if quoted && b == b'\\' {
                escape = true
            } else if b == b'"' {
                quoted = !quoted;
            }
            buf.push(b);
            index += 1;
        }
    }
    Ok(())
}
// The Perl worker tags binary writes and unflagged byte strings. JSON
// represents each octet as the corresponding code point on the wire.
fn output_bytes(message: &Row, key: &str, text: String) -> Vec<u8> {
    if message.contains_key(&format!("{key}_octets")) {
        text.chars().map(|c| c as u8).collect()
    } else {
        text.into_bytes()
    }
}
fn take_output(message: &mut Row, key: &str) -> Option<Vec<u8>> {
    let Value::String(text) = message.remove(key)? else {
        return None;
    };
    Some(output_bytes(message, key, text))
}

// Some evaluators belong to pipeline stages or aggregates and are
// destroyed only after their last row has been delivered. Preserve the
// exit code set by a user END block until the outer command returns.
thread_local! {
    static END_STATUS: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}
pub fn end_status() -> Option<i32> {
    END_STATUS.take()
}
struct Worker {
    next_scope: u64,
    ephemeral: bool,
    child: Child,
    outstanding: usize,
    input: Option<Box<dyn Write>>,
    output: BufReader<ChildStdout>,
    active_stdin: Option<BufReader<Box<dyn Read>>>,
    reopened_stdin: bool,
    closed_argv: bool,
    input_is_stdin: bool,
    cwd: Option<std::path::PathBuf>,
    slurp: bool,
    stages: Vec<Option<crate::pipeline::Stage>>,
    keys: Vec<String>,
    bound: bool,
    chain_size: Option<usize>,
    language: Language,
    /// The places of long numbers the worker was told last. It keeps
    /// them until it is told others, as most records have the same.
    exact_sent: Vec<Value>,
}
impl Worker {
    fn shutdown(&mut self) -> io::Result<i32> {
        if self.input.take().is_none() {
            return Ok(0);
        }
        if self.outstanding > 0 {
            let _ = self.child.kill();
        } else if self.language == Language::Perl {
            // Read the optional final frame before wait: an END block can
            // produce more output than fits in a pipe.
            let mut bytes = Vec::new();
            if self
                .output
                .read_until(b'\n', &mut bytes)
                .is_ok_and(|n| n > 0)
            {
                if let Some(text) = crate::json::decode(&bytes, false)
                    .and_then(|mut msg| take_output(&mut msg, "end_output"))
                {
                    crate::direct_print(&text)?;
                }
            }
        }
        Ok(self.child.wait()?.code().unwrap_or(255))
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let graceful = self.outstanding == 0 && self.language == Language::Perl;
        if let Ok(code) = self.shutdown() {
            if graceful && code != 0 {
                END_STATUS.set(Some(code));
            }
        }
    }
}
impl Worker {
    fn new(o: &Options) -> io::Result<Self> {
        Self::start_worker(o).map(|(vm, _)| vm)
    }
    fn start_worker(o: &Options) -> io::Result<(Self, Row)> {
        let mut command = o.language.interpreter();
        command.stdout(Stdio::piped()).env_remove("RECS_REQUEST_FD");
        // Keep fd 0 available to programs run by a snippet. A child
        // inheriting the request pipe could consume the next record or
        // wait forever while the parent waits for the current reply.
        #[cfg(unix)]
        let (mut child, requests) = {
            use std::os::{fd::AsRawFd, unix::process::CommandExt};
            let (reader, writer) = io::pipe()?;
            let fd = reader.as_raw_fd();
            command.env("RECS_REQUEST_FD", fd.to_string());
            // SAFETY: the descriptor stays open through spawn. Only the
            // child changes its flag, using async-signal-safe fcntl.
            unsafe {
                command.pre_exec(move || {
                    if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            (command.spawn()?, writer)
        };
        #[cfg(not(unix))]
        let (mut child, requests) = {
            let mut child = command.stdin(Stdio::piped()).spawn()?;
            let writer = child.stdin.take().unwrap();
            (child, writer)
        };
        let mut vm = Self {
            next_scope: 0,
            ephemeral: false,
            input: Some(Box::new(requests)),
            active_stdin: None,
            reopened_stdin: false,
            closed_argv: false,
            input_is_stdin: false,
            cwd: None,
            slurp: false,
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
            outstanding: 0,
            stages: vec![],
            keys: vec![],
            bound: false,
            chain_size: None,
            language: o.language,
            exact_sent: vec![],
        };
        if o.language == Language::Javascript {
            vm.input
                .as_mut()
                .unwrap()
                .write_all(include_bytes!("../snippets/worker.js"))?;
        }
        let setup = Self::setup(o, &mut vm.keys);
        let response = vm.exchange(&setup)?;
        if let Some(error) = response.get("error") {
            return Err(io::Error::other(error.text()));
        }
        Ok((vm, response))
    }
    fn setup(o: &Options, keys: &mut Vec<String>) -> Row {
        let spec = Regex::new(r"\{\{(.*?)\}\}").unwrap();
        let mut setup = Row::from([
            ("mode".into(), o.mode.clone().into()),
            ("stage".into(), o.stage.into()),
            ("imports".into(), o.imports.clone().into()),
            ("sdk".into(), (o.language != Language::Perl).into()),
        ]);
        if o.language == Language::Perl && !o.files.is_empty() {
            setup.insert(
                "files".into(),
                Value::Array(o.files.iter().cloned().map(Value::String).collect()),
            );
        }
        if let Some(phase) = o.record_phase {
            setup.insert("record_phase".into(), phase.into());
        }
        if o.mode == "join" {
            setup.insert("join_keys".into(), Value::Array(o.join_keys.clone()));
        }
        let mut static_keys = Row::new();
        for (name, code) in [("code", &o.code), ("pre", &o.pre), ("post", &o.post)] {
            let rewritten = spec.replace_all(code, |m: &regex::Captures| {
                if o.language == Language::Perl {
                    // Only names present in the program can be exported
                    // to the chain. Dynamically interpolated specs stay
                    // private to the interpreter.
                    if o.stage && !m[1].contains(['$', '@']) {
                        static_keys.insert(m[1].to_owned(), 1.into());
                    }
                    // As in Executor::transform_code, expand before Perl
                    // quoting. qq{} also permits lexical variables in keys.
                    return format!(
                        r"${{App::RecordStream::KeySpec::find_key($r, qq{{\@{}}})}}",
                        &m[1]
                    );
                }
                let i = keys.len();
                keys.push(m[1].to_owned());
                match o.language {
                    Language::Perl | Language::PerlSdk => format!("${{main::slot($r,{i})}}"),
                    _ => format!("__F[{i}]"),
                }
            });
            setup.insert(name.into(), rewritten.into_owned().into());
        }
        if !static_keys.is_empty() {
            setup.insert("static_keys".into(), static_keys.into());
        }
        if o.language == Language::Perl {
            setup.insert(
                "operations".into(),
                Value::Array(
                    include_str!("../options.tsv")
                        .lines()
                        .filter_map(|line| line.split('\t').next())
                        .filter(|name| !name.contains('/'))
                        .map(Value::from)
                        .collect(),
                ),
            );
        }
        if o.mode == "plugin" || o.mode == "inspect" {
            setup.insert(
                "args".into(),
                Value::Array(o.group.iter().cloned().map(Value::from).collect()),
            );
        }
        setup
    }
    fn exchange(&mut self, msg: &Row) -> io::Result<Row> {
        let input = self.input.as_mut().unwrap();
        let mut buffer = Vec::new();
        write_message(&mut buffer, msg)?;
        buffer.push(10);
        input.write_all(&buffer)?;
        self.receive()
    }
    fn receive(&mut self) -> io::Result<Row> {
        let input = self.input.as_mut().unwrap();
        let mut buffer = Vec::new();
        let mut printed = Vec::new();
        loop {
            buffer.clear();
            if self.output.read_until(10, &mut buffer)? == 0 {
                // The caller interprets a failure during execution (for
                // example a shell pipeline maps it to ESPIPE). Do not
                // report that status again as a normal END block on drop.
                self.input.take();
                return Err(crate::status_error(
                    self.child.wait()?.code().unwrap_or(255),
                ));
            }
            // JS and Python child processes can bypass console.log and
            // redirect_stdout. Only a worker frame may advance the queue.
            // A raw write need not end in a newline before the next frame.
            let frame = if matches!(self.language, Language::Python | Language::Javascript) {
                const MARKER: &[u8] = b"\x1eRECS\t";
                let Some(i) = memchr::memmem::rfind(&buffer, MARKER) else {
                    printed.extend_from_slice(&buffer);
                    continue;
                };
                printed.extend_from_slice(&buffer[..i]);
                &buffer[i + MARKER.len()..]
            } else {
                &buffer[..]
            };
            let mut response = crate::json::internal_input(self.language == Language::Perl, || {
                crate::json::decode(frame, self.language == Language::Javascript)
            })
            .ok_or_else(|| io::Error::other("invalid snippet response"))?;
            restore_record_classes(&mut response);
            if let Some(Value::Array(ids)) = response.remove("revisions") {
                let ids = ids.iter().filter_map(|id| id.text().parse().ok()).collect();
                REVISIONS.with_borrow_mut(|map| remember(&response, Some(&ids), map));
            }
            response.remove("history");
            if !printed.is_empty() {
                if let Some(Value::String(text)) = response.remove("printed") {
                    printed.extend_from_slice(text.as_bytes());
                }
                let text =
                    String::from_utf8(std::mem::take(&mut printed)).map_err(io::Error::other)?;
                response.insert("printed".into(), Value::String(text));
            }
            if let Some(text) = take_output(&mut response, "end_output") {
                crate::direct_print(&text)?;
                continue;
            }
            if response.contains_key("closed_argv") {
                self.closed_argv = true;
            }
            if response.contains_key("reopened_stdin") {
                self.reopened_stdin = true;
            }
            let Some(op) = response.get("record_method").and_then(Value::as_str) else {
                return Ok(response);
            };
            let records = response.get("spec").and_then(Value::as_str) == Some("argv");
            let source = self
                .active_stdin
                .as_mut()
                .filter(|_| records || self.input_is_stdin);
            let result = match (op, source) {
                ("read_rest", reader) => {
                    let mut rest = String::new();
                    let n = if let Some(reader) = reader {
                        reader.read_to_string(&mut rest)?
                    } else {
                        io::stdin().lock().read_to_string(&mut rest)?
                    };
                    Ok(if n == 0 { Value::Null } else { rest.into() })
                }
                ("read_bytes", reader) => {
                    let size = response
                        .get("other")
                        .and_then(|v| v.text().parse::<u64>().ok())
                        .ok_or_else(|| io::Error::other("invalid read length"))?;
                    let mut bytes = Vec::new();
                    if let Some(reader) = reader {
                        reader.take(size).read_to_end(&mut bytes)?;
                    } else {
                        io::stdin().lock().take(size).read_to_end(&mut bytes)?;
                    }
                    // Transport octets as code points, including partial UTF-8
                    // sequences. The Perl handle downgrades this back to bytes.
                    Ok(Value::String(bytes.into_iter().map(char::from).collect()))
                }
                ("at_eof", Some(reader)) => reader.fill_buf().map(|bytes| bytes.is_empty().into()),
                ("read_line", Some(reader)) => {
                    let mut line = String::new();
                    reader
                        .read_line(&mut line)
                        .map(|n| if n == 0 { Value::Null } else { line.into() })
                }
                _ => record_method(&mut self.stages, op, &response),
            };
            let reply = match result {
                Ok(value) => Row::from([("result".to_owned(), value)]),
                Err(e) => Row::from([("error".to_owned(), e.to_string().into())]),
            };
            buffer.clear();
            crate::value::write_operands(&mut buffer, &reply)?;
            buffer.push(10);
            input.write_all(&buffer)?;
        }
    }
    fn eval(&mut self, phase: &str, row: &Row, mut context: Row) -> io::Result<Row> {
        if !self.bound || context.contains_key("scope") {
            let mut paths = vec![];
            for name in &self.keys {
                let k = match self.language {
                    Language::Javascript => fuzzy(row, name),
                    _ => name.clone(),
                };
                paths.push(wire_path(&k));
            }
            context.insert("paths".into(), Value::Array(paths));
            self.bound = phase == "code";
        }
        // A later stage can bind a name while this snippet skips a
        // conditional branch. Refresh before its next call. The shared
        // map grows monotonically within one in-process pipeline.
        if self.language == Language::Perl {
            if crate::value::is_intermediate() {
                context.insert("preserve_refs".into(), true.into());
            }
            if self.ephemeral {
                context.insert("epoch".into(), EPOCH.get().into());
            }
            if let Some(bindings) = crate::expr::chain_bindings(&mut self.chain_size) {
                context.insert("chain_keys".into(), bindings.into());
            }
        }
        context.insert("phase".into(), phase.into());
        let mut record = Value::Object(row.clone());
        if let Some(id) = context
            .remove("root_id")
            .and_then(|v| v.text().parse().ok())
        {
            record = Value::Shared(id, Box::new(record));
        }
        context.insert("r".into(), record);
        let mut reply = if self.outstanding > 0 {
            self.outstanding -= 1;
            self.receive()?
        } else {
            if matches!(self.language, Language::Perl | Language::PerlSdk) {
                let named = exact_paths(row);
                if named != self.exact_sent {
                    context.insert("exact_paths".into(), Value::Array(named.clone()));
                    self.exact_sent = named;
                }
            }
            self.exchange(&context)?
        };
        self.slurp = reply.contains_key("slurp");
        if let Some(Value::String(cwd)) = reply.remove("cwd") {
            self.cwd = Some(cwd.into());
        }
        if let Some(Value::Object(bindings)) = reply.remove("chain_keys") {
            for (key, name) in bindings {
                if let Value::String(name) = name {
                    crate::expr::bind_guess(&key, &name);
                    crate::expr::bind_chain_key(&key, &name);
                }
            }
        }
        if matches!(self.language, Language::Perl | Language::PerlSdk) {
            // The worker says that it looked, and which of the long
            // numbers a record no longer holds as they arrived.
            let paths = match reply.remove("checked") {
                Some(_) => exact_paths(row),
                None => vec![],
            };
            let changed = reply.remove("changed");
            let changed = |key: &str| changed.as_ref().and_then(|all| all.as_object()?.get(key));
            for key in ["r", "value"] {
                if let Some(new) = reply.get_mut(key).and_then(Value::as_object_mut) {
                    retain_numbers(row, new);
                    retain_kept(row, new, &paths, changed(key));
                }
            }
            // A record the snippet pushed is most often the one it was
            // given, or a copy of it.
            for key in ["value", "output"] {
                if let Some(Value::Array(items)) = reply.get_mut(key) {
                    let each = changed(key).and_then(Value::as_array);
                    for (i, new) in items.iter_mut().enumerate() {
                        let Some(new) = new.as_object_mut() else {
                            continue;
                        };
                        retain_numbers(row, new);
                        retain_kept(row, new, &paths, each.and_then(|list| list.get(i)));
                    }
                }
            }
        }
        if let Some(error) = reply.get("error") {
            return Err(io::Error::other(error.text()));
        }
        Ok(reply)
    }
    // The first request establishes paths. Later bundles include only
    // complete records already available in the reader, so pipes never
    // wait for a full bundle. The Perl worker can still make SDK calls
    // between replies without consuming a queued request as an RPC reply.
    fn prime(
        &mut self,
        rows: &VecDeque<(Row, String, Option<u64>)>,
        line: u64,
        transform: bool,
    ) -> io::Result<()> {
        if !self.bound || rows.len() < 2 || self.outstanding != 0 {
            return Ok(());
        }
        let perl = matches!(self.language, Language::Perl | Language::PerlSdk);
        let mut buf = Vec::with_capacity(4096);
        if perl {
            buf.push(b'[');
        }
        let mut count = 0;
        let mut sent = self.exact_sent.clone();
        for (i, (record, name, _)) in rows.iter().enumerate() {
            let mut q = Row::from([
                ("phase".into(), "code".into()),
                ("line".into(), (line + i as u64 + 1).into()),
                ("filename".into(), name.clone().into()),
                ("r".into(), record.clone().into()),
            ]);
            if perl {
                let named = exact_paths(record);
                if named != sent {
                    q.insert("exact_paths".into(), Value::Array(named.clone()));
                    sent = named;
                }
            }
            if transform && self.language != Language::Perl {
                q.insert("before".into(), Value::Array(vec![]));
                q.insert("after".into(), Value::Array(vec![]));
            }
            let mark = buf.len();
            write_message(&mut buf, &q)?;
            buf.push(if perl { b',' } else { 10 });
            // Plain newline workers cannot wait for host callbacks. Keep
            // their entire packet smaller than a single pipe write.
            if !perl && buf.len() > 4096 {
                buf.truncate(mark);
                break;
            }
            count += 1;
        }
        if count < 2 {
            return Ok(());
        }
        if perl {
            buf.pop();
            buf.extend_from_slice(b"]\n");
        }
        self.input.as_mut().unwrap().write_all(&buf)?;
        self.outstanding = count;
        self.exact_sent = sent;
        Ok(())
    }
    fn register(&mut self, o: &Options) -> io::Result<u64> {
        let setup = Self::setup(o, &mut Vec::new());
        self.next_scope += 1;
        let id = self.next_scope;
        let response = self.exchange(&Row::from([
            ("register_stage".into(), setup.into()),
            ("scope".into(), id.into()),
        ]))?;
        if let Some(error) = response.get("error") {
            return Err(io::Error::other(error.text()));
        }
        Ok(id)
    }
}

/// A snippet owned by an operation such as join, substream or collate.
/// The enclosing chain selects the interpreter when the operation is created.
pub struct Evaluator {
    vm: Interpreter,
    scope: u64,
    language: Language,
}
impl Evaluator {
    fn new(options: &Options) -> io::Result<Self> {
        let (vm, scope) = ChainPerl::compile(options)?;
        Ok(Self {
            vm,
            scope,
            language: options.language,
        })
    }
    fn eval(&self, phase: &str, row: &Row, mut context: Row) -> io::Result<Row> {
        context.insert("scope".into(), self.scope.into());
        // Even in the last operation, a valuation can return an object
        // whose operators still have to run before it reaches JSON.
        if self.language == Language::Perl && RUNNING.with_borrow(|v| !v.is_empty()) {
            context.insert("preserve_refs".into(), true.into());
        }
        self.vm.borrow_mut().eval(phase, row, context)
    }
    pub fn join(code: String, js: bool, keys: Vec<Value>) -> io::Result<Self> {
        Self::new(&Options {
            mode: "join".into(),
            join_keys: keys,
            language: if js {
                Language::Javascript
            } else {
                Language::Perl
            },
            code,
            ..Default::default()
        })
    }
    pub fn aggregate(
        map: &str,
        combine: &str,
        end: &str,
        js: bool,
        record_phase: &'static str,
    ) -> io::Result<Self> {
        Self::new(&Options {
            mode: "aggregate".into(),
            record_phase: Some(record_phase),
            language: if js {
                Language::Javascript
            } else {
                Language::Perl
            },
            pre: map.into(),
            code: combine.into(),
            post: end.into(),
            ..Default::default()
        })
    }
    pub fn initialize(&mut self, code: &str) -> io::Result<()> {
        self.vm.borrow_mut().exchange(&Row::from([
            ("scope".into(), self.scope.into()),
            ("initialize".into(), code.into()),
        ]))?;
        Ok(())
    }
    pub fn apply(&mut self, phase: &str, row: &Row, a: &Value, b: &Value) -> io::Result<Value> {
        self.apply_with_record(phase, row, a, b)
            .map(|(value, _)| value)
    }
    pub fn apply_with_record(
        &mut self,
        phase: &str,
        row: &Row,
        a: &Value,
        b: &Value,
    ) -> io::Result<(Value, Option<Row>)> {
        let mut msg = self.eval(
            phase,
            row,
            Row::from([("a".into(), a.clone()), ("b".into(), b.clone())]),
        )?;
        if let Some(text) = take_output(&mut msg, "printed") {
            crate::direct_print(&text)?;
        }
        let v = msg.remove("value").unwrap_or_default();
        if let Some(err) = v
            .as_object()
            .and_then(|o| o.get("__exception"))
            .and_then(Value::as_str)
        {
            if self.language == Language::Perl {
                eprintln!("{}", err.trim_end());
                return Err(crate::status_error(255));
            }
            return Err(io::Error::other(err.to_owned()));
        }
        let record = msg.remove("r").and_then(Value::into_row);
        Ok((v, record))
    }
    pub fn predicate(code: String, js: bool) -> io::Result<Self> {
        Self::new(&Options {
            mode: "grep".into(),
            language: if js {
                Language::Javascript
            } else {
                Language::Perl
            },
            code,
            ..Default::default()
        })
    }
    pub fn matches(
        &mut self,
        row: &mut Row,
        line: u64,
        filename: &str,
        out: &mut Vec<u8>,
        root_id: Option<u64>,
    ) -> Option<bool> {
        let mut context = Row::from([
            ("line".into(), line.into()),
            ("filename".into(), filename.into()),
        ]);
        // A tied hash records individual nested writes. Replacing its
        // parent from a snapshot would cache unrelated fields as well.
        if let Some(id) = root_id {
            context.insert("root_id".into(), id.into());
        }
        let mut msg = self.eval("code", row, context).ok()?;
        if let Some(text) = take_output(&mut msg, "printed") {
            out.extend_from_slice(&text);
        }
        // A substream begin predicate can mutate the row, including by
        // taking a reference to a missing field. End runs after output.
        if self.language == Language::Perl {
            if let Some(changed) = msg.remove("r").and_then(Value::into_row) {
                // A later --no-bucket copy can still refer to a field
                // written by annotate on the way into this predicate.
                if has_revisions() {
                    REVISIONS.with_borrow_mut(|map| remember(&changed, None, map));
                }
                *row = changed;
            }
        }
        Some(msg.get("truth").is_some_and(truth))
    }
    pub fn merge(&mut self, db: &Row, input: &Row) -> io::Result<Row> {
        let mut msg = self.eval(
            "code",
            db,
            Row::from([("other".into(), input.clone().into())]),
        )?;
        if let Some(text) = take_output(&mut msg, "printed") {
            crate::direct_print(&text)?;
        }
        let Some(Value::Object(result)) = msg.remove("value") else {
            return Err(io::Error::other("join operation returned no record"));
        };
        Ok(result)
    }
}
fn emit(out: &mut impl Write, row: &Row, filename: &str, field: &Option<String>) -> io::Result<()> {
    if let Some(k) = field {
        let mut annotated = row.clone();
        crate::files::set_filename(&mut annotated, k, filename)
            .ok_or_else(|| io::Error::other("invalid filename key"))?;
        write_row(out, &annotated)?
    } else {
        write_row(out, row)?
    }
    writeln!(out)
}
/// Perl xform flattens one outer array. A snippet is also allowed to
/// replace $r with a scalar, including undef, which serializes as null.
fn emit_perl(
    out: &mut impl Write,
    value: Value,
    filename: &str,
    field: &Option<String>,
) -> io::Result<()> {
    if crate::value::is_intermediate() && matches!(value, Value::Shared(..)) && field.is_none() {
        value.write_frame(out)?;
        writeln!(out)
    } else if let Some(row) = value.as_object() {
        emit(out, row, filename, field)
    } else {
        value.write(out)?;
        writeln!(out)
    }
}
/// A JavaScript number cannot hold every JSON number: 9007199254740993
/// comes back as 9007199254740992 and 1.0 as 1. Where the snippet left a
/// number equal to what it received, keep the input's own token.
fn restore_row(before: &Row, mut after: Row) -> Row {
    for (key, value) in after.iter_mut() {
        if let Some(old) = before.get(key) {
            *value = restore(old, std::mem::take(value));
        }
    }
    after
}
fn restore(before: &Value, after: Value) -> Value {
    match (before.inner(), after) {
        (Value::Object(old) | Value::Record(old), Value::Object(new)) => {
            Value::Object(restore_row(old, new))
        }
        (Value::Array(old), Value::Array(new)) if old.len() == new.len() => {
            Value::Array(old.iter().zip(new).map(|(old, new)| restore(old, new)).collect())
        }
        (_, after) => match (before.as_number(), after.as_number()) {
            (Some(old), Some(new)) if old.float() == new.float() => before.clone(),
            _ => after,
        },
    }
}
fn objects(value: Option<Value>) -> Vec<Row> {
    match value {
        Some(Value::Object(r)) => vec![r],
        Some(Value::Array(list)) => list
            .into_iter()
            .filter_map(|v| {
                if let Value::Object(r) = v {
                    Some(r)
                } else {
                    None
                }
            })
            .collect(),
        _ => vec![],
    }
}
// Before forking, Perl seeks a redirected file back over any unread
// buffered input. Pipes cannot seek, so their read-ahead stays private.
pub(crate) struct SharedInput(Option<File>);
impl SharedInput {
    pub fn needed(code: &str) -> bool {
        [
            "`", "qx", "system", "open", "readpipe", "exec", "eval", "require",
        ]
        .iter()
        .any(|term| code.contains(term))
    }
    pub fn new(enabled: bool) -> Self {
        #[cfg(unix)]
        if enabled {
            use std::{io::Seek, os::fd::AsFd};
            if let Ok(fd) = io::stdin().as_fd().try_clone_to_owned() {
                let mut file = File::from(fd);
                if file.stream_position().is_ok() {
                    return Self(Some(file));
                }
            }
        }
        #[cfg(not(unix))]
        let _ = enabled;
        Self(None)
    }
    pub fn reader(&self) -> io::Result<Box<dyn Read>> {
        match &self.0 {
            Some(file) => Ok(Box::new(file.try_clone()?)),
            None => Ok(Box::new(io::stdin())),
        }
    }
    pub fn sync(&mut self, reader: &mut BufReader<impl Read>) -> io::Result<()> {
        use std::io::{Seek, SeekFrom};
        if let Some(file) = &mut self.0 {
            let n = reader.buffer().len();
            if n > 0 {
                file.seek(SeekFrom::Current(-(n as i64)))?;
                reader.consume(n);
            }
        }
        Ok(())
    }
}
type Interpreter = std::rc::Rc<std::cell::RefCell<Worker>>;
/// In-process Perl stages have separate snippet packages and counters,
/// but explicitly qualified variables and subroutines share one interpreter.
#[derive(Default, Clone)]
pub(crate) struct ChainPerl(std::rc::Rc<std::cell::RefCell<Option<Interpreter>>>);
// A streaming stage must emit the current value immediately. A
// collector can still see edits made through a reference after that
// emission. Index only references observed in multiple worker replies.
type Revisions = HashMap<u64, Value>;
fn remember(row: &Row, ids: Option<&std::collections::HashSet<u64>>, map: &mut Revisions) {
    fn visit(v: &Value, ids: Option<&std::collections::HashSet<u64>>, map: &mut Revisions) {
        if let Value::Shared(id, inner) = v {
            if ids.map_or_else(|| map.contains_key(id), |keys| keys.contains(id)) {
                map.insert(*id, inner.as_ref().clone());
            }
        }
        if let Some(fields) = v.as_object() {
            remember(fields, ids, map)
        }
        if let Some(list) = v.as_array() {
            for item in list {
                visit(item, ids, map)
            }
        }
    }
    for field in row.values() {
        visit(field, ids, map)
    }
}
fn refresh(v: &mut Value, map: &Revisions, active: &mut Vec<u64>) {
    if let Value::Shared(id, inner) = v {
        if active.contains(id) {
            return;
        }
        if let Some(latest) = map.get(id) {
            let record = matches!(**inner, Value::Record(_));
            **inner = latest.clone();
            if record {
                if let Value::Object(row) = &mut **inner {
                    **inner = Value::Record(std::mem::take(row));
                }
            }
        }
        active.push(*id);
        refresh(inner, map, active);
        active.pop();
    } else if let Some(fields) = v.as_object_mut() {
        for field in fields.values_mut() {
            refresh(field, map, active)
        }
    } else if let Some(list) = v.as_array_mut() {
        for item in list {
            refresh(item, map, active)
        }
    }
}
pub(crate) fn refresh_row(row: &mut Row, id: Option<u64>) {
    REVISIONS.with_borrow(|map| {
        if map.is_empty() {
            return;
        }
        if let Some(latest) = id.and_then(|id| map.get(&id)).and_then(Value::as_object) {
            row.clone_from(latest);
        }
        let mut active = Vec::new();
        for value in row.values_mut() {
            refresh(value, map, &mut active)
        }
    });
}
// A delta stage owns its previous row only until the next input.
pub(crate) fn consume_revision(row: &mut Row, id: Option<u64>) {
    refresh_row(row, id);
    fn discard(v: &Value, map: &mut Revisions) {
        if let Value::Shared(id, _) = v {
            map.remove(id);
        }
        if let Some(fields) = v.as_object() {
            for field in fields.values() {
                discard(field, map)
            }
        }
        if let Some(values) = v.as_array() {
            for value in values {
                discard(value, map)
            }
        }
    }
    REVISIONS.with_borrow_mut(|map| {
        if let Some(id) = id {
            map.remove(&id);
        }
        for field in row.values() {
            discard(field, map)
        }
    });
}
pub(crate) fn has_revisions() -> bool {
    REVISIONS.with_borrow(|m| !m.is_empty())
}
// A shallow copy (for instance decollate) drops the tied root but
// retains its tied descendants. Follow their identities across stages.
pub(crate) fn tie_fields(row: &Row, group: u64) {
    fn visit(v: &Value, path: String, group: u64, fields: &mut HashMap<u64, (u64, String)>) {
        if let Value::Shared(id, inner) = v {
            if matches!(**inner, Value::Record(_)) {
                return;
            }
            fields.insert(*id, (group, path.clone()));
            if let Some(m) = inner.as_object() {
                for (key, val) in m {
                    visit(val, format!("{path}/{key}"), group, fields)
                }
            } else if let Some(a) = inner.as_array() {
                for (i, val) in a.iter().enumerate() {
                    visit(val, format!("{path}/#{i}"), group, fields)
                }
            }
        }
    }
    TIED_FIELDS.with_borrow_mut(|fields| {
        for (k, v) in row {
            visit(v, k.clone(), group, fields)
        }
    })
}

pub(crate) fn tied_field(id: u64) -> bool {
    // Bit 51 identifies a nested tied hash in a Perl reply. Fully
    // native annotations keep their own map of recorded paths.
    id & (1 << 51) != 0 || TIED_FIELDS.with_borrow(|fields| fields.contains_key(&id))
}
pub(crate) fn sync_assignment(row: &mut Row, dest: &str) {
    if let Some((prefix, leaf)) = dest.rsplit_once('/') {
        if let Some(Value::Shared(id, _)) = crate::expr::lookup(row, prefix) {
            TIED_FIELDS.with_borrow(|fields| {
                if let Some((group, path)) = fields.get(id) {
                    if let Some(v) = crate::expr::lookup(row, dest) {
                        ANNOTATION_WRITES.with_borrow_mut(|cache| {
                            cache
                                .entry(*group)
                                .or_default()
                                .insert(format!("{path}/{leaf}"), v.clone());
                        });
                    }
                }
            });
        }
    }
    let updates = sync_aliases(row, dest);
    if !updates.is_empty() {
        REVISIONS.with_borrow_mut(|map| map.extend(updates));
    }
}
// Fused stages share a row but never buffer it. Apply their edits
// locally without saving a history of every row in the stream.
pub(crate) fn sync_aliases(row: &mut Row, dest: &str) -> Revisions {
    let mut updates = HashMap::new();
    for (end, _) in dest.match_indices('/') {
        if let Some(Value::Shared(id, inner)) = crate::expr::lookup(row, &dest[..end]) {
            updates.insert(*id, inner.as_ref().clone());
        }
    }
    if !updates.is_empty() {
        let mut active = vec![];
        for value in row.values_mut() {
            refresh(value, &updates, &mut active)
        }
    }
    updates
}
pub(crate) fn take_revision(id: u64) -> Option<Value> {
    REVISIONS.with_borrow_mut(|map| map.remove(&id))
}
pub(crate) fn take_array(id: u64) -> Option<Vec<Value>> {
    REVISIONS.with_borrow_mut(|map| {
        if let Some(Value::Array(a)) = map.remove(&id) {
            Some(a)
        } else {
            None
        }
    })
}
pub(crate) fn revise(id: u64, row: &Row) {
    REVISIONS.with_borrow_mut(|map| map.insert(id, Value::Record(row.clone())));
}
thread_local! {
    // Downstream native writes to the first tied record of a group
    // become part of the annotation replayed for later members.
    static TIED_FIELDS: std::cell::RefCell<HashMap<u64,(u64,String)>> = std::cell::RefCell::new(HashMap::new());
    static ANNOTATION_WRITES:std::cell::RefCell<HashMap<u64,Row>>=std::cell::RefCell::new(HashMap::new());
    static REVISIONS:std::cell::RefCell<Revisions>=std::cell::RefCell::new(HashMap::new());
    static STREAMING:std::cell::Cell<bool>=const {std::cell::Cell::new(false)};
    static EPOCH:std::cell::Cell<u64>=const {std::cell::Cell::new(0)};
    static RUNNING: std::cell::RefCell<VecDeque<ChainPerl>>=const {std::cell::RefCell::new(VecDeque::new())};
    static SEGMENT: std::cell::RefCell<Option<ChainPerl>>=const { std::cell::RefCell::new(None) };
}
impl ChainPerl {
    pub(crate) fn running<T>(
        segments: VecDeque<Self>,
        streaming: bool,
        run: impl FnOnce() -> T,
    ) -> T {
        crate::value::RESOLVE.get_or_init(|| Self::operand);
        let prior = RUNNING.replace(segments);
        let previous = STREAMING.replace(streaming);
        let revisions = REVISIONS.take();
        let tied_fields = TIED_FIELDS.take();
        let annotations = ANNOTATION_WRITES.take();
        let result = run();
        ANNOTATION_WRITES.set(annotations);
        TIED_FIELDS.set(tied_fields);
        REVISIONS.set(revisions);
        drop(RUNNING.replace(prior));
        STREAMING.set(previous);
        result
    }
    pub(crate) fn next_segment() {
        REVISIONS.with_borrow_mut(HashMap::clear);
        ANNOTATION_WRITES.with_borrow_mut(HashMap::clear);
        TIED_FIELDS.with_borrow_mut(HashMap::clear);
        drop(RUNNING.with_borrow_mut(VecDeque::pop_front));
    }
    pub(crate) fn apply_writes(id: u64, row: &mut Row) -> Option<()> {
        ANNOTATION_WRITES.with_borrow(|cache| {
            if let Some(changes) = cache.get(&id) {
                for (k, v) in changes {
                    *crate::expr::path_mut(row, k)? = v.clone();
                    let updates = sync_aliases(row, k);
                    if !updates.is_empty() {
                        REVISIONS.with_borrow_mut(|map| map.extend(updates));
                    }
                }
            }
            Some(())
        })
    }
    // Write only the fields touched by the native operation. Replacing
    // the whole row could undo an unrelated edit to a shared reference.
    pub(crate) fn patch<'a>(
        id: u64,
        row: &Row,
        keys: impl Iterator<Item = &'a String>,
    ) -> io::Result<()> {
        let Some(vm) = RUNNING.with_borrow(|stages| stages.front()?.0.borrow().clone()) else {
            if Value::is_annotation(id) {
                ANNOTATION_WRITES.with_borrow_mut(|cache| {
                    for key in keys {
                        if let Some(value) = crate::expr::lookup(row, key) {
                            cache
                                .entry(id)
                                .or_default()
                                .insert(key.clone(), value.clone());
                        }
                    }
                });
            }
            return Ok(());
        };
        let mut changes = vec![];
        for key in keys {
            let mut change = vec![wire_path(key)];
            if let Some(value) = crate::expr::lookup(row, key) {
                change.push(value.clone());
            }
            changes.push(Value::Array(change));
        }
        if !changes.is_empty() {
            vm.borrow_mut().exchange(&Row::from([
                ("patch_id".into(), id.into()),
                ("patches".into(), Value::Array(changes)),
            ]))?;
            REVISIONS.with_borrow_mut(|map| {
                if let Some(prior) = map.get_mut(&id) {
                    *prior = Value::Object(row.clone());
                }
            });
        }
        Ok(())
    }
    // A Perl global can refer to a prior input that was never pushed
    // again. Read it at window emission, before the end-of-stream flush.
    pub(crate) fn refresh_window(rows: &VecDeque<(u64, Row)>) -> io::Result<()> {
        // The newest row has just been emitted. Native IDs are even.
        let ids: Vec<Value> = rows
            .iter()
            .rev()
            .skip(1)
            .filter(|(id, _)| id % 2 == 1)
            .map(|(id, _)| (*id).into())
            .collect();
        if !ids.is_empty() {
            if let Some(vm) = RUNNING.with_borrow(|stages| stages.front()?.0.borrow().clone()) {
                vm.borrow_mut()
                    .exchange(&Row::from([("snapshot".into(), Value::Array(ids))]))?;
            }
        }
        Ok(())
    }
    pub(crate) fn has_interpreter() -> bool {
        Self::current().is_some_and(|s| s.0.borrow().is_some())
    }
    // Only the interpreter holding a reference can apply Perl overloads.
    // A shell pipe ends its lifetime, just as it ends the key bindings.
    pub(crate) fn operand(op: &str, a: &Value, b: &Value) -> io::Result<Value> {
        let vm = RUNNING
            .with_borrow(|stages| stages.front()?.0.borrow().clone())
            .ok_or_else(|| io::Error::other("Perl operand outside its chain"))?;
        let mut worker = vm
            .try_borrow_mut()
            .map_err(|_| io::Error::other("recursive Perl operand"))?;
        let mut result = worker.exchange(&Row::from([
            ("operand".into(), op.into()),
            ("a".into(), a.clone()),
            ("b".into(), b.clone()),
        ]))?;
        if let Some(error) = result.get("error") {
            eprint!("{}", error.text());
            return Err(crate::status_error(255));
        }
        Ok(result.remove("value").unwrap_or_default())
    }
    pub(crate) fn next_record() {
        // In a synchronous pipeline every alias of the previous input
        // has been consumed. Retaining those revisions grows with input.
        if STREAMING.get() && has_revisions() {
            REVISIONS.with_borrow_mut(HashMap::clear);
        }
        EPOCH.set(EPOCH.get().wrapping_add(1));
    }
    pub(crate) fn streaming(&self) {
        if let Some(vm) = self.0.borrow().as_ref() {
            vm.borrow_mut().ephemeral = true;
        }
    }
    pub fn current() -> Option<Self> {
        SEGMENT.with_borrow(Clone::clone)
    }
    // Parsing may itself construct nested operations. Share this segment
    // during construction only, including lazily opened multiplex groups.
    pub fn within<T>(segment: Option<Self>, f: impl FnOnce() -> T) -> T {
        let prior = SEGMENT.replace(segment);
        let result = f();
        SEGMENT.set(prior);
        result
    }
    fn compile(o: &Options) -> io::Result<(Interpreter, u64)> {
        if o.language == Language::Perl && !o.typescript {
            if let Some(segment) = Self::current() {
                let mut slot = segment.0.borrow_mut();
                let mut setup = o.clone();
                setup.stage = true;
                if let Some(vm) = slot.as_ref() {
                    let scope = vm.borrow_mut().register(&setup)?;
                    return Ok((vm.clone(), scope));
                }
                let vm = std::rc::Rc::new(std::cell::RefCell::new(Worker::new(&setup)?));
                *slot = Some(vm.clone());
                return Ok((vm, 0));
            }
        }
        Ok((
            std::rc::Rc::new(std::cell::RefCell::new(Worker::new(o)?)),
            0,
        ))
    }
}
pub struct Runner {
    pub(crate) source: Option<std::rc::Rc<std::cell::RefCell<String>>>,
    options: Options,
    vm: Interpreter,
    scope: u64,
    linked: bool,
    buffered: bool,
    downstream_retains: bool,
    downstream_after: usize,
    pub(crate) sink_record_error: Option<i32>,
    input_id: Option<u64>,
    pub(crate) rejected: Option<Row>,
    before: VecDeque<Row>,
    before_ids: VecDeque<Option<u64>>,
    pending: VecDeque<(Row, String, Option<u64>)>,
    line: u64,
    cache: HashMap<Vec<String>, (Row, Option<u64>)>,
    group_keys: crate::groups::RecordKeys,
    seen: bool,
    forced: usize,
    stopped: bool,
}
impl Runner {
    // Explorer tracks the program and the input records separately. Listing
    // a saved stage must never open a script file or consume a named pipe.
    pub(crate) fn input_files(args: &[String], scripts: &mut Vec<String>) -> Option<Vec<String>> {
        let options = Options::parse_args(args, |path| {
            scripts.push(path.to_owned());
            Some(String::new())
        })?;
        Some(options.files)
    }

    // Do not open an -E script twice. It can be a FIFO.
    pub fn stage_files(args: &[String]) -> Option<Vec<String>> {
        Some(Options::parse_args(args, |_| Some(String::new()))?.files)
    }
    pub(crate) fn for_stage(args: &[String]) -> io::Result<Option<Self>> {
        let Some(mut options) = Options::parse(args)? else {
            return Ok(None);
        };
        // In the default mode a stage is the command it would be in a
        // pipe: its own interpreter, and what it prints is what the next
        // stage reads. With --ts the stages pass records directly.
        options.stage = options.typescript;
        let (vm, scope) = ChainPerl::compile(&options)?;
        Ok(Some(Self::with_interpreter(options, vm, scope)))
    }
    pub fn plugin(path: String, args: &[String]) -> io::Result<Self> {
        Self::create(Options {
            language: Language::Javascript,
            mode: "plugin".into(),
            imports: path,
            group: args.to_vec(),
            post: "finish".into(),
            ..Default::default()
        })
    }
    fn create(options: Options) -> io::Result<Self> {
        let vm = std::rc::Rc::new(std::cell::RefCell::new(Worker::new(&options)?));
        Ok(Self::with_interpreter(options, vm, 0))
    }
    fn with_interpreter(options: Options, vm: Interpreter, scope: u64) -> Self {
        Self {
            options,
            vm,
            scope,
            linked: false,
            buffered: false,
            downstream_retains: false,
            downstream_after: 0,
            sink_record_error: None,
            input_id: None,
            rejected: None,
            source: None,
            before: VecDeque::new(),
            before_ids: VecDeque::new(),
            pending: VecDeque::new(),
            line: 0,
            cache: HashMap::new(),
            group_keys: Default::default(),
            seen: false,
            forced: 0,
            stopped: false,
        }
    }
    pub fn scoped(&self, id: u64) -> io::Result<Self> {
        let id = if self.options.language == Language::Perl {
            self.vm.borrow_mut().register(&self.options)?
        } else {
            id
        };
        Ok(Self::with_interpreter(
            self.options.clone(),
            self.vm.clone(),
            id,
        ))
    }
    pub fn retains_input(&self, downstream: bool) -> bool {
        self.options.language == Language::Perl
            && matches!(
                self.options.mode.as_str(),
                "grep" | "assert" | "xform" | "annotate"
            )
            && ((self.options.mode == "grep" && self.options.before > 0) || downstream)
    }
    pub fn register_keys(&self) {
        let o = &self.options;
        if o.language == Language::Perl && !o.typescript {
            static SPEC: std::sync::LazyLock<Regex> =
                std::sync::LazyLock::new(|| Regex::new(r"\{\{(.*?)\}\}").unwrap());
            for code in [&o.code, &o.pre, &o.post] {
                for m in SPEC.captures_iter(code) {
                    crate::expr::register_nested_key(&m[1]);
                }
            }
        }
    }
    pub fn lookahead(&self) -> usize {
        if self.options.language == Language::Perl && self.options.mode == "xform" {
            self.options.after
        } else {
            0
        }
    }
    pub fn link(&mut self, next: bool, buffered: bool, after: usize) -> bool {
        if self.options.language == Language::Perl && self.options.mode == "xform" {
            self.downstream_after = after;
        }
        self.downstream_retains = buffered;
        self.buffered = buffered
            && self.options.language == Language::Perl
            && matches!(
                self.options.mode.as_str(),
                "xform" | "grep" | "assert" | "annotate"
            );

        let perl = self.options.language == Language::Perl
            && !self.options.typescript
            && self.options.filename.is_none()
            && !self.has_window()
            && matches!(
                self.options.mode.as_str(),
                "xform" | "grep" | "eval" | "assert"
            );
        self.linked = perl && next;
        perl
    }
    pub fn has_window(&self) -> bool {
        self.options.before != 0 || self.options.after != 0
    }
    pub fn chain_pre(&mut self, out: &mut Vec<u8>) -> io::Result<()> {
        if !self.options.pre.is_empty() && self.options.language == Language::Perl {
            self.evaluate(&Row::new(), "NONE", "pre", out)?;
            self.options.pre.clear();
            self.drain(false, out)?;
        }
        Ok(())
    }
    pub(crate) fn passes_source(&self) -> bool {
        self.options.mode == "generate"
            && self.options.pass
            && self.options.language == Language::Perl
            && !self.has_window()
    }
    pub(crate) fn edits_source(&self) -> bool {
        self.options.language == Language::Perl
            && !self.has_window()
            && matches!(self.options.mode.as_str(), "xform" | "grep" | "annotate")
    }
    pub(crate) fn push_after_pass(&mut self, row: Row, out: &mut Vec<u8>) -> io::Result<()> {
        self.options.pass = false;
        let result = self.push(row, out);
        self.options.pass = true;
        result
    }
    pub fn push_frame(&mut self, row: Row, id: Option<u64>, out: &mut Vec<u8>) -> io::Result<()> {
        if self.options.language == Language::Perl {
            if self.options.mode == "annotate"
                && id.is_some_and(|id| id & crate::json::UNBLESSED != 0)
            {
                eprintln!("Can't call method on unblessed reference");
                return Err(crate::status_error(255));
            }
            self.input_id = id.map(|id| id & !crate::json::UNBLESSED);
        }
        self.push(row, out)
    }
    pub fn push(&mut self, row: Row, out: &mut Vec<u8>) -> io::Result<()> {
        if self.stopped {
            return Ok(());
        }
        if self.line == 0 && self.pending.is_empty() && !self.options.pre.is_empty() {
            self.evaluate(&Row::new(), "-", "pre", out)?;
        }
        let name = self
            .source
            .as_ref()
            .map_or_else(|| "-".into(), |s| s.borrow().clone());
        self.pending.push_back((row, name, self.input_id.take()));
        self.drain(false, out)?;
        Ok(())
    }
    pub fn finish(&mut self, out: &mut Vec<u8>) -> io::Result<()> {
        self.drain(true, out)?;
        if !self.options.post.is_empty() {
            self.evaluate(&Row::new(), "-", "post", out)?;
            self.drain(true, out)?;
        }
        if self.buffered {
            self.vm
                .borrow_mut()
                .exchange(&Row::from([("snapshot".into(), true.into())]))?;
        }
        if self.scope > 0 && matches!(self.options.language, Language::Perl | Language::Javascript)
        {
            self.vm
                .borrow_mut()
                .exchange(&Row::from([("release".into(), self.scope.into())]))?;
        }
        Ok(())
    }

    fn evaluate(
        &mut self,
        row: &Row,
        filename: &str,
        phase: &str,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let o = &self.options;
        // TS counts input records. Perl counts snippet executions, so a
        // cached annotation must not advance its $line.
        if phase == "code" && o.typescript {
            self.line += 1;
        }
        let mut group = vec![];
        let mut reference = false;
        let mut annotated;
        let mut row = row;
        if o.mode == "generate" && o.language == Language::Perl && o.pass {
            if let Some(field) = &o.filename {
                // Perl pushes the source before invoking the generator.
                // The filename is attached directly to that same record.
                annotated = row.clone();
                crate::files::set_filename(&mut annotated, field, filename)
                    .ok_or_else(|| io::Error::other("invalid filename key"))?;
                row = &annotated;
            }
        } else if o.mode == "annotate" {
            annotated = row.clone();
            if self.input_id.is_some_and(|id| id & (1 << 49) != 0) {
                refresh_row(&mut annotated, None);
            }
            let fields = self.group_keys.select(&o.group, &mut annotated)?;
            let tied = self.input_id.is_some_and(Value::is_annotation);
            if tied {
                // Looking up an absent leaf on a tied hash invokes
                // FETCH but does not insert a null into the hash.
                annotated.retain(|k, v| row.contains_key(k) || !v.is_null());
            }
            for k in fields {
                if tied && !k.contains('/') && !annotated.contains_key(&k) {
                    eprintln!("Use of uninitialized value $key in hash element");
                    group.push(String::new());
                    continue;
                }
                let value = if o.typescript {
                    crate::expr::lookup(&annotated, &k)
                        .map(Value::text)
                        .unwrap_or_default()
                } else {
                    crate::groups::check_index(&k, &annotated)?;
                    let v = crate::expr::read(&annotated, &k).ok_or_else(|| {
                        crate::key_error(format!("Cannot look for {k} in annotation key"))
                    })?;
                    reference |= v.is_fresh_container();
                    v.text()
                };
                group.push(value);
            }
            // Taking a reference to an absent grouping key creates it.
            // Preserve that edit when Perl restores the original record.
            if let Some(id) = self.input_id {
                let created = annotated
                    .keys()
                    .filter(|k| !row.contains_key(*k))
                    .map(|key| key.replace('/', r"\/"))
                    .collect::<Vec<_>>();
                if !created.is_empty() {
                    ChainPerl::patch(id, &annotated, created.iter())?;
                }
            }
            // Perl joins the sorted values with ASCII RS. In particular a
            // missing parent (zero selected fields) and one undef or empty
            // leaf must replay the same annotation. TS uses a tuple.
            if !o.typescript {
                group = vec![group.join("\x1e")];
            }
            row = &annotated;
            if let Some((changes, annotation)) = self.cache.get_mut(&group).filter(|_| !reference) {
                // In a Perl chain the first row stays tied. Later operations
                // can add writes to the cache after annotate has returned.
                let mut order = None;
                if let Some(id) = annotation {
                    let mut reply = self
                        .vm
                        .borrow_mut()
                        .exchange(&Row::from([("annotation".into(), (*id).into())]))?;
                    order = reply.remove("change_order");
                    if let Some(Value::Object(live)) = reply.remove("changes") {
                        *changes = live;
                    }
                }
                let mut result = row.clone();
                if o.language == Language::Perl && !o.typescript {
                    // Two distinct paths can address the same array slot.
                    // Perl applies the tied stores in its hash iteration order.
                    let mut apply = |key: &str, value: &Value| -> io::Result<()> {
                        *crate::expr::path_mut(&mut result, key).ok_or_else(|| {
                            crate::key_error(format!("Cannot look for {key} in annotation path"))
                        })? = value.clone();
                        if self.input_id.is_some_and(|id| id & (1 << 49) != 0) {
                            sync_assignment(&mut result, key);
                        } else {
                            sync_aliases(&mut result, key);
                        }
                        Ok(())
                    };
                    if let Some(Value::Array(names)) = &order {
                        for key in names.iter().filter_map(Value::as_str) {
                            if let Some(value) = changes.get(key) {
                                apply(key, value)?;
                            }
                        }
                    } else {
                        for (key, value) in changes.iter() {
                            apply(key, value)?;
                        }
                    }
                } else {
                    result.extend(changes.clone());
                }
                let input = self.input_id.take();
                // Even a final stage can mutate a row retained in an
                // upstream snippet's lookbehind window.
                if let Some(id) = input {
                    ChainPerl::patch(id, &result, changes.keys())?;
                }
                if let Some(id) =
                    input.filter(|_| crate::value::is_intermediate() && o.filename.is_none())
                {
                    Value::Shared(id, Box::new(Value::Object(result))).write_frame(out)?;
                    writeln!(out)?;
                } else {
                    emit(out, &result, filename, &o.filename)?;
                }
                return Ok(());
            }
        }
        if phase == "code" && !o.typescript {
            self.line += 1;
        }
        let mut context = Row::from([
            ("filename".into(), filename.into()),
            ("line".into(), self.line.into()),
        ]);
        if phase == "code" {
            if let Some(id) = self.input_id {
                context.insert("root_id".into(), id.into());
            }
            if self.downstream_after > 0 {
                context.insert("downstream_after".into(), self.downstream_after.into());
            }
        }
        // A post-hook can still mutate (and release) its last input.
        if self.buffered && phase != "pre" {
            context.insert("buffered".into(), true.into());
        }
        if o.mode == "xform" && o.language == Language::Perl && phase == "code" {
            if let Some(key) = &o.filename {
                // A filename key is literal unless explicitly prefixed
                // with @. An ordinary snippet lookup is fuzzy by default.
                let path = if key.starts_with('@') {
                    key.clone().into()
                } else {
                    wire_path(key)
                };
                context.insert("window_filename".into(), path);
            }
        }
        let annotation = (o.mode == "annotate"
            && !reference
            && o.language == Language::Perl
            && !o.typescript
            && crate::value::is_intermediate())
        .then(Value::annotation_id);
        if let Some(id) = annotation {
            context.insert("annotation_id".into(), id.into());
        }
        if self.linked {
            context.insert("linked".into(), true.into());
        }
        // Perl omits both window arguments when no window was requested.
        if o.mode == "xform" && (o.language != Language::Perl || o.before > 0 || o.after > 0) {
            if o.language == Language::Perl && !o.typescript && phase == "code" {
                context.insert("window_before".into(), o.before.into());
            } else {
                context.insert(
                    "before".into(),
                    Value::Array(self.before.iter().cloned().map(Value::Object).collect()),
                );
            }
            context.insert(
                "after".into(),
                Value::Array(
                    self.pending
                        .iter()
                        .take(o.after)
                        .map(|(r, _, id)| {
                            let v = Value::Object(r.clone());
                            if let Some(id) = id {
                                Value::Shared(*id, Box::new(v))
                            } else {
                                v
                            }
                        })
                        .collect(),
                ),
            );
        }
        if self.scope > 0 {
            context.insert("scope".into(), self.scope.into());
        }
        let mut result = self.vm.borrow_mut().eval(phase, row, context)?;
        let passed = result.get("truth").is_some_and(truth);
        let mut id = self.input_id.take();
        let mutated = result
            .remove("r")
            .and_then(|v| {
                let v = if let Value::Shared(tag, inner) = v {
                    id = Some(tag);
                    *inner
                } else {
                    v
                };
                if let Value::Object(r) = v {
                    Some(r)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| row.clone());
        if let Some(text) = take_output(&mut result, "printed") {
            if o.stage && o.language == Language::Perl {
                crate::direct_print(&text)?;
            } else {
                out.write_all(&text)?
            }
        }
        if !o.stage && result.contains_key("stdout_closed") {
            return Ok(());
        }
        if let Some(Value::String(error)) = result.remove("pre_error") {
            // A failing pre-hook runs during operation initialization.
            // An explicit exit from the hook bypasses this response.
            out.flush()?;
            eprintln!("{error}");
            crate::help::show(&["xform".into(), "--help".into()])?;
            return Err(crate::status_error(1));
        }
        if let Some(Value::String(control)) = result.remove("control") {
            if control == "last" {
                self.stopped = true;
                self.pending.clear();
            }
            return Ok(());
        }
        // A program may select another Perl handle, reopen STDOUT,
        // or change its output record separator. In that case Perl must
        // print the already serialized lines on the selected handle.
        let redirect = result.contains_key("write_records");
        let target = out;
        let mut records = Vec::new();
        let mut sink: &mut dyn Write = if redirect { &mut records } else { target };
        let out = &mut sink;
        let value = result.remove("value");
        if phase == "code" {
            match o.mode.as_str() {
                "grep" => {
                    self.rejected = None;
                    // A JavaScript filter passes on the record it
                    // evaluated, with any change the snippet made to it,
                    // and every value it left alone exactly as it came in.
                    let restored;
                    let selected = match o.language {
                        Language::Perl => &mutated,
                        Language::Javascript => {
                            restored = restore_row(row, mutated.clone());
                            &restored
                        }
                        _ => row,
                    };
                    let mut output = |r: &Row, tag: Option<u64>| {
                        if let Some(tag) =
                            tag.filter(|_| crate::value::is_intermediate() && o.filename.is_none())
                        {
                            Value::Shared(tag, Box::new(Value::Object(r.clone())))
                                .write_frame(out)?;
                            writeln!(out)
                        } else {
                            emit(out, r, filename, &o.filename)
                        }
                    };
                    if passed != o.invert {
                        self.seen = true;
                        self.forced = o.after;
                        for (mut prior, tag) in self.before.drain(..).zip(self.before_ids.drain(..))
                        {
                            if self.downstream_retains {
                                refresh_row(&mut prior, tag);
                            } else if tag.is_some() {
                                consume_revision(&mut prior, tag);
                            }
                            output(&prior, tag)?;
                        }
                        output(selected, id)?;
                    } else {
                        if o.stage && o.language == Language::Perl && o.before == 0 && o.after == 0
                        {
                            self.rejected = Some(mutated);
                            return Ok(());
                        }
                        // A record printed as the context after one match
                        // is not held to be printed again before the next.
                        if o.before != 0 && self.forced == 0 {
                            self.before.push_back(selected.clone());
                            self.before_ids.push_back(id);
                            if self.before.len() > o.before {
                                let mut discarded = self.before.pop_front().unwrap();
                                if let Some(tag) = self
                                    .before_ids
                                    .pop_front()
                                    .flatten()
                                    .filter(|_| !self.downstream_retains)
                                {
                                    consume_revision(&mut discarded, Some(tag));
                                }
                            }
                        }
                        if self.forced > 0 {
                            self.forced -= 1;
                            output(selected, id)?;
                        }
                    }
                }
                "eval" => {
                    if o.chomp && o.language == Language::Perl && value.is_none() {
                        eprintln!("Use of uninitialized value $value in scalar chomp");
                    }
                    let text = if matches!(o.language, Language::Python | Language::PerlSdk) {
                        Value::Object(mutated).to_string()
                    } else {
                        value.unwrap_or_default().text()
                    };
                    let bytes = output_bytes(&result, "value", text);
                    out.write_all(if o.chomp {
                        bytes.strip_suffix(b"\n").unwrap_or(&bytes)
                    } else {
                        &bytes
                    })?;
                    writeln!(out)?;
                }
                "assert" => {
                    if !passed {
                        eprintln!("Assertion failed! {}\nExpression: « {} »\nFilename: {filename}\nLine: {}",o.diagnostic,o.code,self.line);
                        if o.verbose {
                            eprintln!("Record: $r = {}", Value::Object(mutated));
                        }
                        // A failed assertion must abort the enclosing chain or multiplex
                        // before any later row or partial aggregate can escape.
                        return Err(crate::status_error(255));
                    }
                    if let Some(tag) =
                        id.filter(|_| crate::value::is_intermediate() && o.filename.is_none())
                    {
                        Value::Shared(tag, Box::new(Value::Object(mutated))).write_frame(out)?;
                        writeln!(out)?;
                    } else {
                        emit(out, &mutated, filename, &o.filename)?;
                    }
                }
                "annotate" => {
                    let changes = if let Some(Value::Object(fields)) = result.remove("changes") {
                        fields
                    } else {
                        mutated
                            .iter()
                            .filter(|(k, v)| row.get(*k) != Some(*v))
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect()
                    };
                    if !reference {
                        self.cache.insert(group, (changes, annotation));
                    }
                    if o.language == Language::Perl && !o.typescript {
                        emit_perl(out, value.unwrap_or_default(), filename, &o.filename)?;
                    } else {
                        emit(out, &mutated, filename, &o.filename)?;
                    }
                }
                "generate" if o.language == Language::Perl => {
                    if o.pass {
                        emit(out, row, filename, &o.filename)?
                    }
                    return match crate::generate::generate(
                        &value.unwrap_or_default().text(),
                        &o.key,
                        &mutated,
                        &mut crate::files::Output::new(out, o.filename.clone(), filename),
                    )? {
                        0 => Ok(()),
                        code => Err(crate::status_error(code)),
                    };
                }
                "generate" => {
                    if o.pass {
                        emit(out, row, filename, &o.filename)?;
                    }
                    let mut rows = if result.get("suppress").is_some_and(truth) {
                        vec![]
                    } else {
                        objects(value)
                    };
                    rows.extend(objects(result.remove("output")));
                    for mut generated in rows {
                        *crate::expr::path_mut(&mut generated, &o.key)
                            .ok_or_else(|| io::Error::other("invalid chain key"))? =
                            row.clone().into();
                        emit(out, &generated, filename, &o.filename)?;
                    }
                }
                "xform" if o.language == Language::Perl => {
                    if !result.get("suppress").is_some_and(truth) {
                        if let Some(code) = self
                            .sink_record_error
                            .filter(|_| result.contains_key("unblessed"))
                        {
                            eprintln!("Can't call method on unblessed reference");
                            return Err(crate::status_error(code));
                        }
                        match value.unwrap_or_default() {
                            Value::Array(rows) => {
                                for v in rows {
                                    emit_perl(out, v, filename, &o.filename)?;
                                }
                            }
                            Value::Shared(id, v) if result.contains_key("unblessed") => {
                                emit_perl(
                                    out,
                                    Value::Shared(id | crate::json::UNBLESSED, v),
                                    filename,
                                    &o.filename,
                                )?;
                            }
                            v => emit_perl(out, v, filename, &o.filename)?,
                        }
                    }
                }
                _ => {
                    if !result.get("suppress").is_some_and(truth) {
                        // A JavaScript xform that returns a number, string
                        // or boolean still passes its record on. Only null
                        // and undefined drop it, as in TypeScript.
                        let scalar = o.mode == "xform"
                            && o.language == Language::Javascript
                            && matches!(
                                value.as_ref().map(Value::inner),
                                Some(
                                    Value::Bool(_)
                                        | Value::Number(_)
                                        | Value::Literal(_)
                                        | Value::String(_)
                                )
                            );
                        if scalar {
                            emit(out, &mutated, filename, &o.filename)?
                        } else {
                            for r in objects(value) {
                                emit(out, &r, filename, &o.filename)?
                            }
                        }
                    }
                }
            }
        }
        if o.language == Language::Perl && !o.typescript {
            // push_output queues individual values. An array argument is
            // one JSON array, unlike an array returned from the expression.
            if let Some(Value::Array(items)) = result.remove("output") {
                for item in items {
                    emit_perl(out, item, filename, &o.filename)?;
                }
            }
        } else {
            for r in objects(result.remove("output")) {
                emit(out, &r, filename, &o.filename)?
            }
        }
        if redirect && !records.is_empty() {
            let records = std::str::from_utf8(&records).map_err(io::Error::other)?;
            let lines = records.split_inclusive('\n').map(Value::from).collect();
            let mut reply = self
                .vm
                .borrow_mut()
                .exchange(&Row::from([("write_records".into(), Value::Array(lines))]))?;
            if let Some(text) = take_output(&mut reply, "printed") {
                target.write_all(&text)?;
            }
        }
        if o.language == Language::Perl && !o.typescript {
            if let Some(Value::Array(items)) = result.get("input") {
                if let Some(v) = items.iter().find(|v| !matches!(v, Value::Object(_))) {
                    return Err(io::Error::other(format!(
                        "Can't use string (\"{}\") as a HASH ref",
                        v.text()
                    )));
                }
            }
        }
        let inserted = objects(result.remove("input"));
        if o.mode == "xform" && o.language == Language::Perl && o.after > 0 && phase == "code" {
            self.pending
                .extend(inserted.into_iter().map(|r| (r, filename.into(), None)));
        } else {
            for r in inserted.into_iter().rev() {
                self.pending.push_front((r, filename.into(), None));
            }
        }
        Ok(())
    }
    fn drain(&mut self, finish: bool, out: &mut impl Write) -> io::Result<()> {
        let after = if self.options.mode == "xform" && !finish {
            self.options.after
        } else {
            0
        };
        while self.pending.len() > after {
            let (row, file, id) = self.pending.pop_front().unwrap();
            self.input_id = id;
            // With Perl lookahead the implicit filename belongs to the
            // most recent read, including while draining the last window.
            let file = if self.options.mode == "xform"
                && self.options.after > 0
                && self.options.language == Language::Perl
            {
                self.pending
                    .back()
                    .map(|(_, name, _)| name.clone())
                    .unwrap_or(file)
            } else {
                file
            };
            self.evaluate(&row, &file, "code", out)?;
            if self.options.mode == "xform"
                && self.options.before > 0
                && (self.options.language != Language::Perl || self.options.typescript)
            {
                self.before.push_front(row);
                self.before.truncate(self.options.before);
            }
        }
        Ok(())
    }
    pub fn run(mut self, out: &mut impl Write) -> io::Result<i32> {
        if !self.options.pre.is_empty() {
            self.evaluate(&Row::new(), "-", "pre", out)?;
            self.drain(false, out)?;
        }
        if self.options.files.is_empty() {
            self.options.files.push("-".to_owned())
        }
        let o = &self.options;
        let child_input =
            o.language == Language::Perl && (o.mode == "generate" || SharedInput::needed(&o.code));
        let batch = !child_input
            && o.filename.is_none()
            && matches!(o.mode.as_str(), "grep" | "xform" | "eval")
            && o.before == 0
            && o.after == 0
            && o.imports.is_empty()
            && o.pre.is_empty()
            && o.post.is_empty()
            && ![
                "push_input",
                "select",
                "STDOUT",
                "$\\",
                "last",
                "STDIN",
                "ARGV",
                "eof",
                "$/",
                "readline",
                "<>",
                "eval",
                "require",
                "use ",
                "goto",
                "&",
                "*main",
            ]
            .iter()
            .any(|s| o.code.contains(s));
        let track_argv = o.language == Language::Perl
            && [&o.pre, &o.code, &o.post]
                .iter()
                .any(|s| s.contains("ARGV"));
        let mut skipped = 0_u64;
        'files: for name in std::mem::take(&mut self.options.files) {
            let _file = crate::json::named_input(name != "-");
            skipped += 1;
            let mut shared = SharedInput::new(name == "-" && child_input);
            let source: Box<dyn Read> = if name == "-" {
                shared.reader()?
            } else {
                let path = self
                    .vm
                    .borrow()
                    .cwd
                    .as_deref()
                    .unwrap_or(std::path::Path::new(""))
                    .join(&name);
                match File::open(path) {
                    Ok(f) if f.metadata().is_ok_and(|m| m.is_dir()) => {
                        crate::files::cannot_open(&name, "Is a directory");
                        continue;
                    }
                    Ok(f) => Box::new(f),
                    Err(e) => {
                        crate::files::cannot_open(&name, e);
                        continue;
                    }
                }
            };
            if track_argv {
                self.vm
                    .borrow_mut()
                    .exchange(&Row::from([("begin_file".into(), skipped.into())]))?;
                skipped = 0;
            }
            let mut input = BufReader::new(source);
            let mut line = Vec::new();
            if !(name == "-" && self.vm.borrow().reopened_stdin)
                && input.fill_buf()?.starts_with(b"\xef\xbb\xbf")
            {
                input.consume(3)
            }
            loop {
                line.clear();
                if name == "-" && self.vm.borrow().reopened_stdin {
                    // Reopening STDIN replaces the input descriptor in the
                    // worker. The old reader may still contain buffered
                    // records that Perl would have discarded on reopen.
                    let reply = self
                        .vm
                        .borrow_mut()
                        .exchange(&Row::from([("next_stdin".into(), 1.into())]))?;
                    let Some(text) = reply.get("line").and_then(Value::as_str) else {
                        break;
                    };
                    line.extend_from_slice(text.as_bytes());
                } else {
                    crate::stream::before_line(&input, out)?;
                    let n = if self.vm.borrow().slurp {
                        input.read_to_end(&mut line)?
                    } else {
                        input.read_until(10, &mut line)?
                    };
                    if n == 0 {
                        break;
                    }
                    shared.sync(&mut input)?;
                }
                if self.options.typescript && line.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                let Some(row) = crate::json::decode(&line, false) else {
                    return Ok(crate::json::invalid(&line, false));
                };
                self.pending.push_back((row, name.clone(), None));
                if batch && self.line > 0 {
                    let mut used = 0;
                    for next in input.buffer().split_inclusive(|&c| c == 10).take(31) {
                        if next.last() != Some(&10) || next.len() + used > 32768 {
                            break;
                        }
                        let Some(row) = crate::json::decode(next, false) else {
                            break;
                        };
                        self.pending.push_back((row, name.clone(), None));
                        used += next.len();
                    }
                    input.consume(used);
                    self.vm.borrow_mut().prime(
                        &self.pending,
                        self.line,
                        self.options.mode == "xform",
                    )?;
                }
                // A Perl snippet can read more lines. Give its callbacks the
                // active reader, not a second reader past the buffered bytes.
                if self.options.language == Language::Perl {
                    self.vm.borrow_mut().input_is_stdin = name == "-";
                    self.vm.borrow_mut().active_stdin = Some(input);
                    let status = self.drain(false, out);
                    input = self.vm.borrow_mut().active_stdin.take().unwrap();
                    status?;
                    if std::mem::take(&mut self.vm.borrow_mut().closed_argv) {
                        break;
                    }
                } else {
                    self.drain(false, out)?
                }
                if self.stopped {
                    break 'files;
                }
            }
        }
        self.drain(true, out)?;
        if !self.options.post.is_empty() {
            self.evaluate(&Row::new(), "-", "post", out)?;
            self.drain(true, out)?;
        }
        if self.options.language == Language::Perl && self.vm.borrow().outstanding == 0 {
            let status = self.vm.borrow_mut().shutdown()?;
            if status != 0 {
                return Ok(status);
            }
        }
        Ok(self.exit_code())
    }
    pub(crate) fn exit_code(&self) -> i32 {
        i32::from(self.options.mode == "grep" && !self.seen)
    }
}
pub fn plugin_path(name: &str) -> Option<String> {
    if name.is_empty() || name.contains(['/', '\\', ':']) || name.starts_with('.') {
        return None;
    }
    let dir = std::path::PathBuf::from(env::var_os("RECS_PLUGIN_DIR").filter(|s| !s.is_empty())?);
    ["ts", "js"]
        .iter()
        .map(|ext| dir.join(format!("{name}.{ext}")))
        .find(|p| p.is_file())?
        .to_str()
        .map(str::to_owned)
}

#[cfg(test)]
pub fn discover() -> io::Result<serde_json::Value> {
    let mut plugins = vec![];
    if let Some(entries) =
        env::var_os("RECS_PLUGIN_DIR").and_then(|dir| std::fs::read_dir(dir).ok())
    {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let Some(imports) = plugin_path(name).filter(|s| path == std::path::Path::new(s))
            else {
                continue;
            };
            let (_, info) = Worker::start_worker(&Options {
                mode: "inspect".into(),
                imports,
                language: Language::Javascript,
                ..Default::default()
            })?;
            if info.get("plugin").is_some_and(truth) {
                let documentation = info
                    .get("documentation")
                    .map(|v| serde_json::from_str::<serde_json::Value>(&v.to_string()))
                    .transpose()?;
                plugins.push(serde_json::json!({"name":name,"documentation":documentation}));
            }
        }
    }
    Ok(plugins.into())
}
pub fn run(args: &[String], out: &mut impl Write, ts: bool) -> io::Result<Option<i32>> {
    Language::validate(args)?;
    let mut options = match Options::parse(args) {
        Ok(Some(options)) => options,
        Ok(None) => return Ok(None),
        Err(_) => {
            eprintln!("recs: snippet file is not valid UTF-8");
            return Ok(Some(2));
        }
    };
    options.typescript = ts;
    let original = options.language == Language::Perl;
    let runner = match Runner::create(options) {
        Ok(r) => r,
        Err(e) if original && e.to_string().starts_with("Compilation error:") => {
            if args[0] == "xform" {
                eprintln!("FATAL: Problem compiling a snippet: {e}");
            } else {
                eprintln!("{e}");
                crate::help::show(&[args[0].clone(), "--help".into()])?;
            }
            return Ok(Some(1));
        }
        Err(e) => {
            eprintln!("recs: {e}");
            return Ok(Some(255));
        }
    };
    match runner.run(out) {
        Ok(code) => Ok(Some(code)),
        Err(e) if crate::exit_code(&e).is_some() => Ok(crate::exit_code(&e)),
        Err(e) if e.kind() == io::ErrorKind::Other => {
            eprintln!("recs: {e}");
            Ok(Some(255))
        }
        Err(e) => Err(e),
    }
}

/// The explicit `recs -- script.pl` entry point runs user code with SDK
/// proxies. No legacy recs CLI or module tree is loaded.
pub fn script(args: &[String]) -> io::Result<i32> {
    let Some(path) = args.first() else {
        return Ok(2);
    };
    let path = std::path::absolute(path)?;
    if !path.is_file() {
        eprintln!("Couldn't read file {}", args[0]);
        return Ok(2);
    }
    let mut vm = Worker::new(&Options {
        mode: "script".into(),
        ..Default::default()
    })?;
    let mut result = vm.exchange(&Row::from([
        ("script".into(), path.to_string_lossy().into_owned().into()),
        (
            "argv".into(),
            Value::Array(args[1..].iter().cloned().map(Value::String).collect()),
        ),
    ]))?;
    if let Some(text) = take_output(&mut result, "printed") {
        io::stdout().write_all(&text)?;
    }
    if let Some(err) = result.get("error").and_then(Value::as_str) {
        if !err.is_empty() {
            eprint!("{err}");
            return Ok(255);
        }
    }
    Ok(0)
}

// Adapt the legacy SDK tests' public init / record / done messages to the
// persistent evaluator. CLI callers stop on errors. Protocol callers can
// keep the same session alive and submit more records after a bad record.
#[cfg(test)]
pub fn test_session(params: &serde_json::Value) -> serde_json::Value {
    use serde_json::json;
    let language = Language::parse(params[0].as_str().unwrap()).unwrap();
    let messages = params[1].as_array().unwrap();
    let mode = messages[0]["mode"].as_str().unwrap();
    if !matches!(mode, "grep" | "xform" | "eval" | "generate") {
        return json!([{"type":"error","message":format!("Invalid mode: {mode}")}]);
    }
    let mut vm = match Worker::new(&Options {
        language,
        mode: mode.into(),
        code: messages[0]["code"].as_str().unwrap().into(),
        ..Default::default()
    }) {
        Ok(machine) => machine,
        Err(err) => return json!([{"type":"error","message":err.to_string()}]),
    };
    let mut responses = vec![];
    let convert = |v: Value| serde_json::from_str::<serde_json::Value>(&v.to_string()).unwrap();
    for (i, msg) in messages.iter().skip(1).enumerate() {
        if msg["type"] == "done" {
            break;
        }
        let row = crate::json::driver(msg["data"].to_string().as_bytes()).unwrap();
        let context = Row::from([
            ("line".into(), (i + 1).into()),
            ("filename".into(), "NONE".into()),
        ]);
        match vm.eval("code", &row, context) {
            Ok(mut answer) => match mode {
                "grep" => responses
                    .push(json!({"type":"filter","passed":answer.get("truth").is_some_and(truth)})),
                "eval" => responses
                    .push(json!({"type":"result","data":convert(answer.remove("r").unwrap())})),
                _ => {
                    let mut items = objects(answer.remove("output"));
                    if !answer.get("suppress").is_some_and(truth) {
                        items.extend(objects(answer.remove("value")));
                    }
                    for obj in items {
                        responses.push(json!({"type":"emit","data":convert(obj.into())}))
                    }
                }
            },
            Err(e) => responses.push(json!({"type":"error","message":e.to_string()})),
        }
        responses.push(json!({"type":"record_done"}));
    }
    json!(responses)
}
