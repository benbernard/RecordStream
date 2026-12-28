//! Launch the original CLIs with argv and stdio intact. Do not resolve a
//! companion relative to the caller's working directory or invoke a shell.
use std::{
    env,
    io::{self, Read},
    path::PathBuf,
    process::{Command, Stdio},
};

pub fn root() -> io::Result<PathBuf> {
    let exe = env::current_exe()?;
    let dir = exe.parent().unwrap();
    let installed = dir.join("recs-runtime");
    if installed.is_dir() {
        return Ok(installed);
    }
    // Native builds live in <checkout>/native/target/{debug,release}.
    if dir
        .parent()
        .and_then(|p| p.file_name())
        .is_some_and(|p| p == "target")
        && dir
            .ancestors()
            .nth(2)
            .and_then(|p| p.file_name())
            .is_some_and(|p| p == "native")
    {
        return Ok(dir.ancestors().nth(3).unwrap().into());
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "missing recs-runtime directory beside recs",
    ))
}

pub fn perl() -> io::Result<Command> {
    if env::var_os("RECS_TRACE_BACKEND").is_some() {
        eprintln!("recs-backend=perl");
    }
    let mut cmd = Command::new("perl");
    // Request the canonical serializer used by the Perl test harness.
    cmd.env("HARNESS_ACTIVE", "1")
        .arg(
            match env::args_os().nth(1).as_deref().and_then(|s| s.to_str()) {
                Some("togdgraph" | "fromtcpdump") => "-C0",
                // XML parsers consume the original encoding declaration.
                Some("fromxml" | "fromatomfeed") => "-COE",
                _ => "-CSDA",
            },
        )
        .arg(root()?.join("perl/recs"));
    Ok(cmd)
}

pub fn text(args: &[String]) -> io::Result<Command> {
    let mut cmd = perl()?;
    if args.first().is_some_and(|s| {
        matches!(
            s.as_str(),
            "annotate"
                | "assert"
                | "chain"
                | "collate"
                | "decollate"
                | "delta"
                | "eval"
                | "flatten"
                | "fromcsv"
                | "fromjsonarray"
                | "fromkv"
                | "frommultire"
                | "fromre"
                | "fromsplit"
                | "generate"
                | "grep"
                | "join"
                | "multiplex"
                | "normalizetime"
                | "sort"
                | "stream2table"
                | "substream"
                | "tocsv"
                | "tohtml"
                | "tojsonarray"
                | "topn"
                | "toprettyprint"
                | "toptable"
                | "totable"
                | "xform"
        )
    }) && !args.iter().any(|s| s.starts_with("--help"))
    {
        cmd.arg(root()?.join("native/unicode.pl"));
    }
    Ok(cmd)
}

pub fn ts() -> io::Result<Command> {
    if env::var_os("RECS_TRACE_BACKEND").is_some() {
        eprintln!("recs-backend=ts");
    }
    let root = root()?;
    let mut cmd = Command::new(root.join(if cfg!(windows) {
        "bin/recs.exe"
    } else {
        "bin/recs"
    }));
    cmd.env("RECS_RUNTIME", root);
    Ok(cmd)
}

pub fn exec(mut cmd: Command, args: &[String]) -> io::Result<i32> {
    cmd.args(args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(cmd.exec())
    }
    #[cfg(not(unix))]
    {
        Ok(cmd.status()?.code().unwrap_or(1))
    }
}

pub fn replay(args: &[String], mut input: impl Read) -> io::Result<i32> {
    let mut child = text(args)?.args(args).stdin(Stdio::piped()).spawn()?;
    let mut pipe = child.stdin.take().unwrap();
    let result = io::copy(&mut input, &mut pipe);
    drop(pipe);
    let status = child.wait()?;
    if let Err(e) = result {
        if e.kind() != io::ErrorKind::BrokenPipe {
            return Err(e);
        }
    }
    Ok(status.code().unwrap_or(1))
}

// Build the BSON driver separately to keep its dependency features isolated.
pub fn mongo(flags: &[String]) -> io::Result<Option<i32>> {
    let name = if cfg!(windows) {
        "recs-mongo.exe"
    } else {
        "recs-mongo"
    };
    let mut path = root()?.join("bin").join(name);
    if !path.is_file() {
        path = env::current_exe()?.with_file_name(name);
        if !path.is_file() {
            return Ok(None);
        }
    }
    if env::var_os("RECS_TRACE_BACKEND").is_some() {
        eprintln!("recs-backend=mongo");
    }
    match Command::new(path).args(flags).status()?.code() {
        Some(64) => Ok(None),
        code => Ok(Some(code.unwrap_or(1))),
    }
}
