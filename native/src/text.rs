//! Line-oriented input and presentation commands.
use crate::value::Value;
use crate::{
    expr::{scalar, Row},
    ordered::{json, Flow, Operation},
    stream::{decode, keys},
};
use regex::Regex;
use std::io::Write;
use unicode_width::UnicodeWidthStr;

// PCRE2 implements the Perl range, lookaround and possessive-quantifier
// grammar. In a repeated group, Perl clears nested captures from earlier
// iterations. Track outer spans so we can do this after PCRE2 matches.
struct Pattern {
    regex: pcre2::bytes::Regex,
    fields: Vec<(usize, Vec<usize>)>,
}
impl Pattern {
    fn new(s: &str) -> Option<Self> {
        let build = |p: &str| {
            pcre2::bytes::RegexBuilder::new()
                .utf(true)
                .ucp(true)
                .build(p)
                .ok()
        };
        let re = build(s)?;
        let plain = || Self {
            fields: (0..re.captures_len()).map(|i| (i, vec![])).collect(),
            regex: re.clone(),
        };
        if !s.contains(['*', '+', '{'])
            || !s.contains('(')
            || s.contains(r"\k")
            || s.contains(r"\g")
            || s.as_bytes()
                .windows(2)
                .any(|b| b[0] == b'\\' && b[1].is_ascii_digit())
        {
            return Some(plain());
        }
        let mut stack = vec![];
        let mut fields = vec![(0, vec![])];
        let mut n = 0;
        let mut rewritten = String::new();
        let mut class = false;
        let mut it = s.char_indices();
        while let Some((pos, c)) = it.next() {
            rewritten.push(c);
            match c {
                '\\' => rewritten.push(it.next()?.1),
                '[' => class = true,
                ']' => class = false,
                '(' if !class => {
                    let hidden = s[pos..].starts_with("(?:");
                    if hidden {
                        it.next();
                        it.next();
                    } else if s[pos..].starts_with("(?") {
                        return Some(plain());
                    }
                    n += 1;
                    if !hidden {
                        fields.push((n, vec![]))
                    }
                    stack.push((n, fields.len()));
                }
                ')' if !class => {
                    let (parent, first) = stack.pop()?;
                    if s[pos + 1..].starts_with(['*', '+', '{']) {
                        for (_, parents) in &mut fields[first..] {
                            parents.push(parent)
                        }
                    }
                }
                _ => {}
            }
        }
        if fields.len() != re.captures_len() {
            return Some(plain());
        }
        Some(Self {
            regex: build(&rewritten)?,
            fields,
        })
    }
    fn captures(&self, line: &str) -> Option<Vec<Value>> {
        let caps = self.regex.captures(line.as_bytes()).ok()??;
        let mut values = Vec::with_capacity(self.fields.len().max(2));
        for (i, parents) in &self.fields {
            let v = caps.get(*i).filter(|m| {
                parents.iter().all(|j| {
                    caps.get(*j)
                        .is_some_and(|p| p.start() <= m.start() && m.end() <= p.end())
                })
            });
            values.push(Value::from(v.map(|m| &line[m.start()..m.end()])));
        }
        if values.len() == 1 {
            values.push(if *crate::value::PURE {
                "1".into()
            } else if *crate::value::LEGACY_XS {
                Value::from(1_i64)
            } else {
                Value::Bool(true)
            });
        }
        Some(values)
    }
}
fn fromre(args: &[String]) -> Option<Operation> {
    let mut fields = vec![];
    let mut pattern = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--key" | "-k" | "--field" | "-f" => fields.extend(keys(it.next()?)?),
            // An unknown word is the pattern even with a leading dash,
            // as in '-(\d+)': Getopt passes it through.
            s if pattern.is_none() => pattern = Some(s),
            _ => return None,
        }
    }
    let source = pattern?;
    // The Perl command evaluates the expression in accept_line. Bad
    // patterns are fatal only when the first input line arrives.
    let Some(re) = Pattern::new(if source.is_empty() { "0" } else { source }) else {
        return Some(Box::new(|data, _| {
            if data.is_some() {
                eprintln!("fromre: invalid regular expression");
                Some(Flow::Exit(255))
            } else {
                Some(Flow::Next)
            }
        }));
    };
    let flat = !fields.is_empty()
        && re.fields.len() == fields.len() + 1
        && fields.iter().all(|name| crate::expr::key(name))
        && re.fields.iter().all(|(_, parents)| parents.is_empty());
    let mut locations = None;
    Some(Box::new(move |data, out| {
        if let Some(line) = data {
            // PCRE2 match offsets live until the next match. Copy only
            // the selected fields directly into the downstream record.
            if let (true, Some(rows)) = (flat, &mut out.rows) {
                let text = std::str::from_utf8(line).ok()?;
                let loc = locations.get_or_insert_with(|| re.regex.capture_locations());
                if re.regex.captures_read(loc, line).ok()?.is_some() {
                    let mut row = Row::new();
                    for (key, (id, _)) in fields.iter().zip(&re.fields[1..]) {
                        let value = loc.get(*id).map(|(start, end)| &text[start..end]);
                        row.insert(key.clone(), Value::from(value));
                    }
                    rows.push(row);
                }
                return Some(Flow::Next);
            }
            if let Some(found) = re.captures(std::str::from_utf8(line).ok()?) {
                let mut row = Row::new();
                for (i, v) in found.into_iter().skip(1).enumerate() {
                    let name = fields.get(i).cloned().unwrap_or_else(|| i.to_string());
                    if out.rows.is_some() && crate::expr::key(&name) {
                        row.insert(name, v);
                        continue;
                    }
                    let name = name
                        .strip_prefix('@')
                        .map(|k| crate::expr::fuzzy(&row, k))
                        .unwrap_or(name);
                    if let Err(e) = crate::groups::check_index(&name, &row) {
                        eprintln!("{e}");
                        return Some(Flow::Exit(255));
                    }
                    *crate::expr::path_mut(&mut row, &name)? = v;
                }
                if let Some(rows) = &mut out.rows {
                    rows.push(row);
                } else {
                    json(out, &row)?;
                }
            }
        }
        Some(Flow::Next)
    }))
}

