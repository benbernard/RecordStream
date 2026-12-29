//! The expression selects a generator program. Never replay inputs once a
//! child has been launched, since the generator can have side effects.
use crate::{
    expr::{key, scalar, Expr},
    json::driver,
};
use std::{
    io::{self, BufRead, BufReader, Write},
    process::{Command, Stdio},
};

enum Program {
    Expression(Expr),
    Template(String, regex::Regex),
}
pub struct Generator {
    expr: Program,
    key: String,
    passthrough: bool,
    filename: Option<String>,
}
impl Generator {
    pub fn parse(args: &[String]) -> Option<Self> {
        let (mut dest, mut passthrough, mut expression) = ("_chain", false, None);
        let mut shell = false;
        let mut filename = None;
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--filename-key" | "--fk" => filename = Some(it.next()?.clone()),
                "--shell" => shell = true,
                "--passthrough" => passthrough = true,
                "--keychain" => dest = it.next()?,
                "-e" | "--expr" if expression.is_none() => expression = it.next(),
                s if !s.starts_with('-') && expression.is_none() => {
                    if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() && it.len() > 0
                    {
                        return None;
                    }
                    expression = Some(a);
                }
                _ => return None,
            }
        }
        if !key(dest) {
            return None;
        }
        let expr = if shell {
            Program::Template(
                expression?.to_owned(),
                regex::Regex::new(r"\{\{(.*?)\}\}").ok()?,
            )
        } else {
            Program::Expression(Expr::parse(expression?, false)?)
        };
        Some(Self {
            expr,
            key: dest.into(),
            passthrough,
            filename,
        })
    }
    pub fn run(self, _args: &[String], out: &mut impl Write) -> io::Result<i32> {
        let out = &mut crate::files::Output::new(out, self.filename.clone(), "-");
        let mut shared =
            crate::snippets::SharedInput::new(matches!(self.expr, Program::Expression(_)));
        let mut input = BufReader::new(shared.reader()?);
        let mut line = Vec::new();
        let mut first = true;
        loop {
            line.clear();
            if input.read_until(10, &mut line)? == 0 {
                break;
            }
            if first && line.starts_with(b"\xef\xbb\xbf") {
                line.drain(..3);
            }
            first = false;
            let Some(mut row) = driver(&line) else {
                out.flush()?;
                return Ok(crate::json::invalid(&line, false));
            };
            if self.passthrough {
                if let Some(key) = &self.filename {
                    crate::files::set_filename(&mut row, key, "-")
                        .ok_or_else(|| io::Error::other("invalid filename key"))?;
                }
                crate::value::write_row(out, &row)?;
                out.write_all(b"\n")?;
            }
            let (cmd, shell) = match &self.expr {
                Program::Expression(expr) => (
                    expr.run(&mut row)
                        .as_ref()
                        .and_then(scalar)
                        .ok_or_else(|| io::Error::other("invalid generator command"))?,
                    false,
                ),
                Program::Template(text, re) => (
                    re.replace_all(text, |m: &regex::Captures| {
                        crate::expr::lookup(&row, &format!("@{}", &m[1]))
                            .map(|v| v.text())
                            .unwrap_or_default()
                    })
                    .into_owned(),
                    true,
                ),
            };
            shared.sync(&mut input)?;
            let code = run_shell(&cmd, &self.key, &row, out, shell)?;
            if code != 0 {
                return Ok(code);
            }
        }
        Ok(0)
    }
}

pub fn generate(
    cmd: &str,
    key: &str,
    row: &crate::value::Row,
    out: &mut impl Write,
) -> io::Result<i32> {
    run_shell(cmd, key, row, out, false)
}
fn run_shell(
    cmd: &str,
    key: &str,
    row: &crate::value::Row,
    out: &mut impl Write,
    template: bool,
) -> io::Result<i32> {
    #[cfg(unix)]
    let mut shell = {
        let mut s = Command::new("/bin/sh");
        s.arg("-c");
        s
    };
    #[cfg(not(unix))]
    let mut shell = {
        let mut s = Command::new("cmd");
        s.args(["/D", "/C"]);
        s
    };
    if template {
        // A nonzero shell status discards its entire response. Spool large
        // responses to disk so this stays bounded without launching twice.
        use std::io::{Seek, SeekFrom};
        let mut output = tempfile::tempfile()?;
        let status = shell
            .arg(cmd)
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .status()?;
        if !status.success() {
            eprintln!(
                "generate: shell command exited with status {}",
                status.code().unwrap_or(1)
            );
            return Ok(0);
        }
        output.seek(SeekFrom::Start(0))?;
        for line in BufReader::new(output).split(b'\n') {
            let line = line?;
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            if simdutf8::basic::from_utf8(&line).is_err() {
                return Ok(crate::json::invalid(&line, false));
            }
            if let Some(mut generated) = driver(&line) {
                *crate::expr::path_mut(&mut generated, key)
                    .ok_or_else(|| io::Error::other("invalid chain key"))? = row.clone().into();
                crate::value::write_row(out, &generated)?;
                writeln!(out)?;
            } else {
                eprintln!(
                    "generate: failed to parse JSON from shell output: {}",
                    String::from_utf8_lossy(&line)
                );
            }
        }
        return Ok(0);
    }
    let mut child = shell
        .arg(cmd)
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .spawn()?;
    let result = (|| -> io::Result<i32> {
        let mut pipe = BufReader::new(child.stdout.take().unwrap());
        let mut data = vec![];
        let mut first = true;
        loop {
            data.clear();
            if pipe.read_until(10, &mut data)? == 0 {
                break;
            }
            if first && data.starts_with(b"\xef\xbb\xbf") {
                data.drain(..3);
            }
            first = false;
            let Some(mut generated) = driver(&data) else {
                out.flush()?;
                if simdutf8::basic::from_utf8(&data).is_err() {
                    return Ok(crate::json::invalid(&data, false));
                }
                eprintln!("malformed JSON from generator");
                return Ok(29);
            };
            let resolved = crate::groups::canonical_key(key);
            let fuzzy = resolved
                .strip_prefix('@')
                .map(|s| crate::expr::fuzzy(&generated, s));
            let Some(slot) =
                crate::expr::path_mut(&mut generated, fuzzy.as_deref().unwrap_or(resolved))
            else {
                eprintln!("Cannot assign generated keychain {key}");
                return Ok(255);
            };
            *slot = row.clone().into();
            crate::value::write_row(out, &generated)?;
            out.write_all(b"\n")?;
        }
        Ok(0)
    })();
    if !matches!(result, Ok(0)) {
        let _ = child.kill();
    }
    child.wait()?;
    let code = result?;
    Ok(code)
}
