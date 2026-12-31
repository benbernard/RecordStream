//! Fold simple, independent file invocations without starting an interpreter
//! per record. Preserve input file boundaries for header and filename options.
use crate::{
    expr::{truth, Expr},
    ordered::{json, resume, Flow, Operation},
    stream::{decode, Plan},
};
use std::{
    fs::File,
    io::{self, Write},
    path::Path,
};

/// Named pipes, process substitutions and /dev/stdin are readable inputs.
/// Only the parallel file reader requires random access to a regular file.
pub fn is_input(path: &str) -> bool {
    Path::new(path).metadata().is_ok_and(|meta| !meta.is_dir())
}

thread_local! {
    static CURRENT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The file a native snippet is reading, for a message that names it.
pub fn current() -> String {
    CURRENT.with_borrow(|name| name.clone().unwrap_or_else(|| "-".into()))
}

/// An input that the fast single-file readers may open. The general
/// readers warn about any other name and continue with the next file.
pub fn can_read(path: &str) -> bool {
    is_input(path) && readable(path)
}

/// Check permission without opening the path. Opening a named pipe to
/// probe it would take its writer's only reader away.
#[cfg(unix)]
fn readable(path: &str) -> bool {
    std::ffi::CString::new(path).is_ok_and(|c| unsafe { libc::access(c.as_ptr(), libc::R_OK) } == 0)
}

#[cfg(not(unix))]
fn readable(_path: &str) -> bool {
    true
}

/// The reason a named input was skipped, in the words of the warning
/// that the general readers print for a failed open.
static UNREADABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Report an input that cannot be read. The command goes on with its
/// other inputs, as cat does, and then ends with status 1.
pub(crate) fn cannot_open(path: &str, reason: impl std::fmt::Display) {
    if path.starts_with('-') {
        // Options come first. A word after the first operand, or an
        // option the command does not have, is taken as a file name.
        eprintln!("Can't open {path}: {reason}. An option must be one the command has and come before its operands");
    } else {
        eprintln!("Can't open {path}: {reason}");
    }
    UNREADABLE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// A source that is not a file, such as a URL, could not be read and
/// has been reported.
pub(crate) fn source_failed() {
    UNREADABLE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether an input named on the command line could not be read.
pub fn unreadable_input() -> bool {
    UNREADABLE.load(std::sync::atomic::Ordering::Relaxed)
}

const DIRECTORY: &str = "Is a directory";

fn skipped(path: &str) -> String {
    match File::open(path) {
        Err(e) => e.to_string(),
        Ok(_) => "No such file or directory".into(),
    }
}

/// Output metadata uses the same field syntax as record assignments.
pub(crate) fn set_filename(row: &mut crate::value::Row, key: &str, name: &str) -> Option<()> {
    let resolved = key.strip_prefix('@').map(|k| crate::expr::fuzzy(row, k));
    *crate::expr::path_mut(row, resolved.as_deref().unwrap_or(key))? = name.into();
    Some(())
}

fn annotate(
    name: &str,
    field: &str,
    cmd: &str,
    invert: bool,
    expr: std::rc::Rc<Expr>,
) -> Option<Operation> {
    let name = name.to_owned();
    let field = field.to_owned();
    let grep = cmd == "grep";

    let mut emitted = false;
    Some(Box::new(move |data, out| {
        let Some(data) = data else {
            return Some(Flow::Exit(i32::from(grep && !emitted)));
        };
        let mut row = decode(data, false)?;
        let result = expr.run(&mut row)?;
        if !grep || truth(&result) != invert {
            // Perl annotates records at the output boundary, after snippets.
            set_filename(&mut row, &field, &name)?;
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
        if cmd == "eval" {
            return Ok(None);
        }
        field = Some(flags[1].as_str());
        flags = &flags[2..];
    }
    let invert = cmd == "grep" && flags.first().is_some_and(|f| f == "-v");
    let explicit = flags.first().is_some_and(|f| f == "-e");
    if invert || explicit {
        flags = &flags[1..];
    }
    let Some((code, names)) = flags.split_first() else {
        return Ok(None);
    };
    if (field.is_none() && names.is_empty())
        || code.starts_with('-')
        || Expr::parse(code, false).is_none()
        || ((explicit || crate::groups::TYPESCRIPT.get().copied().unwrap_or_default())
            && names.iter().any(|n| n.starts_with('-') && n != "-"))
    {
        return Ok(None);
    }
    let expr = std::rc::Rc::new(Expr::parse(code, false).unwrap());
    if names.is_empty() {
        let op = annotate("-", field.unwrap(), cmd, invert, expr).unwrap();
        return resume(op, args, out, io::stdin()).map(Some);
    }
    let mut status = i32::from(cmd == "grep");
    // A list of filenames is one logical input for keyspec binding.
    let mut plan = Plan::parse(&args[..args.len() - names.len()], false);
    for name in names {
        let mut single = args[..args.len() - names.len()].to_vec();
        CURRENT.set(Some(name.clone()));
        if name != "-" {
            if Path::new(name).is_dir() {
                cannot_open(name, DIRECTORY);
                continue;
            }
            if !can_read(name) {
                // Report it and read the remaining files.
                cannot_open(name, skipped(name));
                continue;
            }
            single.push(name.clone());
        }
        let result = if let Some(k) = field {
            let op = annotate(name, k, cmd, invert, expr.clone()).unwrap();
            if name == "-" {
                resume(op, &single, out, io::stdin())?
            } else {
                resume(op, &single, out, File::open(name)?)?
            }
        } else {
            let Some(plan) = plan.as_mut() else {
                return Err(io::Error::other("input file changed during processing"));
            };
            plan.file = (name != "-").then(|| name.clone());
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

pub(crate) struct Delimited {
    pub options: Vec<String>,
    pub files: Vec<String>,
    pub key: Option<String>,
}

pub(crate) fn delimited_args(args: &[String]) -> Option<Delimited> {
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
                let Some(arg) = it.next() else {
                    // Getopt::Long leaves a valueless option in ARGV.
                    if args[0] == "fromcsv"
                        && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
                    {
                        files.push(s.clone());
                        break;
                    }
                    return None;
                };
                options.push(s.clone());
                options.push(arg.clone());
            }
            _ if s == "-"
                || !s.starts_with('-')
                || (args[0] == "fromcsv"
                    && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()) =>
            {
                files.push(s.clone());
                if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                    files.extend(it.cloned());
                    break;
                }
            }
            _ => return None,
        }
    }
    Some(Delimited {
        options,
        files,
        key,
    })
}

pub fn delimited(args: &[String], out: &mut impl Write) -> io::Result<Option<i32>> {
    let Some(Delimited {
        options,
        mut files,
        key,
    }) = delimited_args(args)
    else {
        return Ok(None);
    };
    let stdin = files.is_empty();
    if stdin {
        if key.is_none() {
            return Ok(None);
        }
        files.push("-".into())
    }
    // Perl fromsplit reads all files through one operation. The first
    // nonempty file supplies the sole header. fromcsv opens a new parser
    // for each file, including a fresh header and quote state.
    let shared =
        args[0] == "fromsplit" && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default();
    let mut parser = None;
    for path in files {
        if !shared || parser.is_none() {
            parser = crate::delimited::parse(&args[0], &options);
        }
        let Some(parse) = parser.as_mut() else {
            return Ok(None);
        };
        let field = key.clone();
        let filename = if stdin && args[0] == "fromcsv" {
            "NONE".into()
        } else {
            path.clone()
        };
        let op = |line: Option<&[u8]>, buf: &mut crate::ordered::Port| {
            let result = parse(line, buf)?;
            if let Some(k) = &field {
                if !buf.is_empty() {
                    let mut r = decode(buf, false)?;
                    set_filename(&mut r, k, &filename)?;
                    buf.clear();
                    json(buf, &r)?;
                }
            }
            Some(result)
        };
        let status = if path == "-" && (stdin || args[0] != "fromcsv") {
            resume(op, args, out, io::stdin())?
        } else {
            match File::open(&path) {
                Ok(f) if f.metadata().is_ok_and(|m| m.is_dir()) => {
                    cannot_open(&path, DIRECTORY);
                    continue;
                }
                Ok(f) => crate::ordered::resume_named(op, args, out, f, &filename)?,
                Err(e) => {
                    if args[0] == "fromcsv" {
                        eprintln!("Could not open file: {e}");
                        return Ok(Some(2));
                    }
                    cannot_open(&path, e);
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

// Perl places the current input name on outgoing records. For a final
// aggregate or sorted stream this is the last file, not each row's origin.
pub(crate) struct Output<'a, W> {
    dest: &'a mut W,
    name: String,
    key: Option<String>,
    partial: Vec<u8>,
}
impl<'a, W: Write> Output<'a, W> {
    pub fn new(dest: &'a mut W, key: Option<String>, name: &str) -> Self {
        Self {
            dest,
            key,
            name: name.into(),
            partial: vec![],
        }
    }
}
impl<W: Write> Write for Output<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let Some(key) = &self.key else {
            return self.dest.write(bytes);
        };
        for piece in bytes.split_inclusive(|&b| b == 10) {
            self.partial.extend_from_slice(piece);
            if piece.last() == Some(&10) {
                let mut row = decode(&self.partial, false)
                    .ok_or_else(|| io::Error::other("invalid record output"))?;
                set_filename(&mut row, key, &self.name)
                    .ok_or_else(|| io::Error::other("invalid filename key"))?;
                crate::value::write_row(self.dest, &row)?;
                writeln!(self.dest)?;
                self.partial.clear();
            }
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.dest.flush()
    }
}

pub fn operations(args: &[String], out: &mut impl Write) -> io::Result<Option<i32>> {
    use std::io::{BufRead, BufReader};
    let Some((opts, mut paths, key)) = crate::arguments::sources(args) else {
        return Ok(None);
    };
    let records = !matches!(
        args[0].as_str(),
        "eval" | "tocsv" | "toprettyprint" | "tohtml" | "totable" | "tojsonarray"
    ) && (args[0] != "toptable"
        || opts.iter().any(|s| s == "--records" || s == "--recs"));
    let mut sink = Output {
        dest: out,
        name: "NONE".into(),
        key: key.filter(|_| records),
        partial: vec![],
    };
    // Keep the parallel block reader for the common single-file case.
    if sink.key.is_none() && paths.len() == 1 && paths[0] != "-" && can_read(&paths[0]) {
        if let Some(plan) = crate::bulk::Bulk::parse(&opts) {
            sink.name = paths[0].clone();
            let _source = crate::json::named_input(true);
            return plan.read_file(File::open(&paths[0])?, &mut sink).map(Some);
        }
    }
    // The predicates are compiled once but $filename changes at each
    // boundary, independently of whether --filename-key was requested.
    let current = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let mut op = if opts[0] == "substream" {
        crate::ordered::substream(&opts[1..], current.clone())
    } else {
        crate::ordered::parse(&opts)
    };
    let mut bulk = if op.is_none() {
        crate::bulk::Bulk::parse(&opts)
    } else {
        None
    };
    if bulk.is_none() && op.is_none() {
        return Ok(None);
    }
    if paths.is_empty() {
        paths.push("-".into())
    }
    let mut bytes = Vec::new();
    let mut line = Vec::new();
    for path in paths {
        CURRENT.set(Some(path.clone()));
        let _source = crate::json::named_input(path != "-");
        let stream: Box<dyn io::Read> = if path == "-" {
            Box::new(io::stdin())
        } else {
            match File::open(&path) {
                Ok(f) if f.metadata().is_ok_and(|m| m.is_dir()) => {
                    cannot_open(&path, DIRECTORY);
                    continue;
                }
                Ok(f) => Box::new(f),
                Err(e) => {
                    cannot_open(&path, e);
                    continue;
                }
            }
        };
        let mut input = BufReader::with_capacity(128 * 1024, stream);
        if input.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
            input.consume(3)
        }
        // Perl updates the name on a successful read, so a trailing
        // empty file does not change the label on buffered output.
        if opts[0] == "substream" {
            current.borrow_mut().clone_from(&path);
        }
        if sink.key.is_some() && !input.fill_buf()?.is_empty() {
            sink.name = if args[0] == "validate" && path == "-" {
                "NONE".into()
            } else {
                path
            };
        }
        loop {
            line.clear();
            crate::stream::before_line(&input, &mut sink)?;
            if input.read_until(10, &mut line)? == 0 {
                break;
            }
            if simdutf8::basic::from_utf8(&line).is_err() {
                eprintln!("recs: input is not valid UTF-8");
                return Ok(Some(2));
            }
            let data = line.strip_suffix(b"\n").unwrap_or(&line);
            bytes.clear();
            if let Some(operation) = &mut op {
                let Some(flow) =
                    operation(Some(data), &mut crate::ordered::Port::bytes(&mut bytes))
                else {
                    return Ok(Some(crate::json::invalid(&line, false)));
                };
                sink.write_all(&bytes)?;
                if let Flow::Exit(status) = flow {
                    return Ok(Some(status));
                }
            } else if let Some(plan) = &mut bulk {
                plan.push(data, &mut bytes)?;
                sink.write_all(&bytes)?;
            }
        }
    }
    if let Some(mut op) = op {
        bytes.clear();
        let flow = op(None, &mut crate::ordered::Port::bytes(&mut bytes))
            .ok_or_else(|| io::Error::other("invalid final input"))?;
        sink.write_all(&bytes)?;
        if let Flow::Exit(status) = flow {
            return Ok(Some(status));
        }
    } else if let Some(plan) = bulk {
        plan.finish(&mut sink)?;
    }
    Ok(Some(0))
}
