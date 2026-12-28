//! Line-oriented input and presentation commands.
use crate::value::Value;
use crate::{
    expr::{key, scalar, truth, Row},
    ordered::{json, Flow, Operation},
    stream::{decode, keys},
};
use regex::Regex;
use std::io::Write;
use unicode_width::UnicodeWidthStr;

// Rust accepts some Perl constructs with different meanings. Restrict this
// optimization to a common grammar. Group repetition is particularly subtle
// because the engines retain different captures from previous iterations.
pub(crate) fn pattern(s: &str) -> Option<Regex> {
    if [
        r"\<", r"\>", "(?", "*+", "++", "?+", "}+", "&&", "--", "~~", ")*", ")+", ")?", "){", "[[",
        "[:", r"\p", r"\P", r"\x{", r"\u",
    ]
    .iter()
    .any(|part| s.contains(part))
    {
        return None;
    }
    Regex::new(s).ok()
}

fn fromre(args: &[String]) -> Option<Operation> {
    let mut fields = vec![];
    let mut pattern = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--key" | "-k" | "--field" | "-f" => fields.extend(keys(it.next()?)?),
            s if pattern.is_none() && !s.starts_with('-') => pattern = Some(self::pattern(s)?),
            _ => return None,
        }
    }
    let re = pattern?;
    if re.captures_len() == 1 {
        // Perl represents this successful match as a dual-valued scalar.
        return None;
    }
    Some(Box::new(move |data, out| {
        if let Some(line) = data {
            if let Some(found) = re.captures(std::str::from_utf8(line).ok()?) {
                let mut row = Row::new();
                for (i, v) in found.iter().skip(1).enumerate() {
                    row.insert(
                        fields.get(i).cloned().unwrap_or_else(|| i.to_string()),
                        v.map(|m| m.as_str()).into(),
                    );
                }
                json(out, &row)?;
            }
        }
        Some(Flow::Next)
    }))
}

