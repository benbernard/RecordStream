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
            // Fast mode stops at the next quote even if the user
            // agent contains an unescaped quote followed by more text.
            let agent = if strict {
                r#"(?<agent>(?:\\.|[^"\\])*)"(?:\s+.*)?"#
            } else {
                r#"(?<agent>[^"]*)".*"#
            };
            // A combined log can append timing or proxy fields. The
            // default fast parser also accepts a common-log prefix.
            let extra = if strict && !formats.iter().any(|f| f == "common" || f == "vhost_common") {
                ""
            } else {
                r"|\s+.*"
            };
            apache = format!(
                r#"^(?:(?<vhost>\S+) )?(?<rhost>\S+) (?<logname>\S+) (?<user>\S+) \[(?<datetime>(?<date>[^:]+):(?<time>\S+) (?<timezone>[^\]]+))\] "(?<request>(?:\\.|[^"\\])*)" (?<status>\d+) (?<bytes>\d+|-)(?: "(?<referer>(?:\\.|[^"\\])*)" "{agent}{extra})?\s*$"#
            );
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
        if !strict {
            // Apache::LogRegex's fast parser cuts at the first double
            // quote even if escaped. Strict mode above honors escapes.
            if let Some((left, right)) = row
                .get("referer")
                .and_then(|v| v.as_str())
                .and_then(|s| s.split_once('"'))
            {
                let (referer, agent) = (left.to_string(), format!("{right}\""));
                row.insert("referer".into(), referer.into());
                row.insert("agent".into(), agent.into());
            }
        }
        if let Some(request) = row
            .get("request")
            .and_then(|r| r.as_str())
            .map(str::to_owned)
        {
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
            if row.contains_key("vhost") && formats.is_empty() && !strict {
                return reject();
            }
            let (method, path, proto) = if strict {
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
            } else {
                let Some((method, rest)) = request.split_once(' ') else {
                    return reject();
                };
                let Some((path, proto)) = rest.rsplit_once(' ') else {
                    return reject();
                };
                if path.contains(' ') || !proto.starts_with("HTTP/") || path.is_empty() {
                    return reject();
                }
                (method, path, Some(proto))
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
