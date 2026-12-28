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
    let mut cmd = Command::new("perl");
    // Request the canonical serializer used by the Perl test harness.
    cmd.env("HARNESS_ACTIVE", "1")
        .arg(root()?.join("perl/recs"));
    Ok(cmd)
}

pub fn ts() -> io::Result<Command> {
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
    let mut child = perl()?.args(args).stdin(Stdio::piped()).spawn()?;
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
