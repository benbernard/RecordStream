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

pub fn parse(cmd: &str, args: &[String]) -> Option<Operation> {
    let mut strict = false;
    let mut verbose = false;
    let mut woothee = false;
    let ftp = cmd == "fromxferlog";
    let mut formats = Vec::new();
    let apache;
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
            if strict {
                let extra = if formats.iter().any(|f| f == "common" || f == "vhost_common") {
                    r"|\s+.*"
                } else {
                    ""
                };
                apache = format!(
                    r#"^(?:(?<vhost>\S+) )?(?<rhost>\S+) (?<logname>\S+) (?<user>\S+) \[(?<datetime>(?<date>[^:]+):(?<time>\S+) (?<timezone>[^\]]+))\] "(?<request>(?:\\.|[^"\\])*)" (?<status>\d+) (?<bytes>\d+|-)(?: "(?<referer>(?:\\.|[^"\\])*)" "(?<agent>(?:\\.|[^"\\])*)"(?:\s+.*)?{extra})?\s*$"#
                );
            } else {
                // Fast format recognizes a prefix. Protocol is optional,
                // status and byte count are tokens, and each additional
                // field can independently be bare or double quoted.
                apache = r#"^(?<rhost>\S*)\s+(?<logname>\S*)\s+(?<user>\S*)\s+\[(?<datetime>(?<date>[^: ]+):(?<time>[^ ]+) (?<timezone>[-+0-9]+))\]\s+"(?<request>(?<method>\S+) (?<path>\S+)(?: (?<proto>[^\s"]*))?)"\s+(?<status>\S+)\s+(?<bytes>\S*)"#.to_owned();
            }
            apache.as_str()
        }
        "fromxferlog" if args.is_empty() => {
            r"^(?<day_name>\w+)\s+(?<month>\w+)\s+(?<day>\d+)\s+(?<current_time>[\d:]+)\s+(?<year>\d+)\s+(?<transfer_time>\d+)\s+(?<remote_host>\S+)\s+(?<file_size>\d+)\s+(?<filename>.+?)\s+(?<transfer_type>\S+)\s+(?<special_action_flag>\S+)\s+(?<direction>\S+)\s+(?<access_mode>\S+)\s+(?<username>\S+)\s+(?<service_name>\S+)\s+(?<authentication_method>\S+)\s+(?<authenticated_user_id>\S+)\s+(?<completion_status>\S+)\s*$"
        }
        _ => return None,
    };
    let re = Regex::new(re).ok()?;
    let whitespace = strict.then(|| Regex::new(r"[ \t\r\n\x0B\x0C]+").unwrap());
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
        // The strict parser splits on whitespace and joins quoted or
        // bracketed components with exactly one space.
        let normalized;
        let text = if let Some(whitespace) = &whitespace {
            normalized = whitespace.replace_all(
                text.trim_start_matches(|c: char| c.is_ascii_whitespace()),
                " ",
            );
            normalized.as_ref()
        } else {
            text
        };
        let reject = || {
            if verbose {
                eprintln!("unknown format: {text}");
            }
            Some(Flow::Next)
        };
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
                let value = if strict {
                    text.replace("\\\"", "\"")
                } else {
                    text.to_string()
                };
                row.insert(k.to_string(), value.into());
            }
        }
        if !ftp && !strict {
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
        } else if strict {
            let request = row.get("request")?.as_str()?.to_owned();
            if !formats.is_empty() {
                // The first matching format wins. A common-format
                // parser consumes just the prefix of a combined log.
                let (common, combined) = if row.contains_key("vhost") {
                    ("vhost_common", "vhost_combined")
                } else {
                    ("common", "combined")
                };
                let Some(format) = formats
                    .iter()
                    .find(|s| *s == common || (*s == combined && row.contains_key("agent")))
                else {
                    return reject();
                };
                if format == common {
                    row.remove("referer");
                    row.remove("agent");
                }
            }
            let (method, path, proto) = {
                // Apache::Log::Parser strips only a final HTTP/d.d token.
                // All other suffixes remain part of the request path.
                let (req, proto) = request
                    .rsplit_once(' ')
                    .filter(|(_, v)| {
                        matches!(
                            v.strip_prefix("HTTP/").map(str::as_bytes),
                            Some([b'0'..=b'9', b'.', b'0'..=b'9'])
                        )
                    })
                    .map_or((request.as_str(), None), |(req, proto)| (req, Some(proto)));
                let Some((method, path)) = req.split_once(char::is_whitespace) else {
                    return reject();
                };
                (method, path.trim_start(), proto)
            };
            row.insert("method".into(), method.into());
            row.insert("path".into(), path.into());
            row.insert("proto".into(), proto.into());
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
