//! Test-only adapter for the TypeScript model API, which returns materialized
//! intermediate results. The native UI uses jobs and paged data directly.
use super::model::*;
use crate::pipeline::Stage;
use serde_json::{json, Value as V};
use std::{
    fs,
    io::{self, Read, Seek, Write},
    time::Instant,
};

pub fn ancestors(s: &V, target: &str) -> Vec<V> {
    let mut id = target;
    let mut result = Vec::new();
    let mut seen = std::collections::HashSet::new();
    while let Some(stage) = s["stages"].get(id) {
        if !seen.insert(id) {
            break;
        }
        result.push(stage.clone());
        let Some(parent) = stage["parentId"].as_str() else {
            break;
        };
        id = parent
    }
    result.reverse();
    result
}
fn error(msg: &str) -> io::Error {
    io::Error::other(msg.to_owned())
}
pub fn load(input: &V) -> io::Result<Vec<V>> {
    let source = &input["source"];
    if source["kind"] == "file" {
        return parse(&fs::read_to_string(text(&source["path"]))?);
    }
    Ok(list(&source["records"]).to_vec())
}
fn parse(buf: &str) -> io::Result<Vec<V>> {
    buf.trim_start_matches('\u{feff}')
        .lines()
        .filter(|s| !s.trim().is_empty())
        .map(|s| Ok(serde_json::from_str(s)?))
        .collect()
}
fn lines(records: &[V]) -> String {
    let mut buf = String::new();
    for v in records {
        buf.push_str(&v.to_string());
        buf.push('\n');
    }
    buf
}
pub fn result(rows: Vec<V>, lines: Vec<String>, input: &str, id: &str, start: Instant) -> V {
    let mut seen = std::collections::HashSet::new();
    let fields: Vec<_> = rows
        .iter()
        .filter_map(V::as_object)
        .flat_map(|m| m.keys())
        .filter(|&k| seen.insert(k))
        .collect();
    let n = rows.len().min(10);
    let sample = rows
        .iter()
        .take(n)
        .map(|v| v.to_string().encode_utf16().count() * 2)
        .sum::<usize>();
    let bytes = (sample * rows.len() + n / 2) / n.max(1)
        + lines
            .iter()
            .map(|l| l.encode_utf16().count() * 2)
            .sum::<usize>();
    json!({"key":format!("{input}:{id}"),"inputId":input,"stageId":id,"fieldNames":fields,
           "records":rows,"lines":lines,"spillFile":null,"computedAt":now(),"computeTimeMs":start.elapsed().as_secs_f64()*1000.,
           "sizeBytes":bytes,"recordCount":rows.len()})
}
fn run(config: &V, input: &V, rows: &[V]) -> io::Result<(Vec<V>, Vec<String>)> {
    let name = text(&config["operationName"]);
    let mut args = vec![name.to_owned()];
    args.extend(list(&config["args"]).iter().map(|a| text(a).to_owned()));
    if let Some(rows) = js_filter(&args, rows) {
        return Ok((rows, vec![]));
    }
    let mut args = super::command::argv(config);
    let mut buf = vec![];
    let invalid = || error(&format!("Invalid Explorer stage: {name}"));
    let status = match name {
        "fromps" => crate::processes::run(&args[1..], &mut buf, true)?.ok_or_else(invalid)?,
        "fromdb" => crate::database::Database::parse(&args, true)
            .ok_or_else(invalid)?
            .run(&args, &mut buf)?,
        "frommongo" => crate::mongo::Query::parse(&args[1..])
            .ok_or_else(invalid)?
            .run(&mut buf)?,
        "fromxml" | "fromjsonarray" if input["source"]["kind"] == "file" => {
            args.push(text(&input["source"]["path"]).into());
            if name == "fromxml" {
                crate::xml::Xml::parse(&args)
                    .ok_or_else(invalid)?
                    .run(&args, &mut buf)?
            } else {
                crate::array::Import::parse(&args)
                    .ok_or_else(invalid)?
                    .run(&args, &mut buf)?
            }
        }
        _ => {
            let content = if name.starts_with("from") {
                if input["source"]["kind"] == "file" {
                    fs::read_to_string(text(&input["source"]["path"]))?
                } else {
                    lines(list(&input["source"]["records"]))
                }
            } else {
                lines(rows)
            };
            // Stage::feed round-trips every record to the snippet worker.
            // With a built CLI exercise the UI runner, including its batching,
            // input handling and status checks. Keep a units-only fallback.
            if let Some(binary) = std::env::var_os("RECS_EXPLORER_BINARY")
                .filter(|_| matches!(name, "xform" | "eval" | "grep"))
            {
                let bytes = super::jobs::replay_snippet(binary.into(), config, content.as_bytes())?;
                return decode(name, bytes);
            }
            let mut stage = if let Some(op) = Stage::parse(&args) {
                op
            } else if let Some(path) = crate::snippets::plugin_path(name) {
                Stage::Script(Box::new(crate::snippets::Runner::plugin(path, &args[1..])?))
            } else if !known(name) && !name.is_empty() {
                Stage::Program(args, tempfile::tempfile()?, None)
            } else {
                return Err(invalid());
            };
            for l in content.trim_start_matches('\u{feff}').lines() {
                stage.feed(l.as_bytes(), &mut buf)?;
            }
            let mut tmp = tempfile::spooled_tempfile(1024 * 1024);
            stage.close(&mut tmp)?;
            tmp.flush()?;
            tmp.rewind()?;
            tmp.read_to_end(&mut buf)?;
            0
        }
    };
    if status != 0 {
        return Err(invalid());
    }
    decode(name, buf)
}
fn decode(name: &str, buf: Vec<u8>) -> io::Result<(Vec<V>, Vec<String>)> {
    let result = String::from_utf8(buf).map_err(|e| io::Error::other(e.to_string()))?;
    if name.starts_with("to") || name == "eval" {
        Ok((vec![], result.lines().map(String::from).collect()))
    } else {
        Ok((parse(&result)?, vec![]))
    }
}
pub fn execute(s: &mut V, target: &str) -> io::Result<V> {
    let start = Instant::now();
    let path = ancestors(s, target);
    if path.is_empty() {
        return Err(error("Stage not found in pipeline"));
    }
    let input_id = text(&s["activeInputId"]).to_owned();
    let input = s["inputs"][&input_id].clone();
    let first = path
        .iter()
        .find(|stage| stage["config"]["enabled"] == true)
        .unwrap_or(&path[0]);
    let name = text(&first["config"]["operationName"]);
    if input.is_null() && !matches!(name, "fromps" | "fromdb" | "frommongo") {
        return Err(error("Input not found"));
    }
    let cached = path
        .iter()
        .rposition(|stage| !output(s, text(&stage["id"])).is_null());
    let mut rows = match cached {
        Some(i) => list(&output(s, text(&path[i]["id"]))["records"]).to_vec(),
        None if name.starts_with("from") => vec![],
        None => load(&input)?,
    };
    for stage in &path[cached.map_or(0, |i| i + 1)..] {
        if stage["config"]["enabled"] != true {
            continue;
        }
        let (next, lines) = run(&stage["config"], &input, &rows)?;
        rows = next;
        let id = text(&stage["id"]);
        let value = result(rows.clone(), lines, &input_id, id, start);
        let cfg = s["cacheConfig"].clone();
        super::cache::put(
            s["cache"].as_object_mut().unwrap(),
            &cfg,
            value.clone(),
            None,
        );
        if id == target {
            return Ok(value);
        }
    }
    if output(s, target).is_null() {
        let cfg = s["cacheConfig"].clone();
        let value = result(rows, vec![], &input_id, target, start);
        super::cache::put(
            s["cache"].as_object_mut().unwrap(),
            &cfg,
            value.clone(),
            None,
        );
        return Ok(value);
    }
    Ok(output(s, target).clone())
}
// The editor defaults to JavaScript. A relational operator with a numeric
// literal always calls ToNumber, unlike a string-to-string comparison.
fn js_number(v: &V) -> f64 {
    match v {
        V::Null => 0.,
        V::Bool(b) => u8::from(*b).into(),
        V::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        V::Array(a) if a.is_empty() => 0.,
        V::Array(a) if a.len() == 1 && !a[0].is_boolean() => js_number(&a[0]),
        V::String(s) => {
            let s = s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
            if s.is_empty() {
                return 0.;
            }
            for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
                if s.get(..2).is_some_and(|x| x.eq_ignore_ascii_case(prefix)) && s.len() > 2 {
                    return s[2..].chars().fold(0., |n, c| {
                        n * radix as f64 + c.to_digit(radix).map(f64::from).unwrap_or(f64::NAN)
                    });
                }
            }
            if s.bytes()
                .any(|b| b.is_ascii_alphabetic() && !matches!(b, b'E' | b'e'))
                && !matches!(s, "Infinity" | "+Infinity" | "-Infinity")
            {
                return f64::NAN;
            }
            s.parse().unwrap_or(f64::NAN)
        }
        _ => f64::NAN,
    }
}
fn js_filter(args: &[String], rows: &[V]) -> Option<Vec<V>> {
    let [op, expr] = args else { return None };
    if op != "grep" {
        return None;
    }
    let pattern=regex::Regex::new(r"^\s*\{\{([a-zA-Z_][a-zA-Z_0-9]*)\}\}\s*(>=|<=|>|<)\s*(-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?)\s*;?\s*$").unwrap();
    let m = pattern.captures(expr)?;
    let rhs = m[3].parse::<f64>().ok()?;
    Some(
        rows.iter()
            .filter(|r| {
                let lhs = r.get(&m[1]).map(js_number).unwrap_or(f64::NAN);
                match &m[2] {
                    ">=" => lhs >= rhs,
                    "<=" => lhs <= rhs,
                    ">" => lhs > rhs,
                    _ => lhs < rhs,
                }
            })
            .cloned()
            .collect(),
    )
}
