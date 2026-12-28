//! Native terminal pipeline editor.
mod cache;
mod executor;
mod inspect;
mod model;
mod search;
mod session;
#[cfg(test)]
pub mod test_api;
mod ui;
mod vim;

use model::{initial, list, now, reduce, text};
use serde_json::json;
use std::io::{self, Write};
pub fn run(args: &[String]) -> io::Result<i32> {
    let base = session::base()?;
    if args.iter().any(|a| a == "--list") {
        let sessions = session::sessions(&base);
        if sessions.is_empty() {
            writeln!(io::stdout(), "No saved sessions.")?;
        } else {
            writeln!(io::stdout(), "Saved sessions:\n")?;
            for m in sessions {
                let name = m["name"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(text(&m["sessionId"]));
                let age = now().saturating_sub(m["lastAccessedAt"].as_i64().unwrap_or_default());
                let age = match age {
                    ..60000 => "just now".to_string(),
                    60000..3600000 => format!("{}m ago", age / 60000),
                    3600000..86400000 => format!("{}h ago", age / 3600000),
                    _ => format!("{}d ago", age / 86400000),
                };
                writeln!(
                    io::stdout(),
                    "  {name}\n    {} stages, last used {age}\n",
                    m["stageCount"]
                )?;
            }
        }
        return Ok(0);
    }
    if args.iter().any(|a| a == "--clean") {
        let n = session::clean(&base, 604800000)?;
        if n == 0 {
            writeln!(io::stdout(), "No sessions to clean up.")?;
        } else {
            writeln!(
                io::stdout(),
                "Removed {n} session{} older than 7 days.",
                if n == 1 { "" } else { "s" }
            )?;
        }
        return Ok(0);
    }
    let mut options = args.iter();
    let (mut key, mut pipeline, mut file) = (None, None, None);
    while let Some(arg) = options.next() {
        match arg.as_str() {
            "--session" | "-s" => key = options.next(),
            "--pipeline" | "-p" => pipeline = options.next(),
            "-h" | "--help" => {
                writeln!(
                    io::stdout(),
                    "Usage: recs explorer [options] [inputfile]

Options:
  --session, -s <id>     Resume a saved session
  --pipeline, -p <cmd>   Start with an initial pipeline command
  --list                 List saved sessions
  --clean                Remove sessions older than 7 days

Supported file types: .csv, .tsv, .xml, .jsonl, .json, .ndjson"
                )?;
                return Ok(0);
            }
            v if !v.starts_with('-') => file = Some(arg),
            _ => {}
        }
    }
    let mut s = initial();
    if let Some(key) = key {
        let data = session::load(&base, key)?;
        s = session::hydrate(&base, &data)?;
        let dir = std::path::PathBuf::from(text(&s["sessionDir"]));
        for entry in list(&data["cacheManifest"]) {
            if let Ok(item) = session::cache_read(&dir, entry) {
                s["cache"][text(&entry["key"])] = item;
            }
        }
    }
    if let Some(path) = file {
        reduce(
            &mut s,
            &json!({"type":"ADD_INPUT","source":{"kind":"file","path":path},"label":path}),
        );
        let cfg = search::detect(path);
        if cfg.is_object() {
            reduce(&mut s, &json!({"type":"ADD_STAGE","config":cfg}));
        }
    }
    if let Some(cmd) = pipeline {
        let args =
            shlex::split(cmd).ok_or_else(|| io::Error::other("unclosed quote in pipeline"))?;
        for segment in args.split(|s| s == "|") {
            let Some((op, args)) = segment.split_first() else {
                continue;
            };
            reduce(
                &mut s,
                &json!({"type":"ADD_STAGE","config":{"operationName":op,"args":args,"enabled":true}}),
            );
        }
    }
    ui::run(
        s,
        &base,
        key.is_none() && file.is_none() && pipeline.is_none(),
        key.is_none(),
    )
}
