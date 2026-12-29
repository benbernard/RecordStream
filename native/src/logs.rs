//! Common/combined HTTP access logs and FTP xferlog records.
use crate::{
    expr::Row,
    ordered::{json, Flow, Operation},
};
use regex::Regex;

fn formats_list(value: &str) -> Option<Vec<String>> {
    if let Ok(formats) = serde_json::from_str(value) {
        return Some(formats);
    }
    let names = value.strip_prefix('[')?.strip_suffix(']')?.trim();
    if let Some(words) = names.strip_prefix("qw") {
        let words = words.trim();
        let suffix = match words.chars().next()? {
            '(' => ')',
            '{' => '}',
            '[' => ']',
            '<' => '>',
            c if c.is_ascii_punctuation() => c,
            _ => return None,
        };
        return Some(
            words[1..]
                .strip_suffix(suffix)?
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
        );
    }
    names
        .trim_end_matches(',')
        .split(',')
        .map(|item| {
            let item = item.trim();
            let q = item.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
            let name = item.strip_prefix(q)?.strip_suffix(q)?;
            name.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
                .then(|| name.to_string())
        })
        .collect()
}

// Fast layouts specify only the fields following the common prefix.
fn fast_layouts(value: &str) -> Option<Vec<Vec<String>>> {
    fn named(name: &str) -> Option<Vec<String>> {
        Some(match name {
            "common" => Vec::new(),
            "combined" => vec!["referer".into(), "agent".into()],
            "debug" => vec!["referer".into(), "agent".into(), "duration".into()],
            _ => return None,
        })
    }
    if let Some(names) = formats_list(value) {
        return names.iter().map(|s| named(s)).collect();
    }
    let body = value.strip_prefix('[')?.strip_suffix(']')?;
    crate::collate::arguments(body)
        .into_iter()
        .map(|arg| {
            if arg.starts_with('[') {
                formats_list(arg)
            } else {
                named(arg.trim_matches(['\'', '"']))
            }
        })
        .collect()
}

const REQUIRED: [&str; 7] = [
    "rhost", "logname", "user", "datetime", "request", "status", "bytes",
];

struct Layout {
    fields: Vec<String>,
    separator: Option<Regex>,
    check: Check,
}
enum Check {
    Required,
    All,
    Duration,
    Snippet(Box<crate::snippets::Evaluator>),
}
impl Layout {
    fn named(name: &str) -> Option<Self> {
        let mut fields = REQUIRED.map(String::from).to_vec();
        let check = match name {
            "common" => Check::Required,
            "vhost_common" => {
                fields.insert(0, "vhost".into());
                Check::Required
            }
            "combined" | "debug" => {
                fields.extend(["referer".into(), "agent".into()]);
                if name == "debug" {
                    fields.push("duration".into());
                    Check::Duration
                } else {
                    Check::All
                }
            }
            _ => return None,
        };
        Some(Self {
            fields,
            separator: None,
            check,
        })
    }

    fn parse_list(value: &str) -> Option<Vec<Self>> {
        if let Some(names) = formats_list(value) {
            return names.iter().map(|s| Self::named(s)).collect();
        }
        let body = value.strip_prefix('[')?.strip_suffix(']')?;
        crate::collate::arguments(body)
            .into_iter()
            .map(|rule| {
                if !rule.starts_with('[') {
                    return Self::named(rule.trim_matches(['\'', '"']));
                }
                let parts = crate::collate::arguments(rule.strip_prefix('[')?.strip_suffix(']')?);
                let sep = parts.first()?;
                let separator = if sep.starts_with("qr") {
                    Some(crate::collate::field_regex(sep, false)?)
                } else {
                    let sep: String = if let Some(single) =
                        sep.strip_prefix('\'').and_then(|s| s.strip_suffix('\''))
                    {
                        single.to_owned()
                    } else {
                        serde_json::from_str(sep).ok()?
                    };
                    if sep.is_empty() {
                        return None;
                    }
                    if sep == " " {
                        None
                    } else {
                        Some(Regex::new(&sep).ok()?)
                    }
                };
                let fields = formats_list(parts.get(1)?)?;
                if !REQUIRED.iter().all(|k| fields.iter().any(|f| f == k)) {
                    return None;
                }
                // Only a user-supplied Perl callback needs the interpreter.
                // Compile it once and pass an ordinary hash on each match.
                let check = match parts.get(2).copied() {
                    None | Some("undef") => Check::Required,
                    Some(source) if source.starts_with("sub") => {
                        let code =
                            format!("my $fields={{%$r}}; ({source})->($fields) ? $fields : undef");
                        Check::Snippet(Box::new(
                            crate::snippets::Evaluator::aggregate("", &code, "", false, "code")
                                .ok()?,
                        ))
                    }
                    _ => return None,
                };
                Some(Self {
                    fields,
                    separator,
                    check,
                })
            })
            .collect()
    }
}

