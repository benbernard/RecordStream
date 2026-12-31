//! The simple byte-delimited case runs on parallel chunks in stream.rs.
//! This scanner owns quote state across physical lines and rejects malformed strict input.
use crate::value::Value;
use crate::{
    expr::Row,
    ordered::{json, Flow, Operation},
};

fn one(s: &str) -> Option<char> {
    let mut chars = s.chars();
    let c = chars.next()?;
    chars.next().is_none().then_some(c)
}

#[derive(PartialEq)]
enum State {
    Start,
    Plain,
    Quoted,
    End,
}

struct Csv {
    sep: char,
    quote: Option<char>,
    escape: Option<char>,
    strict: bool,
    state: State,
    fields: Vec<String>,
    value: String,
}
impl Csv {
    fn finish_field(&mut self) {
        if !self.strict && self.state == State::Plain {
            self.value
                .truncate(self.value.trim_end_matches([' ', '\t']).len());
        }
        self.fields.push(std::mem::take(&mut self.value));
        self.state = State::Start;
    }
    fn line(&mut self, text: &str, eof: bool) -> Option<Option<Vec<String>>> {
        let end = if text.ends_with('\r') { "\r\n" } else { "\n" };
        let mut chars = text.strip_suffix('\r').unwrap_or(text).chars().peekable();
        while let Some(c) = chars.next() {
            if self.state == State::Quoted {
                if Some(c) == self.escape && chars.peek() == Some(&'0') {
                    self.value.push('\0');
                    chars.next();
                } else if Some(c) == self.escape
                    && chars
                        .peek()
                        .is_some_and(|&n| Some(n) == self.quote || Some(n) == self.escape)
                {
                    self.value.push(chars.next()?);
                } else if Some(c) == self.quote {
                    if eof && !self.strict && Some(c) == self.escape && chars.peek().is_none() {
                        // Loose CSV_XS looks ahead for a doubled quote. EOF
                        // before that lookahead is an unterminated field.
                        return None;
                    }
                    // With loose quotes, a non-delimiter immediately after
                    // the quote keeps it inside the quoted value.
                    if !self.strict && chars.peek().is_some_and(|&n| n != self.sep) {
                        self.value.push(c);
                        if matches!(chars.peek(), Some(' ' | '\t'))
                            && chars
                                .clone()
                                .find(|&n| n == self.sep || !matches!(n, ' ' | '\t'))
                                .is_none_or(|n| n == self.sep)
                        {
                            // Only blanks separate the closing quote from
                            // the delimiter or the end of the line. Loose
                            // mode trims them, as it does before the quote.
                            // CSV_XS would keep the quote in the value.
                            self.value.pop();
                            while chars
                                .peek()
                                .is_some_and(|&n| n != self.sep && matches!(n, ' ' | '\t'))
                            {
                                chars.next();
                            }
                            self.state = State::End;
                        }
                    } else {
                        self.state = State::End;
                    }
                } else if Some(c) == self.escape {
                    if self.strict {
                        return None;
                    }
                    if let Some(next) = chars.next() {
                        self.value.push(next);
                    }
                } else {
                    self.value.push(c);
                }
            } else if c == '\r' {
                return None;
            } else if c == self.sep {
                self.finish_field();
            } else if !self.strict && matches!(c, ' ' | '\t') && self.state != State::Plain {
                continue;
            } else if self.state == State::Start && Some(c) == self.quote {
                // In loose mode CSV_PP accepts a field with no closing
                // quote on this physical line as ordinary unquoted text.
                if *crate::value::PURE && !self.strict && !chars.clone().any(|next| next == c) {
                    self.state = State::Plain;
                    self.value.push(c);
                } else {
                    self.state = State::Quoted;
                }
            } else if Some(c) == self.escape && Some(c) != self.quote && self.state != State::End {
                // Text::CSV_XS processes a distinct escape in plain fields,
                // including an escaped separator or physical line break.
                if *crate::value::PURE {
                    // CSV_PP keeps distinct escapes in plain text, but
                    // rejects one at the end of an already-open field.
                    if self.state == State::Plain
                        && chars.peek().is_none_or(|&next| next == self.sep)
                    {
                        return None;
                    }
                    self.value.push(c);
                    self.state = State::Plain;
                } else if self.state == State::Plain {
                    if let Some(next) = chars.next() {
                        self.value.push(next);
                    } else if eof {
                        return None;
                    } else if end == "\r\n" {
                        // The escape consumes CR only. LF still ends this row.
                        self.value.push('\r');
                    } else {
                        self.value.push_str(end);
                        return Some(None);
                    }
                } else {
                    self.state = State::Plain;
                }
            } else if self.state == State::End || (self.strict && Some(c) == self.quote) {
                return None;
            } else {
                self.state = State::Plain;
                self.value.push(c);
            }
        }
        if self.state == State::Quoted {
            self.value.push_str(end);
            return Some(None);
        }
        self.finish_field();
        Some(Some(std::mem::take(&mut self.fields)))
    }
}

