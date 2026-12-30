//! Type checks and explicit scalar coercion in declaration order.
use crate::{
    ordered::{json, Flow, Operation},
    value::{write_row, Number, Row, Value},
};
use std::{collections::HashSet, fs::File, io::Write};

fn reserved(part: &str) -> bool {
    matches!(part, "" | "__proto__" | "constructor" | "prototype") || part.contains('\\')
}

fn slot<'a>(row: &'a mut Row, key: &str) -> Option<&'a mut Value> {
    let mut parts = key.split('/');
    let mut value = row.get_mut(parts.next()?)?;
    for part in parts {
        value = match value.inner_mut() {
            Value::Object(map) | Value::Record(map) => map.get_mut(part)?,
            Value::Array(items) => {
                let index = part.strip_prefix('#')?;
                if !index.bytes().all(|c| c.is_ascii_digit()) {
                    return None;
                }
                items.get_mut(index.parse::<usize>().ok()?)?
            }
            _ => return None,
        };
    }
    Some(value)
}

fn finite(value: &Value) -> bool {
    match value.inner() {
        Value::Number(_) | Value::Literal(_) => value.num().float().is_finite(),
        Value::Object(row) | Value::Record(row) => row.values().all(finite),
        Value::Array(items) => items.iter().all(finite),
        _ => true,
    }
}

fn valid(value: &Value, kind: &str) -> bool {
    match value.inner() {
        Value::Null => kind == "null",
        Value::String(_) => kind == "string",
        Value::Bool(_) | Value::Comparison(_) => kind == "bool",
        Value::Array(_) => kind == "array",
        Value::Object(_) | Value::Record(_) => kind == "object",
        Value::PerlRef(_) | Value::Shared(..) => false,
        Value::Number(_) | Value::Literal(_) | Value::Compared(_) | Value::ExactKey(_) => {
            let n = value.num().float();
            n.is_finite()
                && (kind == "number"
                    || (kind == "int" && n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0))
        }
    }
}

fn convert(text: &str, kind: &str) -> Option<Value> {
    if text.trim() != text {
        return None;
    }
    let value = match kind {
        "bool" => Value::Bool(text.parse().ok()?),
        "int" | "number" => {
            let n = serde_json::from_str::<serde_json::Number>(text)
                .ok()?
                .as_f64()?;
            if kind == "int" {
                if n.fract() != 0.0 || n.abs() > 9_007_199_254_740_991.0 {
                    return None;
                }
                Value::from(n as i64)
            } else {
                Value::Literal(Box::new((Number::Float(n), text.to_owned(), None)))
            }
        }
        _ => return None,
    };
    Some(value)
}

pub fn parse(args: &[String]) -> Option<Operation> {
    let mut fields = Vec::new();
    let mut keys = HashSet::new();
    let mut coerce = HashSet::new();
    let (mut errors, mut rejects) = (None, None);
    let args = crate::ordered::options(args);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-k" | "--key" | "--schema" => {
                for field in it.next()?.split(',') {
                    let (key, kind) = field.split_once(':')?;
                    if key.starts_with(['@', '!', '#'])
                        || key.split('/').any(reserved)
                        || !keys.insert(key)
                        || !matches!(
                            kind,
                            "int" | "string" | "bool" | "number" | "array" | "object" | "null"
                        )
                    {
                        return None;
                    }
                    fields.push((key.to_owned(), kind.to_owned()));
                }
            }
            "--coerce" => coerce.extend(it.next()?.split(',').map(str::to_owned)),
            "--errors-key" => errors = Some(it.next()?.clone()),
            "--rejects" => rejects = Some(it.next()?.clone()),
            _ => return None,
        }
    }
    if fields.is_empty()
        || errors
            .as_ref()
            .is_some_and(|key| reserved(key) || key.contains('/'))
        || coerce.iter().any(|k| {
            !fields
                .iter()
                .any(|(key, kind)| key == k && matches!(kind.as_str(), "bool" | "number" | "int"))
        })
    {
        return None;
    }
    let mut file = if let Some(path) = rejects {
        errors.get_or_insert_with(|| "errors".into());
        let mut options = File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        Some(
            options
                .open(path)
                .map_err(|e| eprintln!("rejects: {e}"))
                .ok()?,
        )
    } else {
        None
    };
    Some(Box::new(move |data, out| {
        let Some(line) = data else {
            return Some(Flow::Next);
        };
        let mut row = crate::json::decode(line, true)?;
        if !row.values().all(finite) {
            eprintln!("Number out of range");
            return Some(Flow::Exit(1));
        }
        if errors.as_ref().is_some_and(|key| row.contains_key(key)) {
            eprintln!("Errors field already exists");
            return Some(Flow::Exit(1));
        }
        let mut issues = Vec::new();
        for (key, kind) in &fields {
            let Some(value) = slot(&mut row, key) else {
                issues.push(format!("{key} is missing"));
                continue;
            };
            if valid(value, kind) {
                continue;
            }
            if coerce.contains(key) {
                if let Some(replacement) = value.as_str().and_then(|s| convert(s, kind)) {
                    *value = replacement;
                    continue;
                }
            }
            issues.push(format!("{key} must be {kind}"));
        }
        let failed = !issues.is_empty();
        if let Some(key) = &errors {
            if failed || file.is_none() {
                row.insert(
                    key.clone(),
                    Value::Array(issues.into_iter().map(Value::from).collect()),
                );
            }
        } else if failed {
            eprintln!("{}", issues.join(", "));
            return Some(Flow::Exit(1));
        }
        if let (true, Some(writer)) = (failed, file.as_mut()) {
            if let Err(e) = crate::value::intermediate(false, || write_row(writer, &row))
                .and_then(|_| writeln!(writer))
            {
                eprintln!("rejects: {e}");
                return Some(Flow::Exit(1));
            }
            return Some(Flow::Next);
        }
        json(out, &row)
    }))
}
