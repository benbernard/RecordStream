//! Common/combined HTTP access logs and FTP xferlog records.
use crate::{
    expr::Row,
    ordered::{json, Flow, Operation},
};
use regex::Regex;

pub fn parse(cmd: &str, args: &[String]) -> Option<Operation> {
    let mut strict = false;
    let mut formats = Vec::new();
    let re = match cmd {
        "fromapache" => {
            let mut fast = false;
            let mut it = args.iter().peekable();
            while let Some(opt) = it.next() {
                let (flag, value) = opt.split_once('=').unwrap_or((opt, ""));
                if flag == "--verbose" {
                    return None;
                }
                let value = if value.is_empty() && it.peek().is_some_and(|s| !s.starts_with('-')) {
                    it.next()?.as_str()
                } else {
                    value
                };
                if value.starts_with('[') {
                    formats = serde_json::from_str::<Vec<String>>(value).ok()?;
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
                return None;
            }
            r#"^(?:(?<vhost>\S+) )?(?<rhost>\S+) (?<logname>\S+) (?<user>\S+) \[(?<datetime>(?<date>[^:]+):(?<time>\S+) (?<timezone>[^\]]+))\] "(?<request>(?:\\.|[^"\\])*)" (?<status>\d+) (?<bytes>\d+|-)(?: "(?<referer>(?:\\.|[^"\\])*)" "(?<agent>(?:\\.|[^"\\])*)")?\s*$"#
        }
        "fromxferlog" if args.is_empty() => {
            r"^(?<day_name>\w+)\s+(?<month>\w+)\s+(?<day>\d+)\s+(?<current_time>[\d:]+)\s+(?<year>\d+)\s+(?<transfer_time>\d+)\s+(?<remote_host>\S+)\s+(?<file_size>\d+)\s+(?<filename>.+?)\s+(?<transfer_type>\S+)\s+(?<special_action_flag>\S+)\s+(?<direction>\S+)\s+(?<access_mode>\S+)\s+(?<username>\S+)\s+(?<service_name>\S+)\s+(?<authentication_method>\S+)\s+(?<authenticated_user_id>\S+)\s+(?<completion_status>\S+)\s*$"
        }
        _ => return None,
    };
    let re = Regex::new(re).ok()?;
    Some(Box::new(move |data, out| {
        let Some(line) = data else {
            return Some(Flow::Next);
        };
        // Unrecognized lines can still be meaningful to the original parser
        // (for example a combined log with a trailing field or a short xferlog).
        let caps = re.captures(std::str::from_utf8(line).ok()?)?;
        let mut row = Row::new();
        for k in re.capture_names().flatten() {
            if let Some(m) = caps.name(k) {
                let text = m.as_str();
                let value = if strict {
                    text.replace("\\\"", "\"").replace("\\\\", "\\")
                } else {
                    text.to_string()
                };
                row.insert(k.to_string(), value.into());
            }
        }
        if let Some(req) = row.get("request") {
            let format = format!(
                "{}{}",
                if row.contains_key("vhost") {
                    "vhost_"
                } else {
                    ""
                },
                if row.contains_key("agent") {
                    "combined"
                } else {
                    "common"
                }
            );
            if !formats.is_empty() && !formats.contains(&format) {
                return Some(Flow::Next);
            }
            let request = req.as_str()?.to_owned();
            if row.contains_key("vhost") && formats.is_empty() && !strict {
                return Some(Flow::Next);
            }
            let Some((method, rest)) = request.split_once(' ') else {
                return Some(Flow::Next);
            };
            let (path, proto) = rest.rsplit_once(' ')?;
            if !strict && path.contains(' ') {
                return Some(Flow::Next);
            }
            if !proto.starts_with("HTTP/") || path.is_empty() {
                return None;
            }
            for (k, v) in [("method", method), ("path", path), ("proto", proto)] {
                row.insert(k.into(), v.into());
            }
        }
        json(out, &row)
    }))
}