pub(crate) fn csv_records(args: &[String]) -> Option<Operation> {
    input(args, true, false)
}

/// Archive CSV records must fit on one physical line.
pub(crate) fn strict_csv_line(text: &str) -> Option<Vec<String>> {
    let mut parser = Csv {
        sep: ',',
        quote: Some('"'),
        escape: Some('"'),
        strict: true,
        state: State::Start,
        fields: vec![],
        value: String::new(),
    };
    parser.line(text, true)?
}

fn input(args: &[String], csv: bool, physical: bool) -> Option<Operation> {
    let mut fields = vec![];
    let mut header = false;
    let mut delim = ",".to_string();
    let mut parser = Csv {
        sep: ',',
        quote: Some('"'),
        escape: Some('"'),
        strict: false,
        state: State::Start,
        fields: vec![],
        value: String::new(),
    };
    let mut escape_given = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--key" | "-k" | "--field" | "-f" => {
                fields.extend(it.next()?.split(',').map(str::to_owned))
            }
            "--keys" if csv => fields.extend(it.next()?.split(',').map(str::to_owned)),
            "--header" => header = true,
            "--strict" => parser.strict = true,
            "--delim" | "-d" => delim = it.next()?.clone(),
            "--quote" if csv => {
                let q = it.next()?;
                parser.quote = if q.is_empty() { None } else { Some(one(q)?) };
            }
            "--escape" if csv => {
                parser.escape = Some(one(it.next()?)?);
                escape_given = true;
            }
            _ => return None,
        }
    }
    // In an in-memory group ordinary fields need no intermediate
    // vector of strings or keyspec traversal. Keep multiline CSV,
    // escaped text and nonliteral split patterns on the full parser.
    let simple_sep = match delim.as_bytes() {
        [sep] if csv && parser.quote == Some('"') && parser.escape == Some('"') => Some(*sep),
        [sep @ (b',' | b':' | b';' | b'\t')] if !csv => Some(*sep),
        _ => None,
    };
    let mut plain = fields.iter().all(|k| crate::expr::key(k));
    let pattern = if csv {
        parser.sep = one(&delim)?;
        if parser.quote.is_none() && !escape_given {
            // Without quoted fields the default escape, a double quote,
            // is an ordinary character.
            parser.escape = None;
        }
        if Some(parser.sep) == parser.quote || Some(parser.sep) == parser.escape {
            return None;
        }
        None
    } else {
        let re = if parser.strict {
            regex::escape(&delim)
        } else {
            delim
        };
        match pcre2::bytes::RegexBuilder::new()
            .utf(true)
            .ucp(true)
            .build(&re)
        {
            Ok(re) => Some(re),
            // Perl evaluates split only when a physical line arrives.
            Err(error) => {
                return Some(Box::new(move |data, _| {
                    if data.is_some() {
                        eprintln!("fromsplit: {error}");
                        Some(Flow::Exit(255))
                    } else {
                        Some(Flow::Next)
                    }
                }))
            }
        }
    };
    Some(Box::new(move |data, out| {
        let Some(bytes) = data else {
            if parser.state == State::Plain {
                parser.finish_field();
                if !header {
                    let mut row = Row::new();
                    for (i, v) in parser.fields.drain(..).enumerate() {
                        let key = fields
                            .get(i)
                            .filter(|k| !k.is_empty() && k.as_str() != "0")
                            .cloned()
                            .unwrap_or_else(|| i.to_string());
                        if let Err(e) = crate::groups::check_index(&key, &row) {
                            eprintln!("{e}");
                            return Some(Flow::Exit(255));
                        }
                        *crate::expr::path_mut(&mut row, &key)? = v.into();
                    }
                    return json(out, &row);
                }
            }
            return (parser.state != State::Quoted).then_some(Flow::Next);
        };
        let physical_eof = physical
            && !bytes.ends_with(b"\n")
            && !*crate::value::PURE
            && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default();
        let bytes = if physical {
            bytes.strip_suffix(b"\n").unwrap_or(bytes)
        } else {
            bytes
        };
        if physical_eof && bytes.ends_with(b"\r") {
            return None;
        }
        if let (Some(rows), Some(sep)) = (&mut out.rows, simple_sep) {
            if !header
                && plain
                && parser.state == State::Start
                && parser.fields.is_empty()
                && !bytes.is_empty()
                && !bytes.contains(&0)
            {
                if let Some(row) = crate::stream::input(bytes, &fields, sep, csv) {
                    rows.push(row);
                    return Some(Flow::Next);
                }
            }
        }
        let line = std::str::from_utf8(bytes).ok()?;
        let mut undefined = vec![];
        let values = if let Some(re) = &pattern {
            let mut fields = vec![];
            let mut start = 0;
            for caps in re.captures_iter(bytes) {
                let caps = caps.ok()?;
                let m = caps.get(0)?;
                if m.start() == start && m.end() == start {
                    continue;
                }
                fields.push(line[start..m.start()].to_owned());
                for i in 1..caps.len() {
                    if let Some(m) = caps.get(i) {
                        fields.push(line[m.start()..m.end()].to_owned())
                    } else {
                        undefined.push(fields.len());
                        fields.push(String::new())
                    }
                }
                start = m.end();
            }
            if !line.is_empty() {
                fields.push(line[start..].to_owned())
            }
            fields
        } else if let Some(v) = parser.line(line, physical_eof)? {
            v
        } else {
            return Some(Flow::Next);
        };
        if header {
            header = false;
            fields.extend(values);
            plain = fields.iter().all(|k| crate::expr::key(k));
            return Some(Flow::Next);
        }
        let mut row = Row::new();
        for (i, v) in values.into_iter().enumerate() {
            let name = fields
                .get(i)
                .filter(|k| !csv || !(k.is_empty() || k.as_str() == "0"))
                .cloned()
                .unwrap_or_else(|| i.to_string());
            if name.is_empty() && !crate::value::TYPESCRIPT.get().copied().unwrap_or_default() {
                eprintln!("Use of uninitialized value $key in hash element");
            }
            let name = name
                .strip_prefix('@')
                .map(|k| crate::expr::fuzzy(&row, k))
                .unwrap_or(name);
            if let Err(e) = crate::groups::check_index(&name, &row) {
                eprintln!("{e}");
                return Some(Flow::Exit(255));
            }
            *crate::expr::path_mut(&mut row, &name)? = if undefined.contains(&i) {
                crate::value::Value::Null
            } else {
                v.into()
            };
        }
        json(out, &row)
    }))
}