pub fn multi(args: &[String], ts: bool) -> Option<Operation> {
    let mut rules = vec![];
    let mut it = args.iter();
    let (mut keep, mut keep_all, mut clobber) = (vec![], false, false);
    while let Some(arg) = it.next() {
        let (before, after) = match arg.as_str() {
            "--clobber" => {
                clobber = true;
                continue;
            }
            "--keep-all" => {
                keep_all = true;
                continue;
            }
            "--keep" => {
                keep.extend(keys(it.next()?)?);
                continue;
            }
            "--no-flush-regex" | "--regex" | "--re" => (false, false),
            "--pre-flush-regex" | "--pre" => (true, false),
            "--post-flush-regex" | "--post" => (false, true),
            "--double-flush-regex" | "--double" => (true, true),
            _ => return None,
        };
        let spec = it.next()?;
        let (names, pattern) = spec.split_once('=').unwrap_or(("", spec));
        let re = Pattern::new(pattern);
        if ts && re.is_none() {
            return None;
        }
        let fields = if names.is_empty() {
            vec![]
        } else {
            names.split(',').map(str::to_owned).collect()
        };
        rules.push((re, fields, before, after));
    }
    let mut row = Row::new();
    let flush = move |row: &mut Row, out: &mut crate::ordered::Port| {
        if !keep_all && keep.is_empty() {
            if let Some(rows) = &mut out.rows {
                rows.push(std::mem::take(row));
                return Some(());
            }
        }
        json(out, row)?;
        row.retain(|k, _| keep_all || keep.contains(k));
        Some(())
    };
    Some(Box::new(move |data, out| {
        let Some(line) = data else {
            if !clobber && !row.is_empty() {
                flush(&mut row, out)?;
            }
            return Some(Flow::Next);
        };
        let line = std::str::from_utf8(line).ok()?;
        for (index, (re, names, before, after)) in rules.iter().enumerate() {
            // Perl compiles a rule on its first use, after any earlier
            // rules for this line have already had a chance to flush.
            let Some(re) = re else {
                eprintln!("frommultire: invalid regular expression");
                return Some(Flow::Exit(255));
            };
            let Some(caps) = re.captures(line) else {
                continue;
            };
            if out.rows.is_some()
                && names.len() + 1 == caps.len()
                && names.iter().all(|k| crate::expr::key(k))
            {
                if *before
                    || !clobber
                        && names
                            .iter()
                            .any(|k| row.get(k).is_some_and(|v| !v.is_null()))
                {
                    flush(&mut row, out)?;
                }
                row.extend(names.iter().cloned().zip(caps.into_iter().skip(1)));
                if *after {
                    flush(&mut row, out)?;
                }
                continue;
            }
            let mut used = vec![false; caps.len()];
            let mut fields = vec![];
            for name in names {
                if let Some(n) = name.strip_prefix('$').and_then(|s| s.parse::<usize>().ok()) {
                    if let Some(slot) = used.get_mut(n) {
                        *slot = true;
                    }
                    let field = caps.get(n).unwrap_or(&Value::Null);
                    if field.is_null() {
                        eprintln!("Use of uninitialized value $spec in exists");
                    }
                    fields.push(field.text());
                } else {
                    fields.push(name.clone())
                }
            }
            let mut pairs = vec![];
            let mut pre = *before;
            for (i, matched) in caps.iter().enumerate().skip(1) {
                if used[i] {
                    continue;
                }
                let n = pairs.len();
                let k = fields
                    .get(n)
                    .cloned()
                    .unwrap_or_else(|| format!("{index}-{n}"));
                if !clobber
                    && (if ts {
                        row.contains_key(&k)
                    } else {
                        !crate::expr::read(&row, &k)?.is_null()
                    })
                {
                    pre = true;
                }
                pairs.push((k, matched.clone()));
            }
            if pre && (!ts || !row.is_empty()) {
                flush(&mut row, out)?;
            }
            for (key, value) in pairs {
                if ts {
                    row.insert(key, value);
                } else {
                    let key = key
                        .strip_prefix('@')
                        .map(|k| crate::expr::fuzzy(&row, k))
                        .unwrap_or(key);
                    *crate::expr::path_mut(&mut row, &key)? = value;
                }
            }
            if *after {
                flush(&mut row, out)?;
            }
        }
        Some(Flow::Next)
    }))
}

