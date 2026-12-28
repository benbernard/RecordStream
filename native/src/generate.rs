//! The expression selects a generator program. Never replay inputs once a
//! child has been launched, since the generator can have side effects.
use crate::{
    expr::{key, scalar, Expr},
    stream::decode,
};
use std::{
    io::{self, BufRead, BufReader, Write},
    process::{Command, Stdio},
};

pub struct Generator {
    expr: Expr,
    key: String,
    passthrough: bool,
}
impl Generator {
    pub fn parse(args: &[String]) -> Option<Self> {
        let (mut dest, mut passthrough, mut expression) = ("_chain", false, None);
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--passthrough" => passthrough = true,
                "--keychain" => dest = it.next()?,
                "-e" if expression.is_none() => expression = it.next(),
                s if !s.starts_with('-') && expression.is_none() => expression = Some(a),
                _ => return None,
            }
        }
        if !key(dest) {
            return None;
        }
        let expr = Expr::parse(expression?, false)?;
        Some(Self {
            expr,
            key: dest.into(),
            passthrough,
        })
    }
    pub fn run(self, out: &mut impl Write) -> io::Result<i32> {
        for line in io::stdin().lock().split(10) {
            let mut row = decode(&line?, false)
                .ok_or_else(|| io::Error::other("invalid generator input JSON"))?;
            if self.passthrough {
                serde_json::to_writer(&mut *out, &row)?;
                out.write_all(b"\n")?;
            }
            let cmd = self
                .expr
                .run(&mut row)
                .as_ref()
                .and_then(scalar)
                .ok_or_else(|| io::Error::other("invalid generator command"))?;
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
            let mut child = shell
                .arg(cmd)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .spawn()?;
            let result = (|| -> io::Result<()> {
                for line in BufReader::new(child.stdout.take().unwrap()).split(10) {
                    let mut generated = decode(&line?, false)
                        .ok_or_else(|| io::Error::other("invalid generator output JSON"))?;
                    generated.insert(self.key.clone(), row.clone().into());
                    serde_json::to_writer(&mut *out, &generated)?;
                    out.write_all(b"\n")?;
                }
                Ok(())
            })();
            if result.is_err() {
                let _ = child.kill();
            }
            child.wait()?;
            result?;
        }
        Ok(0)
    }
}