// The JSON scanner has already checked UTF-8 and excluded literal
// quotes and controls. Convert canonical escapes straight to CSV without
// building a temporary decoded string. Other escapes use the full decoder.
pub(crate) fn csv_token(out: &mut Vec<u8>, mut raw: &[u8], sep: u8) -> Option<()> {
    let quote = |s: &[u8]| !s.is_ascii() || memchr::memchr3(sep, b' ', 127, s).is_some();
    let Some(mut offset) = memchr::memchr(b'\\', raw) else {
        let wrap = quote(raw);
        if wrap {
            out.push(b'"');
        }
        out.extend_from_slice(raw);
        if wrap {
            out.push(b'"');
        }
        return Some(());
    };
    let begin = out.len();
    out.push(b'"');
    let mut wrap = false;
    loop {
        out.extend_from_slice(&raw[..offset]);
        raw = &raw[offset + 1..];
        let (&code, tail) = raw.split_first()?;
        raw = tail;
        wrap |= code != b'\\';
        match code {
            b'\\' => out.push(b'\\'),
            b'"' => out.extend_from_slice(b"\"\""),
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'u' => {
                let (digits, tail) = raw.split_at_checked(4)?;
                let n = u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
                match n {
                    0 => out.extend_from_slice(b"\"0"),
                    1..=31 => out.push(n),
                    _ => return None,
                }
                raw = tail;
            }
            _ => return None,
        }
        let Some(next) = memchr::memchr(b'\\', raw) else {
            break;
        };
        offset = next;
    }
    out.extend_from_slice(raw);
    if wrap || quote(&out[begin + 1..]) {
        out.push(b'"');
    } else {
        // Backslashes alone do not cause CSV quoting.
        out.remove(begin);
    }
    Some(())
}

#[test]
fn direct_csv_matches_decoded_fields() {
    for sep in [b',', b';', b':', b'\t'] {
        for ch in (0_u8..=127).map(char::from).chain(['δ', '🌙']) {
            for field in [
                ch.to_string(),
                format!("a\\{ch}"),
                format!("a{ch} \\\\{ch}b"),
            ] {
                let token = serde_json::to_vec(&field).unwrap();
                let mut expected = vec![sep];
                csv_field(&mut expected, &field, char::from(sep));
                let mut actual = vec![sep];
                csv_token(&mut actual, &token[1..token.len() - 1], sep).unwrap();
                assert_eq!(actual, expected, "{field:?}");
            }
        }
    }
}

