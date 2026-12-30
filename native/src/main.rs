mod aliases;
mod arguments;
mod asofjoin;
mod array;
mod bulk;
mod chart;
mod collate;
mod columnar;
mod database;
mod dates;
mod delimited;
mod dedup;
mod domain;
mod explorer;
mod expr;
mod extensions;
mod files;
mod fixed;
mod flat;
mod fromarchive;
mod generate;
mod graph;
mod groups;
#[cfg(target_os = "linux")]
mod handoff;
mod help;
mod ipc;
mod jobs;
mod json;
mod logs;
mod mongo;
mod ordered;
mod parallel;
mod parquet_io;
mod pcap;
mod pipeline;
mod pivot;
mod processes;
mod raster;
mod shards;
mod snippets;
mod sort;
mod stream;
mod text;
mod tofiles;
mod toindex;
mod ts_help;
mod update;
mod validate;
mod value;
mod xml;

use std::{
    env,
    io::{self, Write},
    path::Path,
};

const STDOUT_BUFFER: usize = 128 * 1024;

fn run(mut args: Vec<String>) -> io::Result<i32> {
    let exe = args.remove(0);
    if let Some(name) = Path::new(&exe)
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("recs-"))
    {
        args.insert(0, name.into());
    }
    if args
        .first()
        .is_some_and(|a| a == "--" || a.starts_with('/') || a.starts_with("./"))
    {
        return snippets::script(&args[usize::from(args[0] == "--")..]);
    }
    let ts = args.first().is_some_and(|s| s == "--ts");
    let _ = groups::TYPESCRIPT.set(ts);
    if ts {
        args.remove(0);
        if let Some(status) = update::compatibility(&mut args) {
            return Ok(status);
        }
        if args.first().is_some_and(|s| s == "alias") {
            return aliases::run(&args[1..]);
        }
        aliases::expand(&mut args);
    }
    // The thread limit is the same switch on every command. Take it out
    // before any command parser sees its own options.
    if let Err(message) = jobs::extract(&mut args, ts) {
        eprintln!("{message}");
        return Ok(2);
    }
    // Binary framing belongs at the shell boundary, before record dispatch.
    let cli = args.as_slice();
    let (name, flags) = match cli {
        [help, name] if help == "help" => (name.as_str(), &["--help".to_owned()][..]),
        [name, flags @ ..] => (name.as_str(), flags),
        _ => ("", &[][..]),
    };
    if matches!(name, "toarrow" | "fromarrow") {
        if flags
            .iter()
            .take_while(|a| a.as_str() != "--")
            .any(|a| matches!(a.as_str(), "--help" | "-h"))
        {
            columnar::help(include_str!("../../docs/native/arrow.md"), name)?;
        } else {
            ipc::run(name == "toarrow", flags).map_err(columnar::io_error)?;
        }
        return Ok(0);
    }
    if matches!(name, "toparquet" | "fromparquet") {
        if flags
            .iter()
            .take_while(|a| a.as_str() != "--")
            .any(|a| matches!(a.as_str(), "--help" | "-h"))
        {
            columnar::help(include_str!("../../docs/native/parquet.md"), name)?;
        } else {
            parquet_io::run(name == "toparquet", flags).map_err(columnar::io_error)?;
        }
        return Ok(0);
    }
    if ts {
        if args.first().is_some_and(|s| s == "explorer") {
            return explorer::run(&args[1..]);
        }
        if let Some(code) = help::typescript(&args)? {
            return Ok(code);
        }
        if args.first().is_some_and(|s| s != "chain") && args.iter().any(|s| s == "|") {
            args.insert(0, "chain".into());
        }
        if let Some(name) = args.first() {
            if name == "help" && args.len() > 1 {
                eprintln!("Unknown command: {}", args[1]);
                return Ok(1);
            }
            if !name.starts_with('-')
                && !include_str!("../options.tsv")
                    .lines()
                    .any(|s| s.split('\t').next() == Some(name))
                && !matches!(
                    name.as_str(),
                    "expandjson" | "fromxls" | "parsedate" | "tochart" | "help"
                )
            {
                if let Some(path) = snippets::plugin_path(name) {
                    let mut out = io::BufWriter::new(io::stdout().lock());
                    let code = snippets::Runner::plugin(path, &args[1..])?.run(&mut out)?;
                    out.flush()?;
                    return Ok(code);
                }
                eprintln!("Unknown command: {name}");
                return Ok(1);
            }
        }
        if args.first().is_some_and(|s| {
            matches!(
                s.as_str(),
                "eval"
                    | "grep"
                    | "xform"
                    | "assert"
                    | "annotate"
                    | "generate"
                    | "substream"
                    | "join"
                    | "collate"
            )
        }) && !args
            .iter()
            .any(|s| s == "--lang" || s.starts_with("--lang=") || s == "-l" || s == "--shell")
        {
            args.splice(1..1, ["--lang".to_owned(), "js".to_owned()]);
        }
        // The command multiplex runs for each group is a TypeScript
        // command as well, so its snippet is JavaScript.
        if args.first().is_some_and(|s| s == "multiplex") {
            if let Some(child) = args.iter().position(|s| s == "--").map(|at| at + 1) {
                if args.get(child).is_some_and(|s| {
                    matches!(
                        s.as_str(),
                        "eval"
                            | "grep"
                            | "xform"
                            | "assert"
                            | "annotate"
                            | "generate"
                            | "substream"
                            | "join"
                            | "collate"
                    )
                }) && !args[child..]
                    .iter()
                    .any(|s| s == "--lang" || s.starts_with("--lang=") || s == "-l")
                {
                    args.splice(
                        child + 1..child + 1,
                        ["--lang".to_owned(), "js".to_owned()],
                    );
                }
            }
        }
    }
    if !ts {
        arguments::hoist_help(&mut args);
        arguments::normalize(&mut args);
    }
    let Some(command) = args.first().map(String::as_str) else {
        io::stderr().write_all(include_bytes!("../usage.txt"))?;
        return Ok(2);
    };
    if matches!(command, "--help" | "-h") {
        io::stdout().write_all(include_bytes!("../usage.txt"))?;
        return Ok(0);
    }
    let flags = &args[1..];
    if command == "explorer" {
        return explorer::run(flags);
    }
    if (command == "help" && flags == ["--sqlite"])
        || (matches!(command, "todb" | "fromdb") && flags == ["--help-sqlite"])
    {
        io::stdout().write_all(include_bytes!("../sqlite.txt"))?;
        return Ok(0);
    }
    if command == "--help-fast"
        || (command == "help" && flags == ["--fast"])
        || (matches!(command, "grep" | "eval" | "xform") && flags == ["--help-fast"])
    {
        io::stdout().write_all(include_bytes!("../fast.txt"))?;
        return Ok(0);
    }
    if let Some(code) = help::show(&args)? {
        return Ok(code);
    }
    if ts && command == "fromdb" {
        if !flags
            .iter()
            .any(|s| matches!(s.split('=').next(), Some("--table" | "--sql")))
        {
            eprintln!("Must define --table or --sql");
            return Ok(1);
        }
        if !flags.iter().any(|s| {
            matches!(
                s.split('=').next(),
                Some("--dbfile" | "--type" | "--sqlite")
            ) || s.ends_with(".db")
        }) {
            eprintln!("--dbfile is required");
            return Ok(1);
        }
    }
    if !ts && command == "multiplex" {
        if let Some(code) = arguments::multiplex_error(flags) {
            return Ok(code);
        }
    }
    if !ts
        && command == "multiplex"
        && flags
            .iter()
            .find(|s| s.starts_with("recs-"))
            .is_some_and(|s| {
                matches!(
                    s.as_str(),
                    "recs-fromcsv"
                        | "recs-fromxml"
                        | "recs-fromps"
                        | "recs-fromjsonarray"
                        | "recs-fromdb"
                        | "recs-frommongo"
                        | "recs-fromtcpdump"
                        | "recs-fromatomfeed"
                )
            })
    {
        eprintln!("Multiplex operation must want input.");
        return Ok(255);
    }
    if !ts {
        if let Some(code) = arguments::registry_error(command, flags)? {
            return Ok(code);
        }
    } else if command == "collate" {
        for option in flags.windows(2) {
            if !matches!(option[0].as_str(), "-a" | "--aggregator" | "--a") {
                continue;
            }
            let mut args = option[1].split(',');
            let Some(name @ ("ct" | "count")) = args.next().and_then(|a| a.rsplit('=').next())
            else {
                continue;
            };
            let count = args.count();
            if count == 0 {
                continue;
            }
            let usage = "Usage: count\n   Counts number of (non-unique) records.";
            if ts {
                eprintln!("Wrong number of arguments for aggregator {name}: expected 0, got {count}\n{usage}");
            } else {
                writeln!(io::stdout(), "{usage}")?;
            }
            return Ok(1);
        }
    }
    let snippets = matches!(
        command,
        "grep" | "eval" | "xform" | "annotate" | "generate" | "assert"
    );
    if command != "chain" && env::var_os("RECS_TRACE_HANDOFF").is_some() {
        let _ = io::stderr().write_all(
            format!(
                "recs-handoff pid={} command={command} default=stdio\n",
                std::process::id()
            )
            .as_bytes(),
        );
    }
    let fast = snippets && arguments::fast_options(flags).is_some();
    {
        let mut out = io::BufWriter::with_capacity(STDOUT_BUFFER, io::stdout().lock());
        if ts && command == "frommultire" {
            if let Some(op) = text::multi(flags, true) {
                return ordered::run(op, &args, &mut out);
            }
        }
        if !fast
            && snippets
            && flags
                .iter()
                .take_while(|a| a.as_str() != "--")
                .any(|s| s == "--lang" || s == "-l" || s.starts_with("--lang="))
        {
            if let Some(code) = snippets::run(&args, &mut out, ts)? {
                out.flush()?;
                return Ok(code);
            }
        }
        if let Some(mut plan) = stream::Plan::parse(&args, fast) {
            if command == "chain" && env::var_os("RECS_TRACE_HANDOFF").is_some() {
                eprintln!("recs-handoff=stream-plan");
            }
            plan.typescript = ts;
            #[cfg(target_os = "linux")]
            if let Some(code) = plan.pipe(&args, &mut out)? {
                out.flush()?;
                return Ok(code);
            }
            // The ordered binding pass of a fused chain must share
            // successful lookups in exactly the same way as general stages.
            let code = if command == "chain" {
                expr::in_chain(ts, || plan.run(&args, &mut out))?
            } else {
                plan.run(&args, &mut out)?
            };
            out.flush()?;
            return Ok(code);
        }
        if !fast {
            let mut out = CommandOutput;
            let direct = match command {
                "tojsonl" => Some(shards::run(flags)?),
                "tofiles" => Some(tofiles::run(flags)?),
                "fromarchive" => Some(fromarchive::run(flags, &mut out)?),
                "toindex" => Some(toindex::run(flags)?),
                "tochart" => Some(chart::run(flags, &mut out)?),
                "fromxls" | "expandjson" | "parsedate" => {
                    Some(extensions::run(command, flags, &mut out)?)
                }
                "chain" => Some(pipeline::chain(flags, &mut out, ts)?),
                "fromcsv" | "fromsplit" => files::delimited(&args, &mut out)?,
                "eval" | "grep" | "xform" => files::run(&args, &mut out)?,
                "generate" => match generate::Generator::parse(flags) {
                    Some(plan) => Some(plan.run(&args, &mut out)?),
                    None => None,
                },
                "tognuplot" | "togdgraph" => match graph::Graph::parse(command, flags) {
                    Some(plan) => Some(plan.run(&args, &mut out)?),
                    None => None,
                },
                "frommongo" => match mongo::Query::parse(flags) {
                    Some(query) => Some(query.run(&mut out)?),
                    None => None,
                },
                "fromtcpdump" => pcap::run(flags, &mut out, ts)?,
                "fromps" => processes::run(flags, &mut out, ts)?,
                _ => None,
            };
            if let Some(code) = direct {
                out.flush()?;
                return Ok(code);
            }
            if let Some(plan) = xml::Xml::parse(&args) {
                let code = plan.run(&args, &mut out)?;
                out.flush()?;
                return Ok(code);
            }
            if let Some(plan) = database::Database::parse(&args, ts) {
                let code = plan.run(&args, &mut out)?;
                out.flush()?;
                return Ok(code);
            }
            if let Some(plan) = array::Import::parse(&args) {
                let code = plan.run(&args, &mut out)?;
                out.flush()?;
                return Ok(code);
            }
            if let Some(code) = files::operations(&args, &mut out)? {
                out.flush()?;
                return Ok(code);
            }
            if let Some(op) = ordered::parse(&args) {
                let code = ordered::run(op, &args, &mut out)?;
                out.flush()?;
                return Ok(code);
            }
            if snippets {
                if let Some(code) = snippets::run(&args, &mut out, ts)? {
                    out.flush()?;
                    return Ok(code);
                }
            }
            if let Some(plan) = bulk::Bulk::parse(&args) {
                let code = plan.run(&args, &mut out)?;
                out.flush()?;
                return Ok(code);
            }
        }
        if fast {
            if let Some(op) = ordered::parse(&args) {
                let status = ordered::run(op, &args, &mut out)?;
                out.flush()?;
                return Ok(status);
            }
            eprintln!("recs: invalid fast expression or options. See recs help --fast");
            return Ok(2);
        }
    }
    if let Some(code) = help::show(&[command.to_owned(), "--help".into()])? {
        if let Some(message) = (!ts)
            .then(|| arguments::usage_error(command, flags))
            .flatten()
        {
            eprintln!("{message}");
        } else {
            eprintln!("recs: invalid arguments for {command}");
        }
        return Ok(code.max(1));
    }
    eprintln!("recs: '{command}' is not a recs command.\n\nUse `recs --list-commands` to see known commands.");
    Ok(1)
}

