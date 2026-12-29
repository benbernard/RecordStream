//! Native terminal pipeline builder.
mod cache;
mod command;
mod data;
mod display;
#[cfg(test)]
mod executor;
mod inspect;
mod jobs;
mod model;
mod search;
mod session;
#[cfg(test)]
pub mod test_api;
mod ui;
mod vim;

use model::{initial, list, now, reduce, text};
use serde_json::{json, Value as V};
use std::io::{self, Write};

const HELP: &str = "Usage: recs explorer [options] [inputfile]

Options:
  --session, -s <id|name>  Resume a saved session
  --pipeline, -p <cmd>   Start with an initial pipeline command
  --list                 List saved sessions
  --clean                Remove sessions older than 7 days
  --render OP [args]     Render tocsv, tohtml or toprettyprint in an export
  --match-json KEY JSON  Filter stdin by a literal field and JSON value
  --match-missing KEY    Filter stdin for records without that field

Supported file types: .csv, .tsv, .xml, .jsonl, .json, .ndjson";

pub fn age(m: &V) -> String {
    elapsed(&m["lastAccessedAt"])
}

fn elapsed(timestamp: &V) -> String {
    let age = now().saturating_sub(timestamp.as_i64().unwrap_or_default());
    match age {
        ..1000 => "just now".to_string(),
        1000..60000 => format!("{}s ago", age / 1000),
        60000..3600000 => format!("{}m ago", age / 60000),
        3600000..86400000 => format!("{}h ago", age / 3600000),
        _ => format!("{}d ago", age / 86400000),
    }
}

fn list_sessions(base: &std::path::Path) -> io::Result<()> {
    let sessions = session::sessions(base);
    let mut out = io::stdout().lock();
    if sessions.is_empty() {
        return writeln!(out, "No saved sessions.");
    }
    let safe = |v: &V| {
        text(v)
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
    };
    writeln!(out, "Saved sessions:\n")?;
    for m in sessions {
        let name = safe(&m["name"]);
        let label = if name.is_empty() {
            safe(&m["inputPaths"][0])
        } else {
            name
        };
        let plural = if m["stageCount"] == 1 { "" } else { "s" };
        writeln!(
            out,
            "  {}  {label}\n    {} stage{plural}, last used {}   {}\n",
            safe(&m["sessionId"]),
            m["stageCount"],
            age(&m),
            safe(&m["pipelineSummary"])
        )?;
    }
    Ok(())
}

pub fn input_action(path: &str) -> V {
    let file = session::absolute(path);
    let label = file.file_name().and_then(|n| n.to_str()).unwrap_or(path);
    json!({"type":"ADD_INPUT","source":{"kind":"file","path":file},"label":label})
}

pub fn run(args: &[String]) -> io::Result<i32> {
    if args.first().is_some_and(|arg| arg == "--render") {
        return command::render::run(&args[1..]);
    }
    if matches!(
        args.first().map(String::as_str),
        Some("--match-json" | "--match-missing")
    ) {
        let (field, value) = command::match_args(args)?;
        data::match_json(
            io::stdin().lock(),
            io::BufWriter::new(io::stdout().lock()),
            field,
            value.as_ref(),
        )?;
        return Ok(0);
    }
    let base = session::base()?;
    let mut options = args.iter().map(String::as_str);
    let (mut key, mut pipeline, mut file) = (None, None, None);
    let mut positional = false;
    let mut listing = false;
    let mut clean = false;
    while let Some(arg) = options.next() {
        let missing = || command::invalid(format!("{arg} needs a value"));
        match arg {
            _ if positional || !arg.starts_with('-') => {
                if file.replace(arg).is_some() {
                    return Err(command::invalid(
                        "Expected one input file. Add more in Explorer with i.",
                    ));
                }
            }
            "--" => positional = true,
            "--session" | "-s" => key = Some(options.next().ok_or_else(missing)?),
            "--pipeline" | "-p" => pipeline = Some(options.next().ok_or_else(missing)?),
            "--list" => listing = true,
            "--clean" => clean = true,
            "-h" | "--help" => {
                writeln!(io::stdout(), "{HELP}")?;
                return Ok(0);
            }
            _ if arg.starts_with("--session=") => key = Some(&arg[10..]),
            _ if arg.starts_with("--pipeline=") => pipeline = Some(&arg[11..]),
            _ => return Err(command::invalid(format!("Unknown Explorer option {arg}"))),
        }
    }
    if listing {
        list_sessions(&base)?;
        return Ok(0);
    }
    if clean {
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
    let (mut s, guard) = match key {
        Some(key) => {
            let (state, guard) = session::restore(&base, key)?;
            (state, Some(guard))
        }
        None => (initial(), None),
    };
    let mut stages = pipeline
        .map(command::parse)
        .transpose()?
        .unwrap_or_default();
    let mut source = file.map(String::from);
    if source.is_none() && key.is_none() {
        // Accept a pasted reader including its file, as well as a separate
        // CLI input. Keep flags and operands (including regexes) intact.
        if let Some(first) = stages
            .first_mut()
            .filter(|cfg| command::is_reader(cfg) && !command::independent(cfg))
        {
            if let Some(path) = list(&first["args"])
                .last()
                .and_then(V::as_str)
                .filter(|p| std::path::Path::new(p).is_file())
            {
                source = Some(path.to_owned());
                first["args"].as_array_mut().unwrap().pop();
            }
        }
    }
    if let Some(path) = &source {
        reduce(&mut s, &input_action(path));
        if model::path(&s).is_empty() && !stages.first().is_some_and(command::is_reader) {
            let cfg = search::detect(path);
            if cfg.is_object() {
                reduce(&mut s, &json!({"type":"ADD_STAGE","config":cfg}));
            }
        }
    }
    for cfg in stages {
        reduce(&mut s, &json!({"type":"ADD_STAGE","config":cfg}));
    }
    if key.is_none() {
        // The initial command is the baseline for undo, not a sequence of
        // phantom keypresses that can accidentally remove the only input.
        s["undoStack"] = json!([]);
    }
    // Appending a pipeline or choosing another input does not constitute
    // permission to run an uncached command from the saved session.
    let launch = if let Some(guard) = guard {
        ui::Launch::Resume(guard)
    } else if pipeline.is_none() {
        if let Some(file) = file {
            ui::Launch::File(session::matches(&base, file))
        } else {
            ui::Launch::Welcome
        }
    } else {
        ui::Launch::Fresh
    };
    ui::run(s, &base, launch)
}