// Text::CSV's binary mode uses escape + '0' for an embedded NUL.
pub fn csv_field(out: &mut Vec<u8>, s: &str, sep: char) {
    if s.contains(sep) || s.bytes().any(|b| b <= b' ' || b >= 127 || b == b'"') {
        out.push(b'"');
        let bytes = s.as_bytes();
        let mut start = 0;
        for i in memchr::memchr2_iter(b'"', 0, bytes) {
            out.extend_from_slice(&bytes[start..i]);
            out.extend_from_slice(if bytes[i] == 0 { b"\"0" } else { b"\"\"" });
            start = i + 1;
        }
        out.extend_from_slice(&bytes[start..]);
        out.push(b'"');
    } else {
        out.extend_from_slice(s.as_bytes());
    }
}

fn output(args: &[String]) -> Option<Operation> {
    let mut fields = vec![];
    let mut sep = ',';
    let mut header = true;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--noheader" | "--nh" => header = false,
            "-d" | "--delim" => sep = one(it.next()?)?,
            "-k" | "--key" => {
                let spec = crate::groups::key_list(it.next()?);
                if !spec.is_empty() || crate::value::TYPESCRIPT.get().copied().unwrap_or_default() {
                    fields.extend(spec.split(',').map(str::to_owned));
                }
            }
            _ => return None,
        }
    }
    if sep == '"' {
        return None;
    }
    let mut first = true;
    // Without -k the columns are the fields of the first record, by name.
    let mut inferred = false;
    Some(Box::new(move |data, out| {
        let Some(line) = data else {
            return Some(Flow::Next);
        };
        let row = out.read_row(line, false)?;
        let unblessed = crate::json::unblessed(line);
        if first && unblessed && !fields.is_empty() {
            eprintln!("Can't call method on unblessed reference");
            return Some(Flow::Exit(255));
        }
        if first {
            if fields.is_empty() {
                inferred = true;
                fields.extend(row.keys().cloned());
            } else {
                fields = match crate::groups::columns(&fields.join(","), || {
                    crate::groups::available(&fields.join(","), &row)
                }) {
                    Ok(f) => f,
                    Err(e) => {
                        eprintln!("{e}");
                        return Some(Flow::Exit(crate::json::record_error()));
                    }
                };
            }
            let id = crate::json::row_id(line);
            crate::groups::annotation_keys(&row, &mut fields, id);
            if let Some(tag) = id.filter(|id| Value::is_annotation(*id)) {
                // The first CSV header probe touches the literal path
                // even if the data cell uses a cached flat alias. If
                // flatten just rebuilt the parent in a tied record,
                // later members of this group share that new hash.
                for field in &fields {
                    if let Some((parent, _)) = field.split_once('/') {
                        if crate::expr::chain_alias(field).is_some_and(|k| k != *field)
                            && !crate::groups::missing_tied(&row, field, id)
                            && crate::expr::read(&row, field).is_some()
                        {
                            crate::snippets::ChainPerl::patch(
                                tag,
                                &row,
                                std::iter::once(&parent.to_owned()),
                            )
                            .ok()?;
                        }
                    }
                }
            }
            // CSV reads the selected columns while the first record is
            // still passing through the chain, even if a cell is undef.
            for name in &fields {
                crate::expr::bind_chain_key(name, name);
            }
            first = false;
        }
        let delim = sep.encode_utf8(&mut [0; 4]).as_bytes().to_owned();
        if header {
            for (i, k) in fields.iter().enumerate() {
                if i > 0 {
                    out.extend_from_slice(&delim)
                }
                csv_field(out, k, sep);
            }
            out.push(10);
            header = false;
        }

        if unblessed && !fields.is_empty() {
            eprintln!("Can't call method on unblessed reference");
            return Some(Flow::Exit(255));
        }
        if let Err(e) = fields.iter().filter(|_| !inferred).try_for_each(|k| {
            crate::groups::check_index(k, &row)?;
            if k.is_empty() && !crate::value::TYPESCRIPT.get().copied().unwrap_or_default() {
                eprintln!("Use of uninitialized value $key in hash element");
            }
            // The first record bound the fields. A later missing
            // parent gives an empty cell, but a scalar is an error.
            if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                crate::groups::container_exists(&row, k)?;
            }
            Ok::<(), std::io::Error>(())
        }) {
            eprintln!("{e}");
            return Some(Flow::Exit(crate::json::record_error()));
        }
        for (i, k) in fields.iter().enumerate() {
            if i > 0 {
                out.extend_from_slice(&delim)
            }
            csv_field(
                out,
                &crate::expr::shown(
                    if inferred {
                        row.get(k)
                    } else {
                        crate::expr::column(&row, k)
                    }
                    .unwrap_or(&Value::Null),
                )?,
                sep,
            );
        }
        out.push(10);
        Some(Flow::Next)
    }))
}

pub fn parse(cmd: &str, args: &[String]) -> Option<Operation> {
    match cmd {
        "fromcsv" => input(args, true, true),
        "fromsplit" => input(args, false, false),
        "tocsv" => output(args),
        _ => None,
    }
}