// A snippet can print directly to STDOUT while a chain or a grouping
// operation is writing records to an intermediate stream. Both the final
// records and those direct writes must share one ordered buffer. Only the
// coordinator thread runs interpreter callbacks.
thread_local! {
    static COMMAND_OUTPUT: std::cell::RefCell<io::BufWriter<io::Stdout>> =
        std::cell::RefCell::new(io::BufWriter::with_capacity(128 * 1024, io::stdout()));
}
struct CommandOutput;
impl Write for CommandOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        COMMAND_OUTPUT.with_borrow_mut(|out| out.write(bytes))
    }
    fn flush(&mut self) -> io::Result<()> {
        COMMAND_OUTPUT.with_borrow_mut(Write::flush)
    }
}
impl Drop for CommandOutput {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}
fn direct_print(text: &[u8]) -> io::Result<()> {
    if let Some(res) = pipeline::side_output(text) {
        return res;
    }
    COMMAND_OUTPUT.with_borrow_mut(|out| out.write_all(text))
}

// A stage may already have emitted its diagnostic. Carry its exit status
// through nested I/O adapters without printing a second generic message.
#[derive(Debug)]
struct Exit(i32);
impl std::fmt::Display for Exit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "command exited with status {}", self.0)
    }
}
impl std::error::Error for Exit {}
fn status_error(code: i32) -> io::Error {
    io::Error::other(Exit(code))
}
fn exit_code(err: &io::Error) -> Option<i32> {
    err.get_ref()?.downcast_ref::<Exit>().map(|s| s.0)
}

