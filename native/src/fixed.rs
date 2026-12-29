//! Fixed-width input is decoded one physical line at a time. Validate all
//! destination shapes before reading so a bad schema cannot lose columns.
use crate::ordered::{json, Flow, Operation};
use crate::value::{Row, Value};
use std::collections::HashMap;

struct Field {
    key: String,
    width: usize,
    int: bool,
}

fn schema(spec: &str, shape: &mut HashMap<String, &'static str>) -> Option<Field> {
    let mut parts = spec.split(':');
    let key = parts.next()?;
    let width = parts.next()?;
    if !width.bytes().all(|b| b.is_ascii_digit()) || key.starts_with(['@', '#']) {
        return None;
    }
    let width = width.parse::<i32>().ok().filter(|&w| w > 0)? as usize;
    let int = match parts.next() {
        None | Some("string") => false,
        Some("int") => true,
        _ => return None,
    };
    if parts.next().is_some() || key.contains('\\') {
        return None;
    }
    let mut path = String::new();
    for (i, part) in key.split('/').enumerate() {
        if i >= 64 || matches!(part, "" | "constructor" | "__proto__" | "prototype") {
            return None;
        }
        let kind = if let Some(n) = part.strip_prefix('#') {
            let index = n.parse::<u32>().ok()?;
            if index > 100_000 || index.to_string() != n {
                return None;
            }
            "array"
        } else {
            "object"
        };
        if *shape.entry(path.clone()).or_insert(kind) != kind {
            return None;
        }
        path.push('/');
        path.push_str(part);
    }
    if shape.insert(path, "field").is_some() {
        return None;
    }
    Some(Field {
        key: key.into(),
        width,
        int,
    })
}

fn convert(mut text: &str, fields: &[Field], chars: bool, trim: bool) -> Result<Row, String> {
    let mut row = Row::new();
    for field in fields {
        let end = if chars {
            text.chars()
                .take(field.width)
                .map(char::len_utf8)
                .sum::<usize>()
        } else {
            field.width
        };
        let invalid = || format!("short row or split character at {}", field.key);
        let (value, rest) = text.split_at_checked(end).ok_or_else(invalid)?;
        if chars && value.chars().count() != field.width {
            return Err(invalid());
        }
        text = rest;
        let value = if trim || field.int {
            value.trim_matches([' ', '\t'])
        } else {
            value
        };
        let value = if field.int {
            let n = value
                .parse::<i64>()
                .ok()
                .filter(|n| n.unsigned_abs() <= 9_007_199_254_740_991)
                .ok_or_else(|| format!("invalid integer at {}", field.key))?;
            Value::from(n)
        } else {
            Value::from(value)
        };
        *crate::expr::path_mut(&mut row, &field.key).ok_or("invalid destination")? = value;
    }
    if !text.is_empty() {
        return Err("long row".into());
    }
    Ok(row)
}

pub fn parse(args: &[String]) -> Option<Operation> {
    let (mut chars, mut trim) = (false, true);
    let mut fields = Vec::new();
    let mut shape = HashMap::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--chars" => chars = true,
            "--no-trim" => trim = false,
            "--fields" | "--key" | "-k" => {
                for spec in args.next()?.split(',') {
                    fields.push(schema(spec, &mut shape)?);
                }
            }
            _ => return None,
        }
    }
    if fields.is_empty() {
        return None;
    }
    let mut line = 0u64;
    Some(Box::new(move |data, out| {
        let Some(data) = data else {
            return Some(Flow::Next);
        };
        line += 1;
        let text = std::str::from_utf8(data.strip_suffix(b"\r").unwrap_or(data)).ok()?;
        match convert(text, &fields, chars, trim) {
            Ok(row) => json(out, &row),
            Err(error) => {
                eprintln!("fromfixed: row {line}: {error}");
                Some(Flow::Exit(1))
            }
        }
    }))
}