// The strict parser joins whitespace-separated words inside brackets or
// quotes before trying each layout. A trailing incomplete item does not
// invalidate an earlier, complete layout.
fn strict_tokens<'a>(mut words: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut tokens = Vec::with_capacity(10);
    while let Some(word) = words.next() {
        let mut item = word.to_owned();
        if let Some(close) = match word.as_bytes().first().copied() {
            Some(b'"') => Some('"'),
            Some(b'[') => Some(']'),
            _ => None,
        } {
            let complete = |s: &str| {
                let Some(prefix) = s.strip_suffix(close) else {
                    return false;
                };
                close != '"'
                    || prefix
                        .bytes()
                        .rev()
                        .take_while(|&c| c == b'\\')
                        .count()
                        .is_multiple_of(2)
            };
            while !complete(&item) {
                let Some(word) = words.next() else { break };
                item.push(' ');
                item.push_str(word);
            }
            if !complete(&item) {
                break;
            }
            item = item[1..(item.len() - 1).max(1)].to_string();
            if close == '"' {
                item = item.replace("\\\"", "\"");
            }
        }
        tokens.push(item);
    }
    tokens
}

fn strict_apache(text: &str, formats: &mut [Layout]) -> std::io::Result<Option<Row>> {
    let common = std::cell::OnceCell::new();
    for layout in formats {
        let custom;
        let tokens = if let Some(sep) = &layout.separator {
            // Perl split inserts the separator's captured subexpressions.
            let mut parts = Vec::new();
            let mut start = 0;
            for captures in sep.captures_iter(text) {
                let m = captures.get(0).unwrap();
                if m.range() == (0..0) {
                    continue;
                }
                parts.push(&text[start..m.start()]);
                parts.extend(
                    captures
                        .iter()
                        .skip(1)
                        .map(|part| part.map_or("", |m| m.as_str())),
                );
                start = m.end();
            }
            parts.push(&text[start..]);
            while parts.last() == Some(&"") {
                parts.pop();
            }
            custom = strict_tokens(parts.into_iter());
            &custom
        } else {
            common.get_or_init(|| strict_tokens(text.split_ascii_whitespace()))
        };
        if tokens.len() < REQUIRED.len() {
            continue;
        }
        let mut row: Row = layout
            .fields
            .iter()
            .enumerate()
            .map(|(i, k)| (k.clone(), tokens.get(i).map(String::as_str).into()))
            .collect();
        if !REQUIRED.iter().all(|k| row[*k].as_str().is_some()) {
            continue;
        }
        match layout.check {
            Check::All if tokens.len() < layout.fields.len() => continue,
            Check::Duration
                if !tokens
                    .get(9)
                    .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit())) =>
            {
                continue
            }
            _ => (),
        }
        let datetime = row["datetime"].text();
        let Some((date, clock)) = datetime.split_once(':') else {
            continue;
        };
        let Some((time, zone)) = clock.split_once(' ') else {
            continue;
        };
        if date.is_empty()
            || date.contains(' ')
            || time.is_empty()
            || zone.is_empty()
            || !zone
                .bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+'))
        {
            continue;
        }
        let request_value = row["request"].text();
        let request = request_value.as_str();
        let (req, proto) = request
            .rsplit_once(' ')
            .filter(|(_, v)| {
                matches!(
                    v.strip_prefix("HTTP/").map(str::as_bytes),
                    Some([b'0'..=b'9', b'.', b'0'..=b'9'])
                )
            })
            .map_or((request, None), |(req, proto)| (req, Some(proto)));
        let Some((method, path)) = req.split_once(' ') else {
            continue;
        };
        for (k, v) in [
            ("date", date),
            ("time", time),
            ("timezone", zone),
            ("method", method),
            ("path", path),
        ] {
            row.insert(k.into(), v.into());
        }
        row.insert("proto".into(), proto.into());
        if let Check::Snippet(checker) = &mut layout.check {
            let none = crate::value::Value::Null;
            let crate::value::Value::Object(fields) = checker.apply("code", &row, &none, &none)?
            else {
                continue;
            };
            row = fields;
        }
        return Ok(Some(row));
    }
    Ok(None)
}

