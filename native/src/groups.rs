//! Expand key groups only when their binding record becomes available.
use crate::expr::fuzzy;
use crate::value::{Row, Value};
use regex::Regex;
use std::io;

/// Return the normalized form used by both the CLI and the Perl snippet API.
pub fn parse(spec: &str) -> io::Result<Row> {
    let malformed = || io::Error::other(format!("Malformed group spec: {spec}"));
    let body = spec
        .strip_prefix('!')
        .ok_or_else(malformed)?
        .replace("\\!", "\0");
    let (pattern, flags) = body.split_once('!').ok_or_else(malformed)?;
    let pattern = pattern.replace('\0', "!");
    let mut options = Row::new();
    for flag in flags
        .trim_end_matches('!')
        .split('!')
        .filter(|s| !s.is_empty())
    {
        let (name, value) = flag
            .split_once('=')
            .map(|(k, v)| (k, Some(v)))
            .unwrap_or((flag, None));
        let key = match name {
            "rr" | "returnrefs" => "return_refs",
            "f" | "full" => "full_match",
            "s" | "sort" => "sort",
            "d" | "depth" => "depth",
            _ => return Err(malformed()),
        };
        if options.insert(key.into(), value.into()).is_some() {
            return Err(io::Error::other(format!(
                "Already specified option '{name}'"
            )));
        }
    }
    Ok(Row::from([
        ("REGEX".into(), pattern.into()),
        ("OPTIONS".into(), options.into()),
    ]))
}

pub fn expand(spec: &str, row: &Row) -> io::Result<Vec<String>> {
    let mut result = vec![];
    for key in spec.split(',') {
        if !key.starts_with('!') {
            result.push(
                key.strip_prefix('@')
                    .map(|s| fuzzy(row, s))
                    .unwrap_or_else(|| key.to_owned()),
            );
            continue;
        }
        let parsed = parse(key)?;
        let pattern = Regex::new(parsed["REGEX"].as_str().unwrap()).map_err(io::Error::other)?;
        let flags = parsed["OPTIONS"].as_object().unwrap();
        let depth = flags
            .get("depth")
            .and_then(Value::as_str)
            .unwrap_or("1")
            .parse::<usize>()
            .map_err(io::Error::other)?;
        let refs = flags.contains_key("return_refs");
        let full = flags.contains_key("full_match");
        let sort = flags.contains_key("sort");
        let offset = result.len();
        let mut stack: Vec<_> = row.iter().rev().map(|(k, v)| (k.clone(), 1, v)).collect();
        while let Some((name, level, value)) = stack.pop() {
            if (full || level + 1 >= depth)
                && (refs || !matches!(value, Value::Object(_) | Value::Array(_) | Value::Bool(_)))
                && pattern.is_match(&name)
            {
                result.push(name.clone());
            }
            if full || level < depth {
                match value {
                    Value::Object(map) => stack.extend(
                        map.iter()
                            .rev()
                            .map(|(k, v)| (format!("{name}/{k}"), level + 1, v)),
                    ),
                    Value::Array(items) => stack.extend(
                        items
                            .iter()
                            .enumerate()
                            .rev()
                            .map(|(i, v)| (format!("{name}/#{i}"), level + 1, v)),
                    ),
                    _ => {}
                }
            }
        }
        if sort {
            result[offset..].sort()
        }
    }
    Ok(result)
}
