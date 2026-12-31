//! Drop each item as soon as it has been encoded. Staging the encoded output
//! preserves Perl's all-or-nothing behavior on invalid arrays and lets us
//! validate without retaining a file-sized DOM.
use crate::value::Value;
use crate::{expr::Row, flat::Flat};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, Write};
use tempfile::spooled_tempfile;

#[derive(PartialEq)]
enum State {
    Array,
    First,
    Next,
    Object,
    Other,
    Separator,
}

// Framing is independent of interpretation. Scan only structural characters
// while looking for the end of an object. Decode and validate every byte of
// that object before making its fields available.
fn arrays(
    input: impl BufRead,
    fields: &[String],
    out: impl Write,
    complete: &mut u64,
) -> io::Result<bool> {
    scan(input, fields, out, complete, None)
}

fn scan(
    mut input: impl BufRead,
    fields: &[String],
    mut out: impl Write,
    complete: &mut u64,
    mut emit: Option<&mut dyn FnMut(Row) -> io::Result<()>>,
) -> io::Result<bool> {
    // An unfinished final array is silently discarded, including any
    // complete objects inside it. Publish only at the closing bracket.
    let mut pending = Vec::new();
    use State::*;
    let mut state = Array;
    let mut written = 0;
    let mut projection_error = None;
    let mut paths = vec![None; fields.len()];
    let mut raw = Vec::new();
    let mut encoded = Vec::new();
    let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
    loop {
        let buf = input.fill_buf()?;
        if buf.is_empty() {
            // Perl's incremental parser silently discards an unfinished last
            // array. Never publish its staged prefix. A truncated UTF-8
            // character is still an encoding error.
            check_encoding(&raw)?;
            return Ok(true);
        }
        let mut pos = 0;
        while pos < buf.len() {
            if !matches!(state, Object | Other) {
                let c = buf[pos];
                pos += 1;
                state = match (&state, c) {
                    (_, b' ' | b'\t' | b'\n' | b'\r') => continue,
                    (Array, b'[') => First,
                    (First | Separator, b']') => {
                        *complete = written;
                        if let Some(error) = projection_error {
                            eprintln!("{error}");
                            return Err(crate::status_error(255));
                        }
                        if let Some(send) = &mut emit {
                            for row in pending.drain(..) {
                                send(row)?;
                            }
                        }
                        Array
                    }
                    (Separator, b',') => Next,
                    (First | Next, b'{') => {
                        raw.push(b'{');
                        depth = 1;
                        Object
                    }
                    (First | Next, b'[' | b'"' | b'-' | b'0'..=b'9' | b't' | b'f' | b'n') => {
                        pos -= 1;
                        Other
                    }
                    _ => return Ok(false),
                };
                continue;
            }
            let start = pos;
            if state == Other {
                // A delimiter outside an inner array ends a scalar or a
                // nested array. Leave that delimiter for Separator.
                while pos < buf.len() {
                    match buf[pos] {
                        _ if escaped => escaped = false,
                        b'\\' if quoted => escaped = true,
                        b'"' => quoted = !quoted,
                        _ if quoted => (),
                        b'[' => depth += 1,
                        b',' | b']' if depth == 0 => break,
                        b']' => depth -= 1,
                        _ => (),
                    }
                    pos += 1;
                }
                if pos == buf.len() {
                    raw.extend_from_slice(&buf[start..pos]);
                    continue;
                }
            }
            while pos < buf.len() && depth != 0 {
                if escaped {
                    pos += 1;
                    escaped = false;
                    continue;
                }
                let special = if quoted {
                    memchr::memchr2(b'"', b'\\', &buf[pos..])
                } else {
                    memchr::memchr3(b'"', b'{', b'}', &buf[pos..])
                };
                let Some(offset) = special else {
                    pos = buf.len();
                    break;
                };
                pos += offset;
                match buf[pos] {
                    b'"' => quoted = !quoted,
                    b'\\' => escaped = true,
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => unreachable!(),
                }
                pos += 1;
            }
            raw.extend_from_slice(&buf[start..pos]);
            if depth != 0 {
                continue;
            }
            encoded.clear();
            let borrowed = emit.is_none()
                && fields.is_empty()
                && Flat::parse(&raw)
                    .and_then(|flat| flat.write(&mut encoded, None))
                    .is_some();
            if !borrowed {
                encoded.clear();
                check_encoding(&raw)?;
                let Some(mut row) = crate::json::array_item(&raw) else {
                    return Ok(false);
                };
                if !fields.is_empty() {
                    let mut selected = Row::new();
                    for (k, key) in fields.iter().zip(&mut paths) {
                        let path = key.get_or_insert_with(|| {
                            k.strip_prefix('@')
                                .map_or_else(|| k.clone(), |s| crate::expr::fuzzy(&row, s))
                        });
                        if let Err(error) = crate::groups::container_exists(&row, path) {
                            projection_error.get_or_insert(error);
                            break;
                        }
                        let value = crate::expr::read(&row, path)
                            .cloned()
                            .unwrap_or(Value::Null);
                        selected.insert(k.clone(), value);
                    }
                    row = selected;
                }
                if emit.is_some() {
                    pending.push(row);
                } else {
                    crate::value::write_row(&mut encoded, &row)?;
                    encoded.push(10);
                }
            }
            // Wait for a complete array before reporting an invalid
            // projection. Perl ignores an unfinished final array.
            if projection_error.is_none() {
                out.write_all(&encoded)?;
                written += encoded.len() as u64;
            }
            raw.clear();
            state = Separator;
        }
        input.consume(pos);
    }
}