pub fn parse(cmd: &str, args: &[String]) -> Option<Operation> {
    let mut strict = false;
    let mut verbose = false;
    let mut woothee = false;
    let ftp = cmd == "fromxferlog";
    let mut formats = Vec::new();
    let mut layouts = Vec::new();
    let re = match cmd {
        "fromapache" => {
            let mut fast = false;
            let mut it = args.iter().peekable();
            while let Some(opt) = it.next() {
                let (flag, value) = opt.split_once('=').unwrap_or((opt, ""));
                if flag == "--woothee" {
                    woothee = true;
                    continue;
                }
                if flag == "--verbose" {
                    verbose = true;
                    continue;
                }
                let value = if value.is_empty() && it.peek().is_some_and(|s| !s.starts_with('-')) {
                    it.next()?.as_str()
                } else {
                    value
                };
                if flag == "--strict" && value.starts_with('[') && value.ends_with(']') {
                    let Some(parsed) = Layout::parse_list(value) else {
                        return Some(Box::new(|_, _| {
                            eprintln!("specified fields not enough");
                            Some(Flow::Exit(1))
                        }));
                    };
                    layouts = parsed;
                } else if value.starts_with('[') {
                    // The Perl CLI accepts a Perl array literal, including
                    // single-quoted format names. Decode the literal subset
                    // directly, without evaluating arbitrary option text.
                    let Some(parsed) = fast_layouts(value) else {
                        let name = flag.trim_start_matches('-').to_string();
                        return Some(Box::new(move |_, _| {
                            eprintln!("eval of option {name} failed. syntax error at input");
                            Some(Flow::Exit(1))
                        }));
                    };
                    formats = parsed;
                }
                // A scalar selects the default layouts using Perl truth.
                // Array references above instead supply ordered layouts.
                let enabled = if value.starts_with('[') || value.is_empty() {
                    true
                } else if let Some(q @ ('\'' | '"')) = value.chars().next() {
                    !matches!(value[1..].strip_suffix(q)?, "" | "0")
                } else if value == "undef" {
                    false
                } else {
                    value.parse::<f64>().ok()? != 0.
                };
                match flag {
                    "--fast" => fast = enabled,
                    "--strict" => strict = enabled,
                    _ => return None,
                }
            }
            if strict && fast {
                return Some(Box::new(move |_, _| {
                    eprintln!("only one option from 'strict' or 'fast' required");
                    crate::help::show(&["fromapache".into(), "--help".into()]).ok()?;
                    Some(Flow::Exit(1))
                }));
            }
            if strict && layouts.is_empty() {
                layouts = ["debug", "combined", "common", "vhost_common"]
                    .into_iter()
                    .filter_map(Layout::named)
                    .collect();
            }
            // Fast format recognizes a prefix. Protocol is optional,
            // status and byte count are tokens, and each additional
            // field can independently be bare or double quoted.
            r#"^(?<rhost>\S*)\s+(?<logname>\S*)\s+(?<user>\S*)\s+\[(?<datetime>(?<date>[^: ]+):(?<time>[^ ]+) (?<timezone>[-+0-9]+))\]\s+"(?<request>(?<method>\S+) (?<path>\S+)(?: (?<proto>[^\s"]*))?)"\s+(?<status>\S+)\s+(?<bytes>\S*)"#
        }
        "fromxferlog" if args.is_empty() => {
            r"^(?<day_name>\w+)\s+(?<month>\w+)\s+(?<day>\d+)\s+(?<current_time>[\d:]+)\s+(?<year>\d+)\s+(?<transfer_time>\d+)\s+(?<remote_host>\S+)\s+(?<file_size>\d+)\s+(?<filename>.+?)\s+(?<transfer_type>\S+)\s+(?<special_action_flag>\S+)\s+(?<direction>\S+)\s+(?<access_mode>\S+)\s+(?<username>\S+)\s+(?<service_name>\S+)\s+(?<authentication_method>\S+)\s+(?<authenticated_user_id>\S+)\s+(?<completion_status>\S+)\s*$"
        }
        _ => return None,
    };
    if !ftp && !strict && formats.is_empty() {
        formats = fast_layouts("[qw(combined common)]")?
    }
    let max_fields = formats.iter().map(Vec::len).max().unwrap_or_default();
    let re = Regex::new(re).ok()?;
    let parser = woothee.then(woothee::parser::Parser::new);
    Some(Box::new(move |data, out| {
        let Some(line) = data else {
            return Some(Flow::Next);
        };
        let text = std::str::from_utf8(line).ok()?;
        if ftp && text.is_empty() {
            eprintln!("must supply xferlog line");
            return Some(Flow::Exit(255));
        }
        let mut row = Row::new();
        let reject = || {
            if verbose {
                eprintln!("unknown format: {text}");
            }
            Some(Flow::Next)
        };
        if strict {
            row = match strict_apache(text, &mut layouts) {
                Ok(Some(parsed)) => parsed,
                Ok(None) => return reject(),
                Err(_) => return Some(Flow::Exit(255)),
            };
        } else {
            let Some(caps) = re.captures(text) else {
                if ftp {
                    let mut parts = text.split_ascii_whitespace();
                    for name in re.capture_names().flatten() {
                        let value = if name == "filename" {
                            "".into()
                        } else {
                            crate::value::Value::from(parts.next())
                        };
                        row.insert(name.into(), value);
                    }
                    return json(out, &row);
                }
                return reject();
            };
            for k in re.capture_names().flatten() {
                if let Some(m) = caps.name(k) {
                    let text = m.as_str();
                    row.insert(k.to_string(), text.into());
                }
            }
            if !ftp {
                if !row.contains_key("proto") {
                    row.insert("proto".into(), crate::value::Value::Null);
                }
                let mut tail = &text[caps.get(0)?.end()..];
                let mut extra = Vec::new();
                for _ in 0..max_fields {
                    tail = tail.trim_start_matches(|c: char| c.is_ascii_whitespace());
                    if tail.is_empty() {
                        break;
                    }
                    // An unterminated quote falls back to a bare token.
                    let (value, rest) = tail
                        .strip_prefix('"')
                        .and_then(|x| x.split_once('"'))
                        .unwrap_or_else(|| {
                            tail.split_at(
                                tail.find(|c: char| c.is_ascii_whitespace())
                                    .unwrap_or(tail.len()),
                            )
                        });
                    extra.push(value);
                    tail = rest;
                }
                // A candidate must add one distinct field per capture.
                // A duplicate name or a collision with the common prefix
                // leaves the result short, so try the next layout.
                let Some(fields) = formats.iter().find(|fields| {
                    fields.len() <= extra.len()
                        && fields
                            .iter()
                            .enumerate()
                            .all(|(i, k)| !row.contains_key(k) && !fields[..i].contains(k))
                }) else {
                    return reject();
                };
                for (name, value) in fields.iter().zip(extra) {
                    row.insert(name.clone(), value.into());
                }
            }
        }
        if let Some(parser) = &parser {
            let ua = row
                .get("agent")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let info = parser.parse(ua).unwrap_or_default();
            let mut fields = Row::from([
                ("name".into(), info.name.into()),
                ("category".into(), info.category.into()),
                ("os".into(), info.os.into()),
                ("os_version".into(), info.os_version.as_ref().into()),
                ("vendor".into(), info.vendor.into()),
                ("version".into(), info.version.into()),
            ]);
            for value in fields.values_mut() {
                if value.as_str() == Some("") {
                    *value = "UNKNOWN".into();
                }
            }
            row.insert("woothee".into(), fields.into());
        }
        json(out, &row)
    }))
}
