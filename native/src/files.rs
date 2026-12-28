//! Fold simple, independent file invocations without starting an interpreter
//! per record. Preserve input file boundaries for header and filename options.
use crate::{
    expr::{key, truth, Expr},
    ordered::{json, resume, Flow, Operation},
    stream::{decode, Plan},
};
use std::{
    fs::File,
    io::{self, Write},
    path::Path,
};

fn annotate(name: &str, field: &str, cmd: &str, invert: bool, code: &str) -> Option<Operation> {
    let name = name.to_owned();
    let field = field.to_owned();
    let grep = cmd == "grep";
    let expr = Expr::parse(code, false)?;
    let mut emitted = false;
    Some(Box::new(move |data, out| {
        let Some(data) = data else {
            return Some(Flow::Exit(i32::from(grep && !emitted)));
        };
        let mut row = decode(data, false)?;
        let result = expr.run(&mut row)?;
        if !grep || truth(&result) != invert {
            // Perl annotates records at the output boundary, after snippets.
            row.insert(field.clone(), name.clone().into());
            json(out, &row)?;
            emitted = true;
        }
        Some(Flow::Next)
    }))
}

pub fn run(args: &[String], out: &mut impl Write) -> io::Result<Option<i32>> {
    let cmd = args[0].as_str();
    if !matches!(cmd, "grep" | "xform" | "eval") {
        return Ok(None);
    }
    let mut flags = &args[1..];
    let mut field = None;
    if matches!(
        flags.first().map(String::as_str),
        Some("--filename-key" | "--fk")
    ) && flags.len() >= 3
    {
        if !key(&flags[1]) || cmd == "eval" {
            return Ok(None);
        }
        field = Some(flags[1].as_str());
        flags = &flags[2..];
    }
    let invert = cmd == "grep" && flags.first().is_some_and(|f| f == "-v");
    if invert || flags.first().is_some_and(|f| f == "-e") {
        flags = &flags[1..];
    }
    let Some((code, names)) = flags.split_first() else {
        return Ok(None);
    };
    if (field.is_none() && names.len() < 2)
        || code.starts_with('-')
        || Expr::parse(code, false).is_none()
        || names
            .iter()
            .any(|n| n.starts_with('-') || !Path::new(n).is_file())
    {
        return Ok(None);
    }
    if names.is_empty() {
        let op = annotate("-", field.unwrap(), cmd, invert, code).unwrap();
        return resume(op, args, out, io::stdin()).map(Some);
    }
    let mut status = i32::from(cmd == "grep");
    for name in names {
        let mut single = args[..args.len() - names.len()].to_vec();
        single.push(name.clone());
        let result = if let Some(k) = field {
            let op = annotate(name, k, cmd, invert, code).unwrap();
            resume(op, &single, out, File::open(name)?)?
        } else {
            let Some(plan) = Plan::parse(&single, false) else {
                return Err(io::Error::other("input file changed during processing"));
            };
            plan.run(&single, out)?
        };
        if result > 1 {
            return Ok(Some(result));
        }
        if result == 0 {
            status = 0;
        }
    }
    Ok(Some(status))
}

pub fn delimited(args: &[String], out: &mut impl Write) -> io::Result<Option<i32>> {
    let mut options = vec![];
    let mut files = vec![];
    let mut key = None;
    let mut it = args[1..].iter();
    while let Some(s) = it.next() {
        match s.as_str() {
            "--filename-key" | "--fk" => key = it.next().cloned(),
            "--header" | "--strict" => options.push(s.clone()),
            "-f" | "--field" | "--keys" | "--key" | "-k" | "-d" | "--delim" | "--quote"
            | "--escape" => {
                options.push(s.clone());
                let Some(arg) = it.next() else {
                    return Ok(None);
                };
                options.push(arg.clone());
            }
            _ if s == "-" || !s.starts_with('-') => files.push(s.clone()),
            _ => return Ok(None),
        }
    }
    if files.is_empty() {
        if key.is_none() {
            return Ok(None);
        }
        files.push("-".into())
    }
    for path in files {
        let Some(mut parse) = crate::delimited::parse(&args[0], &options) else {
            return Ok(None);
        };
        let field = key.clone();
        let filename = path.clone();
        let op: Operation = Box::new(move |line, buf| {
            let result = parse(line, buf)?;
            if let Some(k) = &field {
                if !buf.is_empty() {
                    let mut r = decode(buf, false)?;
                    r.insert(k.clone(), filename.clone().into());
                    buf.clear();
                    json(buf, &r)?;
                }
            }
            Some(result)
        });
        let status = if path == "-" {
            resume(op, args, out, io::stdin())?
        } else {
            match File::open(&path) {
                Ok(f) => resume(op, args, out, f)?,
                Err(e) => {
                    eprintln!("Can't open {path}: {e}");
                    continue;
                }
            }
        };
        if status != 0 {
            return Ok(Some(status));
        }
    }
    Ok(Some(0))
}
