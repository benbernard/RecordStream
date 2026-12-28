//! Expand key groups only when their binding record becomes available.
use crate::expr::fuzzy;
use crate::value::{Row, Value};
use regex::Regex;
use std::io;

pub fn expand(spec: &str, row: &Row) -> io::Result<Vec<String>> {
    let mut result = vec![];
    for key in spec.split(',') {
        let Some(body) = key.strip_prefix('!') else {
            result.push(
                key.strip_prefix('@')
                    .map(|s| fuzzy(row, s))
                    .unwrap_or_else(|| key.to_owned()),
            );
            continue;
        };
        let body = body.replace("\\!", "\0");
        let mut parts = body.split('!');
        let pattern =
            Regex::new(&parts.next().unwrap().replace('\0', "!")).map_err(io::Error::other)?;
        let mut depth = 1;
        let mut refs = false;
        let mut full = false;
        let mut sort = false;
        for flag in parts {
            match flag {
                "rr" | "returnrefs" => refs = true,
                "f" | "full" => full = true,
                "s" | "sort" => sort = true,
                "" => {}
                _ => {
                    depth = flag
                        .strip_prefix("d=")
                        .or_else(|| flag.strip_prefix("depth="))
                        .and_then(|s| s.parse::<usize>().ok())
                        .ok_or_else(|| io::Error::other("invalid key group option"))?
                }
            }
        }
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
