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

// The strict parser joins whitespace-separated words inside brackets or
// quotes before trying each layout. A trailing incomplete item does not
// invalidate an earlier, complete layout.
fn strict_apache(text: &str, formats: &[String]) -> Option<Row> {
    const FIELDS: [&str; 10] = [
        "rhost", "logname", "user", "datetime", "request", "status", "bytes", "referer", "agent",
        "duration",
    ];
    let mut tokens = Vec::with_capacity(FIELDS.len());
    let mut words = text.split_ascii_whitespace();
    while let Some(word) = words.next() {
        let mut item = word.to_owned();
        if let Some(close) = match word.as_bytes()[0] {
            b'"' => Some('"'),
            b'[' => Some(']'),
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
        if tokens.len() == FIELDS.len() {
            break;
        }
    }
    for format in formats {
        let (offset, count) = match format.as_str() {
            "common" => (0, 7),
            "vhost_common" => (1, 7),
            "combined" => (0, 9),
            "debug"
                if tokens
                    .get(9)
                    .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit())) =>
            {
                (0, 10)
            }
            _ => continue,
        };
        let Some(items) = tokens.get(offset..offset + count) else {
            continue;
        };
        let Some((date, clock)) = items[3].split_once(':') else {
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
        let request = items[4].as_str();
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
        let mut row: Row = FIELDS
            .into_iter()
            .zip(items)
            .map(|(k, v)| (k.into(), v.as_str().into()))
            .collect();
        if offset != 0 {
            row.insert("vhost".into(), tokens[0].as_str().into());
        }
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
        return Some(row);
    }
    None
}

pub fn parse(cmd: &str, args: &[String]) -> Option<Operation> {
    let mut strict = false;
    let mut verbose = false;
    let mut woothee = false;
    let ftp = cmd == "fromxferlog";
    let mut formats = Vec::new();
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
                if value.starts_with('[') {
                    // The Perl CLI accepts a Perl array literal, including
                    // single-quoted format names. Decode the literal subset
                    // directly, without evaluating arbitrary option text.
                    let Some(parsed) = formats_list(value) else {
                        let name = flag.trim_start_matches('-').to_string();
                        return Some(Box::new(move |_, _| {
                            eprintln!("eval of option {name} failed. syntax error at input");
                            Some(Flow::Exit(1))
                        }));
                    };
                    formats = parsed;
                } else if !matches!(value, "" | "0" | "1") {
                    return None;
                }
                match flag {
                    "--fast" => fast = value != "0",
                    "--strict" => strict = value != "0",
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
            if strict && formats.is_empty() {
                formats = ["debug", "combined", "common", "vhost_common"]
                    .map(String::from)
                    .to_vec();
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
            let Some(parsed) = strict_apache(text, &formats) else {
                return reject();
            };
            row = parsed;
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
                for name in ["referer", "agent", "duration"] {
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
                    extra.push((name, value));
                    tail = rest;
                }
                let width = if formats.is_empty() {
                    if extra.len() >= 2 {
                        2
                    } else {
                        0
                    }
                } else {
                    let Some(width) = formats.iter().find_map(|f| match f.as_str() {
                        "debug" if extra.len() >= 3 => Some(3),
                        "combined" if extra.len() >= 2 => Some(2),
                        "common" => Some(0),
                        _ => None,
                    }) else {
                        return reject();
                    };
                    width
                };
                for (name, value) in extra.into_iter().take(width) {
                    row.insert(name.into(), value.into());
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
