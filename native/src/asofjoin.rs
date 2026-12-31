//! Ordered backwards join with one lookahead and the latest row per group.
use crate::{
    expr::path,
    ordered::{json, Flow, Operation},
    value::{Row, Value},
};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader},
};

struct Observation {
    time: f64,
    group: String,
    row: Row,
}

fn number(value: &Value) -> Option<f64> {
    let n = value.as_number()?.float();
    n.is_finite().then_some(n)
}

fn parse_row(line: &[u8], time: &str, by: Option<&str>, previous: &mut f64) -> Option<Observation> {
    observation(crate::json::decode(line, true)?, time, by, previous)
}
fn observation(row: Row, time: &str, by: Option<&str>, previous: &mut f64) -> Option<Observation> {
    let time = number(path(&row, time)?)?;
    if time < *previous {
        return None;
    }
    *previous = time;
    let group = match by {
        None => String::new(),
        Some(key) => match path(&row, key)? {
            Value::String(s) => format!("s{s}"),
            Value::Bool(b) | Value::Comparison(b) => format!("b{b}"),
            value => format!("n{}", number(value)? + 0.0),
        },
    };
    Some(Observation { time, group, row })
}

fn error(side: &str) -> Option<Flow> {
    eprintln!("asofjoin: invalid or unsorted {side} stream");
    Some(Flow::Exit(1))
}

pub fn parse(args: &[String]) -> Option<Operation> {
    let args = crate::ordered::options(args);
    let (mut time, mut by, mut path, mut filename) = (None, None, None, None);
    let mut age = f64::INFINITY;
    let mut fields = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--time" => time = Some(it.next()?.clone()),
            "-k" | "--key" | "--by" => by = Some(it.next()?.clone()),
            "--filename-key" | "--fk" => filename = Some(it.next()?.clone()),
            "-f" | "--field" => {
                for field in it.next()?.split(',') {
                    if matches!(field, "" | "constructor" | "prototype" | "__proto__")
                        || fields.iter().any(|f| f == field)
                    {
                        return None;
                    }
                    fields.push(field.to_owned());
                }
            }
            "--max-age" => {
                let text = it.next()?;
                if text.starts_with('-') || text.trim() != text {
                    return None;
                }
                age = serde_json::from_str::<serde_json::Number>(text)
                    .ok()?
                    .as_f64()?;
                if !age.is_finite() {
                    return None;
                }
            }
            p if !p.starts_with('-') && it.len() == 0 => path = Some(p),
            _ => return None,
        }
    }
    let time = time?;
    if fields.is_empty()
        || std::iter::once(&time)
            .chain(by.iter())
            .any(|k| k.is_empty() || k.starts_with(['!', '@', '#']))
    {
        return None;
    }
    let path = path?;
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let file = File::open(path)
        .map_err(|e| eprintln!("asofjoin: {e}"))
        .ok()?;
    let mut lines = BufReader::new(file).split(b'\n');
    let mut previous_event = f64::NEG_INFINITY;
    let mut previous_observation = f64::NEG_INFINITY;
    let mut active = HashMap::new();
    let mut next: Option<Observation> = None;
    Some(Box::new(move |data, out| {
        let mut event = if let Some(line) = data {
            let Some(event) = out
                .read_row(line, true)
                .and_then(|row| observation(row, &time, by.as_deref(), &mut previous_event))
            else {
                return error("event");
            };
            Some(event)
        } else {
            None
        };
        loop {
            if next.is_none() {
                let Some(line) = lines.next() else { break };
                let Ok(line) = line else {
                    return error("observation");
                };
                next = crate::json::internal_input(false, || {
                    parse_row(&line, &time, by.as_deref(), &mut previous_observation)
                });
            }
            let Some(obs) = next.take() else {
                return error("observation");
            };
            // EOF still checks the entire unused tail, without retaining it.
            if let Some(event) = event.as_ref() {
                if obs.time > event.time {
                    next = Some(obs);
                    break;
                }
                active.insert(obs.group, (obs.time, obs.row));
            }
        }
        let Some(event) = event.as_mut() else {
            return Some(Flow::Next);
        };
        let found = active
            .get(&event.group)
            .filter(|(t, _)| event.time - t <= age);
        for field in &fields {
            if event.row.contains_key(field) {
                eprintln!("asofjoin: existing event field {field}");
                return Some(Flow::Exit(1));
            }
            let value = found
                .and_then(|(_, row)| row.get(field))
                .cloned()
                .unwrap_or_default();
            event.row.insert(field.clone(), value);
        }
        if let Some(key) = &filename {
            crate::files::set_filename(&mut event.row, key, "NONE")?;
        }
        // Perl asofjoin emits JSON via push_line, even between in-memory
        // stages. Comparison values become ordinary booleans at this point.
        crate::value::intermediate(false, || json(out, &event.row))
    }))
}