fn check_encoding(raw: &[u8]) -> io::Result<()> {
    simdutf8::basic::from_utf8(raw)
        .map(|_| ())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "input is not valid UTF-8"))
}

pub struct Import {
    fields: Vec<String>,
    files: Vec<String>,
    filename: Option<String>,
}
impl Import {
    pub(crate) fn stdin_only(self) -> Option<Self> {
        (self.files.is_empty() && self.filename.is_none()).then_some(self)
    }
    pub(crate) fn rows(self, emit: &mut dyn FnMut(Row) -> io::Result<()>) -> io::Result<()> {
        let mut input = BufReader::with_capacity(128 * 1024, io::stdin().lock());
        if input.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
            input.consume(3)
        }
        if !scan(input, &self.fields, io::sink(), &mut 0, Some(emit))? {
            return Err(io::Error::other("malformed JSON array input"));
        }
        Ok(())
    }

    pub(crate) fn input_files(self) -> Vec<String> {
        self.files
    }

    pub fn parse(args: &[String]) -> Option<Self> {
        if args[0] != "fromjsonarray" {
            return None;
        }
        let mut fields = vec![];
        let mut it = args[1..].iter();
        let mut files = vec![];
        let mut filename = None;
        while let Some(a) = it.next() {
            match a.as_str() {
                "-k" | "--key" => fields.extend(it.next()?.split(',').map(str::to_owned)),
                "--filename-key" | "--fk" => filename = Some(it.next()?.clone()),
                path if !path.starts_with('-') => {
                    files.push(a.clone());
                    // Perl stops parsing switches at the first filename.
                    if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                        files.extend(it.cloned());
                        break;
                    }
                }
                _ => return None,
            }
        }
        Some(Self {
            files,
            fields,
            filename,
        })
    }
    pub fn run(self, _args: &[String], out: &mut impl Write) -> io::Result<i32> {
        self.run_with(out, |_| {})
    }
    pub fn run_with(self, out: &mut impl Write, mut reading: impl FnMut(&str)) -> io::Result<i32> {
        if self.files.is_empty() {
            reading("NONE");
            return self.one(io::stdin(), "NONE", out);
        }
        for path in &self.files {
            let file = match std::fs::File::open(path) {
                Ok(f) if f.metadata().is_ok_and(|m| m.is_dir()) => continue,
                Ok(f) => f,
                Err(e) => {
                    eprintln!("Could not open file: {e}");
                    return Ok(e.raw_os_error().unwrap_or(255));
                }
            };
            reading(path);
            let status = self.one(file, path, out)?;
            if status != 0 {
                return Ok(status);
            }
        }
        Ok(0)
    }
    fn one(&self, source: impl io::Read, name: &str, out: &mut impl Write) -> io::Result<i32> {
        let mut input = BufReader::with_capacity(128 * 1024, source);
        if input.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
            input.consume(3)
        }
        let mut data = spooled_tempfile(8 * 1024 * 1024);
        let mut sink = BufWriter::with_capacity(128 * 1024, &mut data);
        let mut complete = 0;
        let code = match arrays(input, &self.fields, &mut sink, &mut complete) {
            Ok(true) => 0,
            Ok(false) => {
                eprintln!("malformed JSON array input");
                return Ok(255);
            }
            Err(e) if crate::exit_code(&e) == Some(255) => 255,
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                eprintln!("recs: {e}");
                2
            }
            Err(e) => return Err(e),
        };
        sink.flush()?;
        drop(sink);
        data.rewind()?;
        io::copy(
            &mut data.take(complete),
            &mut crate::files::Output::new(out, self.filename.clone(), name),
        )?;
        Ok(code)
    }
}

#[test]
fn split_in_any_byte() {
    let input = r#"[{"s":"{}\\"},{"x":[{"s":"\"}🌙"}]}] [] [{"x":1}]"#;
    for cap in 1..input.len() {
        let mut out = Vec::new();
        assert!(arrays(
            BufReader::with_capacity(cap, input.as_bytes()),
            &[],
            &mut out,
            &mut 0
        )
        .unwrap());
        let actual = std::str::from_utf8(&out)
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str::<serde_json::Value>(s).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            serde_json::json!([{"s":"{}\\"},{"x":[{"s":"\"}🌙"}]},{"x":1}])
                .as_array()
                .unwrap()
                .clone()
        );
    }
    let mixed = r#"[1,"a,]\\",null,{"v":2}]"#;
    for cap in 1..mixed.len() {
        let mut rows = Vec::new();
        assert!(arrays(
            BufReader::with_capacity(cap, mixed.as_bytes()),
            &[],
            &mut rows,
            &mut 0
        )
        .unwrap());
        assert_eq!(
            rows,
            b"{\"1\":null}\n{\"a,]\\\\\":null}\n{\"\":null}\n{\"v\":2}\n"
        );
    }
    for bad in ["[{},]", "[{}{}]", "[1x]", "[{}]??"] {
        assert!(
            !arrays(bad.as_bytes(), &[], io::sink(), &mut 0).unwrap(),
            "{bad}"
        );
    }
}