fn kv(args: &[String]) -> Option<Operation> {
    let (mut pair, mut entry, mut record) =
        (" ".to_string(), "\n".to_string(), "END\n".to_string());
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        *match arg.as_str() {
            "-f" | "--kv-delim" => &mut pair,
            "-e" | "--entry-delim" => &mut entry,
            "-r" | "--record-delim" => &mut record,
            _ => return None,
        } = it.next()?.clone();
    }
    let re = Regex::new(&pair).ok()?;
    if re.captures_len() != 1 {
        return None;
    }
    let mut buf = String::new();
    Some(Box::new(move |data, out| {
        let chunk = if let Some(line) = data {
            buf.push_str(std::str::from_utf8(line).ok()?);
            buf.push('\n');
            let Some(at) = buf.find(&record) else {
                return Some(Flow::Next);
            };
            let rest = buf.split_off(at + record.len());
            buf.truncate(at);
            std::mem::replace(&mut buf, rest)
        } else {
            std::mem::take(&mut buf)
        };
        // Perl's split discards every trailing empty field. A record
        // containing only separators has no entries and emits no row.
        let entries = chunk.trim().trim_end_matches(entry.as_str());
        if !entries.is_empty() {
            let mut row = Row::new();
            for field in entries.split(&entry) {
                let mut pair: Vec<_> = if pair == " " {
                    field.split_whitespace().collect()
                } else {
                    re.split(field).skip(usize::from(pair.is_empty())).collect()
                };
                while pair.last() == Some(&"") {
                    pair.pop();
                }
                if let [k, v] = &pair[..] {
                    row.insert(k.to_string(), (*v).into());
                }
            }
            json(out, &row)?;
        }
        Some(Flow::Next)
    }))
}

