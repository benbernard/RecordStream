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
    pub fn run(self, _args: &[String], out: &mut impl Write) -> io::Result<i32> {
        let mut input = io::stdin().lock();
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
                crate::value::write_row(out, &row)?;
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
                        eprintln!("malformed JSON from generator");
                        return Ok(29);
                    };
                    generated.insert(self.key.clone(), row.clone().into());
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
            if code != 0 {
                return Ok(code);
            }
        }
        Ok(0)
    }
}