fn multi(args: &[String]) -> Option<Operation> {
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
        let re = self::pattern(pattern)?;
        if re.captures_len() == 1 {
            return None;
        }
        let fields = if names.is_empty() {
            vec![]
        } else {
            names
                .split(',')
                .map(|s| {
                    (key(s)
                        || s.strip_prefix('$')
                            .is_some_and(|n| n.parse::<usize>().is_ok()))
                    .then(|| s.to_owned())
                })
                .collect::<Option<Vec<_>>>()?
        };
        rules.push((re, fields, before, after));
    }
    let mut row = Row::new();
    let flush = move |row: &mut Row, out: &mut Vec<u8>| {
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
            let Some(caps) = re.captures(line) else {
                continue;
            };
            let mut used = vec![false; caps.len()];
            let mut fields = vec![];
            for name in names {
                if let Some(n) = name.strip_prefix('$') {
                    let n = n.parse::<usize>().ok()?;
                    *used.get_mut(n)? = true;
                    let field = caps.get(n)?.as_str();
                    if !key(field) {
                        return None;
                    }
                    fields.push(field.to_owned());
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
                // Perl's lvalue lookup creates a null entry even on a miss.
                if !clobber && !row.entry(k.clone()).or_insert(Value::Null).is_null() {
                    pre = true;
                }
                pairs.push((k, Value::from(matched.map(|m| m.as_str()))));
            }
            if pre {
                flush(&mut row, out)?;
            }
            row.extend(pairs);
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
    if pair.is_empty() || entry.is_empty() || record.is_empty() {
        return None;
    }
    let re = pattern(&pair)?;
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
        if !chunk.trim().is_empty() {
            let mut row = Row::new();
            for field in chunk.trim().split_terminator(&entry) {
                let mut pair: Vec<_> = if pair == " " {
                    field.split_whitespace().collect()
                } else {
                    re.split(field).collect()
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

fn html(args: &[String]) -> Option<Operation> {
    let (mut fields, mut header, mut tr, mut td) = (vec![], true, String::new(), String::new());
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--key" | "--keys" | "-k" | "--fields" | "--field" | "-f" => {
                fields.extend(it.next()?.split(',').map(str::to_owned))
            }
            "--noheader" => header = false,
            "--rowattributes" | "--row" => tr = it.next()?.clone(),
            "--cellattributes" | "--cell" => td = it.next()?.clone(),
            _ => return None,
        }
    }
    let mut first = true;
    Some(Box::new(move |data, out| {
        let Some(data) = data else {
            out.extend_from_slice(b"</table>\n");
            return Some(Flow::Next);
        };
        let row = decode(data, false)?;
        if first {
            first = false;
            out.extend_from_slice(b"<table>\n");
            if fields.is_empty() {
                fields.extend(row.keys().cloned())
            } else {
                fields = crate::groups::expand(&fields.join(","), &row).ok()?;
            }
            if header {
                writeln!(out, "  <tr {tr}>").ok()?;
                for k in &fields {
                    writeln!(out, "    <th {td}>{k}</th>").ok()?;
                }
                out.extend_from_slice(b"  </tr>\n");
            }
        }
        writeln!(out, "  <tr {tr}>").ok()?;
        for k in &fields {
            let v = crate::expr::lookup(&row, k).unwrap_or(&Value::Null);
            let text = if truth(v) { scalar(v)? } else { String::new() };
            writeln!(out, "    <td {td}>{text}</td>").ok()?;
        }
        out.extend_from_slice(b"  </tr>\n");
        Some(Flow::Next)
    }))
}

struct Pretty {
    width: usize,
    left: bool,
    nested: bool,
}
impl Pretty {
    fn print(&self, out: &mut Vec<u8>, level: usize, k: &str, v: &Value) -> Option<()> {
        let pad = self.width.saturating_sub(k.width());
        let start = level * 3 + if self.left { 0 } else { pad };
        let end = if self.left { pad } else { 0 };
        write!(out, "{:start$}{k}{:end$} = ", "", "").ok()?;
        match v {
            Value::Object(m) if self.nested => {
                writeln!(out, "{}", if m.is_empty() { "EMPTY HASH" } else { "HASH:" }).ok()?;
                for (k, v) in m {
                    self.print(out, level + 1, k, v)?;
                }
            }
            Value::Array(a) => {
                writeln!(
                    out,
                    "{}",
                    if a.is_empty() { "EMPTY ARAY" } else { "ARRAY:" }
                )
                .ok()?;
                let mut items = a
                    .iter()
                    .map(|v| Some((scalar(v)?, v)))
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
fn pretty(args: &[String]) -> Option<Operation> {
    let (mut limit, mut fields, mut align) = (i64::MAX, vec![], false);
    let mut fmt = Pretty {
        width: 0,
        left: false,
        nested: true,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-1" | "--one" => limit = 1,
            "-n" => limit = it.next()?.parse().ok()?,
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
    fields.sort();
    Some(Box::new(move |data, out| {
        if limit == 0 {
            return Some(Flow::Exit(0));
        }
        let Some(data) = data else {
            return Some(Flow::Next);
        };
        limit -= 1;
        let row = decode(data, false)?;
        let names: Vec<_> = if fields.is_empty() {
            row.keys().collect()
        } else {
            fields.iter().collect()
        };
        if align {
            fmt.width = fmt
                .width
                .max(names.iter().map(|k| k.width()).max().unwrap_or(0));
        }
        writeln!(out, "{:-<70}", "").ok()?;
        for k in names {
            fmt.print(
                out,
                0,
                k,
                crate::expr::lookup(&row, k).unwrap_or(&Value::Null),
            )?;
        }
        Some(Flow::Next)
    }))
}

pub fn parse(cmd: &str, args: &[String]) -> Option<Operation> {
    match cmd {
        "fromre" => fromre(args),
        "frommultire" => multi(args),
        "fromkv" => kv(args),
        "tohtml" => html(args),
        "toprettyprint" => pretty(args),
        _ => None,
    }
}