// Explorer renders cells as data, so a replay in a new process must never
// depend on reference identities. Keep nested values intact until after
// key selection (a row can select both an array and one of its members).
fn cell(value: &Value) -> Option<String> {
    match value.inner() {
        Value::Null => Some(String::new()),
        Value::String(s) => Some(s.clone()),
        _ => {
            let mut bytes = Vec::new();
            value.write(&mut bytes).ok()?;
            String::from_utf8(bytes).ok()
        }
    }
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[derive(Clone, Copy, PartialEq)]
enum TableFormat {
    Html,
    JsonHtml,
    JsonCsv,
}

fn table(args: &[String], format: TableFormat) -> Option<Operation> {
    let csv = format == TableFormat::JsonCsv;
    let literal = format != TableFormat::Html;
    let mut sep = ',';
    let (mut fields, mut header, mut tr, mut td) = (vec![], true, String::new(), String::new());
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--key" | "-k" if csv => {
                let spec = crate::groups::key_list(it.next()?);
                if !spec.is_empty() {
                    fields.extend(spec.split(',').map(str::to_owned))
                }
            }
            "-d" | "--delim" if csv => {
                let mut chars = it.next()?.chars();
                sep = chars.next()?;
                if sep == '"' || chars.next().is_some() {
                    return None;
                }
            }
            "--nh" if csv => header = false,
            "--key" | "--keys" | "-k" | "--fields" | "--field" | "-f" if !csv => {
                fields.extend(it.next()?.split(',').map(str::to_owned))
            }
            "--noheader" => header = false,
            "--rowattributes" | "--row" if !csv => tr = it.next()?.clone(),
            "--cellattributes" | "--cell" if !csv => td = it.next()?.clone(),
            _ => return None,
        }
    }
    // Auto-detected headings are literal JSON keys, including @station,
    // profile/team and #0. Only a user's -k expression is a KeySpec.
    // Without -k the columns are the fields of the first record, by name.
    let inferred = fields.is_empty()
        && (literal || !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default());
    let mut first = true;
    Some(Box::new(move |data, out| {
        let Some(data) = data else {
            if !csv {
                if first && literal {
                    out.extend_from_slice(b"<table>\n");
                }
                out.extend_from_slice(b"</table>\n");
            }
            return Some(Flow::Next);
        };
        let row = out.read_row(data, literal)?;
        if first {
            first = false;
            if !csv {
                out.extend_from_slice(b"<table>\n");
            }
            if !fields.is_empty() && crate::json::unblessed(data) {
                eprintln!("Can't call method on unblessed reference");
                return Some(Flow::Exit(255));
            }

            if fields.is_empty() {
                fields.extend(row.keys().cloned())
            } else {
                fields = match crate::groups::columns(&fields.join(","), || {
                    crate::groups::available(&fields.join(","), &row)
                }) {
                    Ok(fields) => fields,
                    Err(err) => {
                        eprintln!("{err}");
                        return Some(Flow::Exit(2));
                    }
                };
                crate::groups::annotation_keys(&row, &mut fields, crate::json::row_id(data));
            }
            if header && csv {
                for (i, k) in fields.iter().enumerate() {
                    if i > 0 {
                        write!(out, "{sep}").ok()?;
                    }
                    crate::delimited::csv_field(out, k, sep);
                }
                out.push(b'\n');
            } else if header {
                writeln!(out, "  <tr {tr}>").ok()?;
                for k in &fields {
                    let k = if literal { escape_html(k) } else { k.clone() };
                    writeln!(out, "    <th {td}>{k}</th>").ok()?;
                }
                out.extend_from_slice(b"  </tr>\n");
            }
        }
        if !csv {
            writeln!(out, "  <tr {tr}>").ok()?;
        }
        if !fields.is_empty() && crate::json::unblessed(data) {
            eprintln!("Can't call method on unblessed reference");
            return Some(Flow::Exit(255));
        }
        for (i, k) in fields.iter().enumerate() {
            let v = if inferred {
                row.get(k)
            } else {
                if let Err(error) = crate::groups::check_index(k, &row) {
                    eprintln!("{error}");
                    return Some(Flow::Exit(255));
                }
                if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                    if let Err(error) = crate::groups::container_exists(&row, k) {
                        eprintln!("{error}");
                        return Some(Flow::Exit(255));
                    }
                }
                crate::expr::column(&row, k)
            }
            .unwrap_or(&Value::Null);
            if csv {
                if i > 0 {
                    write!(out, "{sep}").ok()?;
                }
                crate::delimited::csv_field(out, &cell(v)?, sep);
            } else {
                // A 0 is shown. Perl 4.0.25 printed `value || ''`, which
                // left its cell empty.
                let text = if literal {
                    escape_html(&cell(v)?)
                } else if v.is_null() {
                    String::new()
                } else {
                    crate::expr::shown(v)?
                };
                writeln!(out, "    <td {td}>{text}</td>").ok()?;
            }
        }
        if csv {
            out.push(b'\n');
        } else {
            out.extend_from_slice(b"  </tr>\n");
        }
        Some(Flow::Next)
    }))
}

