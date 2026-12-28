mod array;
mod bulk;
mod collate;
mod compat;
mod database;
mod delimited;
mod expr;
mod files;
mod flat;
mod generate;
mod graph;
mod groups;
mod help;
mod json;
mod logs;
mod ordered;
mod pcap;
mod pipeline;
mod pivot;
mod processes;
mod snippets;
mod sort;
mod stream;
mod text;
mod value;
mod xml;

use std::{
    env,
    io::{self, Write},
    path::Path,
};

fn run(mut args: Vec<String>) -> io::Result<i32> {
    let exe = args.remove(0);
    if let Some(name) = Path::new(&exe)
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("recs-"))
    {
        args.insert(0, name.into());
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
    if command == "--ts" {
        return compat::exec(compat::ts()?, flags);
    }
    if command == "--help-fast"
        || (command == "help" && flags == ["--fast"])
        || (matches!(command, "grep" | "eval" | "xform") && flags == ["--help-fast"])
    {
        print!("{}", include_str!("../fast.txt"));
        return Ok(0);
    }
    if let Some(code) = help::show(&args)? {
        return Ok(code);
    }
    if command == "todb"
        && matches!(
            flags.first().map(String::as_str).unwrap_or(""),
            "--help-keys" | "--help-keygroups"
        )
        && flags.len() == 1
    {
        return compat::exec(compat::ts()?, &args);
    }
    // These operations normally fail to load before parsing --help if an
    // optional data driver is absent. Load only their documentation instead.
    let (topic, flag) = if command == "help" && flags.len() == 1 {
        (flags[0].as_str(), "--help")
    } else {
        (command, flags.first().map(String::as_str).unwrap_or(""))
    };
    if flags.len() == 1
        && matches!(
            topic,
            "fromapache"
                | "fromatomfeed"
                | "fromdb"
                | "frommongo"
                | "fromps"
                | "fromtcpdump"
                | "fromxferlog"
                | "fromxml"
                | "todb"
                | "togdgraph"
        )
        && (flag == "--help"
            || (matches!(topic, "todb" | "togdgraph")
                && matches!(
                    flag,
                    "--help-all" | "--help-keyspecs" | "--help-keygroups" | "--help-keys"
                )))
    {
        let mut cmd = compat::perl()?;
        cmd.arg(compat::root()?.join("native/help.pl"))
            .arg(topic)
            .arg(flag);
        return compat::exec(cmd, &[]);
    }
    if matches!(
        (command, flag),
        ("generate", "--help-snippet") | ("assert", "--help-keyspecs")
    ) && flags.len() == 1
    {
        return compat::exec(compat::ts()?, &args);
    }
    let snippets = matches!(
        command,
        "grep" | "eval" | "xform" | "annotate" | "generate" | "assert"
    );
    let fast = snippets
        && (flags.first().is_some_and(|a| a == "--lang=fast")
            || (matches!(flags.first().map(String::as_str), Some("--lang" | "-l"))
                && flags.get(1).is_some_and(|a| a == "fast")));
    if !fast
        && (matches!(
            command,
            "expandjson"
                | "fromxls"
                | "parsedate"
                | "tochart"
                | "alias"
                | "explorer"
                | "--list"
                | "list"
                | "-V"
                | "install-manpages"
        ) || (command == "help"
            && matches!(
                flags.first().map(String::as_str),
                Some("expandjson" | "fromxls" | "parsedate" | "tochart")
            )))
    {
        return compat::exec(compat::ts()?, &args);
    }
    if fast
        || (env::var_os("RECS_SITELIB").is_none()
            && env::var_os("RECS_TRACE").is_none()
            && !env::var_os("HOME").is_some_and(|d| Path::new(&d).join(".recs/site").is_dir()))
    {
        let mut out = io::BufWriter::with_capacity(128 * 1024, io::stdout().lock());
        if !fast
            && snippets
            && flags
                .iter()
                .take_while(|a| a.as_str() != "--")
                .any(|s| s == "--lang" || s == "-l" || s.starts_with("--lang="))
        {
            if let Some(code) = snippets::run(&args, &mut out)? {
                out.flush()?;
                return Ok(code);
            }
        }
        if let Some(plan) = stream::Plan::parse(&args, fast) {
            let code = plan.run(&args, &mut out)?;
            out.flush()?;
            return Ok(code);
        }
        if !fast {
            let direct = match command {
                "chain" => Some(pipeline::chain(flags, &mut out)?),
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
                "frommongo" => compat::mongo(flags)?,
                "fromtcpdump" => pcap::run(flags, &mut out)?,
                "fromps" => processes::run(flags, &mut out)?,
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
            if let Some(plan) = database::Database::parse(&args) {
                let code = plan.run(&args, &mut out)?;
                out.flush()?;
                return Ok(code);
            }
            if let Some(plan) = array::Import::parse(&args) {
                let code = plan.run(&args, &mut out)?;
                out.flush()?;
                return Ok(code);
            }
            if let Some(op) = ordered::parse(&args) {
                let code = ordered::run(op, &args, &mut out)?;
                out.flush()?;
                return Ok(code);
            }
            if snippets {
                if let Some(code) = snippets::run(&args, &mut out)? {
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
            eprintln!("recs: invalid fast expression or options. See recs help --fast");
            return Ok(2);
        }
    }
    compat::exec(compat::text(&args)?, &args)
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
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => 141,
        Err(e) => {
            eprintln!("recs: {e}");
            1
        }
    };
    std::process::exit(status);
}