// Keep the originating reader's status when a key error propagates past
// the end of the named input scope, even across nested pipeline stages.
#[derive(Debug)]
struct KeyError(i32, String);
impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}
impl std::error::Error for KeyError {}
fn key_error(message: impl Into<String>) -> io::Error {
    io::Error::other(KeyError(json::record_error(), message.into()))
}

fn main() {
    if env::var_os("RECS_TRACE_BACKEND").is_some() {
        eprintln!("recs-backend=rust");
    }
    let args = env::args_os()
        .map(|s| {
            s.into_string()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "arguments must be UTF-8"))
        })
        .collect::<io::Result<_>>();
    let status = match args.and_then(run) {
        Ok(n) => n,
        Err(e) if exit_code(&e).is_some() => exit_code(&e).unwrap(),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {
            // Restore shell *and* waitpid semantics after unwinding the
            // pipeline and reaping any interpreter children.
            #[cfg(unix)]
            unsafe {
                // SAFETY: SIG_DFL is a valid disposition for SIGPIPE. The
                // process is exiting and no handler references Rust state.
                libc::signal(libc::SIGPIPE, libc::SIG_DFL);
                libc::raise(libc::SIGPIPE);
            }
            141
        }
        Err(e) => {
            let message = e.to_string();
            if let Some(key) = e.get_ref().and_then(|e| e.downcast_ref::<KeyError>()) {
                eprintln!("{key}");
                key.0
            } else if [
                "Can't use an undefined value as an ARRAY reference",
                "Not an ARRAY reference",
                "Not a HASH reference",
                "Can't use string (",
                "Cannot select non-numeric index",
                "Illegal division by zero",
            ]
            .iter()
            .any(|prefix| message.starts_with(prefix))
            {
                eprintln!("{e}");
                255
            } else {
                eprintln!("recs: {e}");
                1
            }
        }
    };
    std::process::exit(snippets::end_status().unwrap_or(status));
}

#[test]
fn upstream_api() {
    use serde_json::json;
    if env::var_os("RECS_TEST_QUERY").is_none() {
        return;
    }
    let q: serde_json::Value = serde_json::from_reader(io::stdin()).unwrap();
    let method = q["method"].as_str().unwrap();
    let value = match method {
        "docToHelpText" | "loadAllDocs" | "loadDocForCommand" => ts_help::api(method, &q["params"]),
        name if name.starts_with("explorer.") => {
            explorer::test_api::query(&name[9..], &q["params"])
        }
        "loadPlugins" => snippets::discover().unwrap(),
        "sdkSession" => snippets::test_session(&q["params"]),
        name if name.starts_with("update.") => update::api(&name[7..], &q["params"]),
        _ => aliases::api(method, &q["params"]),
    };
    println!("RECS_TEST_RESULT={}", json!(value));
}
