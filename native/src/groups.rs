//! Expand key groups only when their binding record becomes available.
use crate::expr::fuzzy;
use crate::value::{Row, Value};
use std::{io, sync::OnceLock};
// Set once at dispatch, before any workers bind a pattern to the first row.
pub static TYPESCRIPT: OnceLock<bool> = OnceLock::new();

pub fn check_index(name: &str, row: &Row) -> io::Result<()> {
    if name.split_once("/#index").is_some_and(|(before, after)| {
        (after.is_empty() || after.starts_with('/'))
            && matches!(crate::expr::lookup(row, before), Some(Value::Array(_)))
    }) {
        return Err(io::Error::other("Cannot select non-numeric index: #index"));
    }
    Ok(())
}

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
        let pattern = pcre2::bytes::RegexBuilder::new()
            .utf(true)
            .ucp(true)
            .build(parsed["REGEX"].as_str().unwrap())
            .map_err(io::Error::other)?;
        let matches = |name: &str| pattern.is_match(name.as_bytes()).map_err(io::Error::other);
        let ts = TYPESCRIPT.get().copied().unwrap_or_default();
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
        // The Perl walk starts at depth one with the record itself.
        if !ts && refs && (full || depth <= 1) && matches("")? {
            eprintln!("Use of uninitialized value in key group");
            result.push(String::new());
        }
        let mut stack: Vec<_> = row.iter().rev().map(|(k, v)| (k.clone(), 1, v)).collect();
        while let Some((name, level, value)) = stack.pop() {
            if (full || level + 1 >= depth)
                && (refs || !matches!(value, Value::Object(_) | Value::Array(_) | Value::Bool(_)))
                && matches(&name)?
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
                    Value::Array(items) => {
                        stack.extend(items.iter().enumerate().rev().map(|(i, v)| {
                            // Perl's KeyGroups.pm appends the literal "#index".
                            // Reading it subsequently fails. Preserve the CLI
                            // error and CSV header, but use real indices in TS mode.
                            let path = if ts {
                                format!("{name}/#{i}")
                            } else {
                                format!("{name}/#index")
                            };
                            (path, level + 1, v)
                        }))
                    }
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