struct Pretty {
    width: usize,
    left: bool,
    nested: bool,
    literal: bool,
}
impl Pretty {
    fn print(&self, out: &mut Vec<u8>, level: usize, k: &str, v: &Value) -> Option<()> {
        let pad = self.width.saturating_sub(k.width());
        let start = level * 3 + if self.left { 0 } else { pad };
        let end = if self.left { pad } else { 0 };
        write!(out, "{:start$}{k}{:end$} = ", "", "").ok()?;
        match v.inner() {
            Value::Object(m) if self.nested => {
                writeln!(out, "{}", if m.is_empty() { "EMPTY HASH" } else { "HASH:" }).ok()?;
                for (k, v) in m {
                    self.print(out, level + 1, k, v)?;
                }
            }
            Value::Array(a) if self.literal && self.nested => {
                writeln!(
                    out,
                    "{}",
                    if a.is_empty() {
                        "EMPTY ARRAY"
                    } else {
                        "ARRAY:"
                    }
                )
                .ok()?;
                for (i, item) in a.iter().enumerate() {
                    self.print(out, level + 1, &i.to_string(), item)?;
                }
            }
            Value::Array(a) if !self.literal => {
                writeln!(
                    out,
                    "{}",
                    if a.is_empty() { "EMPTY ARAY" } else { "ARRAY:" }
                )
                .ok()?;
                let mut items = a
                    .iter()
                    .map(|v| {
                        // Perl compares references using addresses. Keep their
                        // type ordering and preserve input order within a type.
                        let key = match v.inner() {
                            Value::Array(_) => "ARRAY(".to_string(),
                            Value::Object(_) => "HASH(".to_string(),
                            _ => scalar(v)?,
                        };
                        Some((key, v))
                    })
                    .collect::<Option<Vec<_>>>()?;
                items.sort_by(|a, b| a.0.cmp(&b.0));
                for (i, (_, v)) in items.iter().enumerate() {
                    self.print(out, level + 1, &i.to_string(), v)?;
                }
            }
            _ => writeln!(out, "{v}").ok()?,
        }
        Some(())
    }
}
fn pretty(args: &[String], literal: bool) -> Option<Operation> {
    let (mut limit, mut fields, mut align) = (i64::MAX, vec![], false);
    // Perl stores the signed printf width between records. A negative
    // width is replaced by the next key, even if that key is shorter.
    let mut negative_width = false;
    let mut fmt = Pretty {
        width: 0,
        left: false,
        nested: true,
        literal,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-1" | "--1" | "--one" => limit = 1,
            "-n" | "--n" => limit = it.next()?.parse().ok()?,
            "--keys" | "--key" | "-k" => fields.extend(keys(it.next()?)?),
            "--nonested" => fmt.nested = false,
            "--aligned" => align = true,
            s if s.starts_with("--aligned=") => {
                align = true;
                fmt.left = matches!(s[10..].to_lowercase().as_str(), "l" | "left");
            }
            _ => return None,
        }
    }
    let mut groups = crate::groups::RecordKeys::default();
    Some(Box::new(move |data, out| {
        if limit == 0 {
            return Some(Flow::Exit(0));
        }
        let Some(data) = data else {
            return Some(Flow::Next);
        };
        limit -= 1;
        let mut row = out.read_row(data, literal)?;

        if crate::json::unblessed(data) && (!fields.is_empty() || !row.is_empty()) {
            if fields.is_empty() {
                writeln!(out, "{:-<70}", "").ok()?;
            }
            eprintln!("Can't call method on unblessed reference");
            return Some(Flow::Exit(255));
        }
        let mut names = if fields.is_empty() {
            row.keys().cloned().collect()
        } else {
            match crate::groups::columns(&fields.join(","), || groups.select(&fields, &mut row)) {
                Ok(keys) => keys,
                Err(error) => {
                    eprintln!("{error}");
                    return Some(Flow::Exit(255));
                }
            }
        };
        if !literal
            && fields.is_empty()
            && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
        {
            names.retain(|key| !key.is_empty());
        }
        crate::groups::annotation_keys(&row, &mut names, crate::json::row_id(data));
        names.sort();
        // KeyGroups takes a reference for each selected leaf before
        // printing any parent. A selected missing array element or hash
        // entry must therefore appear as null inside the parent too.
        // Without -k the fields are printed by name, whatever the name is.
        let by_name = fields.is_empty()
            && (literal || !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default());
        if !literal && !by_name && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
            for name in &names {
                // A regex walk can yield the literal #index marker.
                // Perl fails on access after printing preceding leaves.
                if name.contains('/')
                    && crate::expr::lookup(&row, name).is_none()
                    && crate::groups::check_index(name, &row).is_ok()
                {
                    if let Err(error) = crate::groups::container_exists(&row, name) {
                        eprintln!("{error}");
                        return Some(Flow::Exit(255));
                    }
                    crate::expr::read(&row, name)?;
                }
            }
        }
        if align {
            if negative_width && !names.is_empty() {
                fmt.width = 0;
                negative_width = false;
            }
            fmt.width = fmt
                .width
                .max(names.iter().map(|k| k.width()).max().unwrap_or(0));
            if fmt.left && !literal && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
            {
                negative_width = !negative_width && fmt.width != 0;
            }
        }
        writeln!(out, "{:-<70}", "").ok()?;
        for k in &names {
            let v = if by_name {
                row.get(k)
            } else {
                if let Err(error) = crate::groups::check_index(k, &row) {
                    eprintln!("{error}");
                    return Some(Flow::Exit(255));
                }
                crate::expr::column(&row, k)
            };
            fmt.print(out, 0, k, v.unwrap_or(&Value::Null))?;
        }
        Some(Flow::Next)
    }))
}

mod inferred;
pub(crate) use inferred::InferredTable;

pub(crate) fn render(args: &[String]) -> Option<Operation> {
    let (name, opts) = args.split_first()?;
    match name.as_str() {
        "totable" => Some(InferredTable::parse(opts)?.operation()),
        "tocsv" => table(opts, TableFormat::JsonCsv),
        "tohtml" => table(opts, TableFormat::JsonHtml),
        "toprettyprint" => pretty(opts, true),
        _ => None,
    }
}

pub fn parse(cmd: &str, args: &[String]) -> Option<Operation> {
    match cmd {
        "fromre" => fromre(args),
        "frommultire" => multi(args, false),
        "fromkv" => kv(args),
        "tohtml" => table(args, TableFormat::Html),
        "toprettyprint" if args.first().is_some_and(|v| v == "--render") => render(&args[1..]),
        "toprettyprint" => pretty(args, false),
        _ => None,
    }
}
