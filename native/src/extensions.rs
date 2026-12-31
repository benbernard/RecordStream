//! TypeScript-only operations use JS property enumeration order and number formatting.
//! Shared operations use RecordStream's Perl value model instead.
use calamine::{open_workbook_auto, Data, Reader};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, SecondsFormat, TimeZone, Utc};
use regex::Regex;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

// With arbitrary-precision numbers serde_json uses a private map key when
// deserializing numbers. A user may have a literal field of that name,
// even in a nested record. In that case parse the keys as plain strings
// and copy number tokens directly. Keep the normal path for other inputs.
pub(crate) fn json_value(bytes: &[u8]) -> serde_json::Result<Value> {
    fn copy(node: &sonic_rs::Value, depth: usize) -> Option<Value> {
        use sonic_rs::{JsonContainerTrait, JsonValueTrait};
        let next = depth.checked_sub(1)?;
        if let Some(object) = node.as_object() {
            let mut map = serde_json::Map::new();
            for (key, child) in object {
                map.insert(key.to_owned(), copy(child, next)?);
            }
            Some(Value::Object(map))
        } else if let Some(array) = node.as_array() {
            array
                .iter()
                .map(|item| copy(item, next))
                .collect::<Option<_>>()
                .map(Value::Array)
        } else if let Some(raw) = node.as_raw_number() {
            raw.as_str().parse().ok().map(Value::Number)
        } else if let Some(s) = node.as_str() {
            Some(s.into())
        } else if let Some(b) = node.as_bool() {
            Some(b.into())
        } else {
            node.is_null().then_some(Value::Null)
        }
    }
    if memchr::memchr2(b'$', b'\\', bytes).is_some()
        && (memchr::memmem::find(bytes, b"$serde_json::private::Number").is_some()
            || memchr::memmem::find(bytes, b"\\u").is_some())
    {
        let mut de = sonic_rs::Deserializer::from_slice(bytes).use_rawnumber();
        if let Ok(node) = de.deserialize::<sonic_rs::Value>() {
            if de.end().is_ok() {
                if let Some(value) = copy(&node, 128) {
                    return Ok(value);
                }
            }
        }
    }
    serde_json::from_slice(bytes)
}

fn error(s: impl ToString) -> io::Error {
    io::Error::other(s.to_string())
}
pub fn js(n: f64) -> String {
    ryu_js::Buffer::new().format(n).to_owned()
}
fn index(s: &str) -> u32 {
    if s.len() > 1 && s.starts_with('0') {
        return u32::MAX;
    }
    s.parse().unwrap_or(u32::MAX)
}
// Match emit followed by json_value for another extension without
// serialising the object or rounding integer identifiers.
pub(crate) fn normalize(v: &mut Value) -> io::Result<()> {
    match v {
        Value::Object(m) => {
            if !m.keys().map(|key| index(key)).is_sorted() {
                let mut pairs: Vec<_> = std::mem::take(m).into_iter().collect();
                pairs.sort_by_key(|(key, _)| index(key));
                m.extend(pairs);
            }
            for item in m.values_mut() {
                normalize(item)?;
            }
        }
        Value::Array(a) => {
            for item in a {
                normalize(item)?;
            }
        }
        Value::Number(n) if n.as_str().contains(['.', 'e', 'E']) => {
            if let Some(value) = n.as_f64() {
                *n = js(value).parse().map_err(error)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn emit(v: &Value, w: &mut dyn Write) -> io::Result<()> {
    match v {
        Value::Array(a) => {
            w.write_all(b"[")?;
            for (i, v) in a.iter().enumerate() {
                if i != 0 {
                    w.write_all(b",")?;
                }
                emit(v, w)?;
            }
            w.write_all(b"]")
        }
        Value::Object(m) => {
            w.write_all(b"{")?;
            let mut pairs = m.iter().collect::<Vec<_>>();
            pairs.sort_by_key(|(k, _)| index(k));
            for (i, (k, v)) in pairs.into_iter().enumerate() {
                if i != 0 {
                    w.write_all(b",")?;
                }
                serde_json::to_writer(&mut *w, k)?;
                w.write_all(b":")?;
                emit(v, w)?;
            }
            w.write_all(b"}")
        }
        // An unrelated expansion or date conversion must not round an ID.
        Value::Number(n) if !n.as_str().contains(['.', 'e', 'E']) => write!(w, "{n}"),
        Value::Number(n) => match n.as_f64() {
            Some(value) => write!(w, "{}", js(value)),
            None => write!(w, "{n}"),
        },
        _ => Ok(serde_json::to_writer(w, v)?),
    }
}
fn parts(row: &Value, key: &str) -> Vec<String> {
    let fuzzy = key.starts_with('@');
    let mut fields = vec![String::new()];
    for c in key.strip_prefix('@').unwrap_or(key).chars() {
        let p = fields.last_mut().unwrap();
        if c == '/' {
            if !p.ends_with('\\') {
                fields.push(String::new());
                continue;
            }
            p.pop();
        }
        p.push(c);
    }
    if fuzzy {
        let mut cur = row;
        for k in &mut fields {
            if let Some(obj) = cur.as_object().filter(|o| !o.contains_key(k)) {
                let prefix = k.to_lowercase();
                let found = obj
                    .keys()
                    .filter(|n| n.to_lowercase().starts_with(&prefix))
                    .max()
                    .or_else(|| {
                        let re = Regex::new(&format!("(?i){k}")).ok()?;
                        obj.keys().filter(|n| re.is_match(n)).max()
                    });
                if let Some(name) = found {
                    *k = name.clone();
                }
            }
            cur = step(cur, k).unwrap_or(&Value::Null);
        }
    }
    fields
}
fn idx(k: &str) -> Option<usize> {
    k.strip_prefix('#')?.parse().ok()
}
fn step<'a>(v: &'a Value, k: &str) -> Option<&'a Value> {
    if v.is_array() {
        v.get(idx(k)?)
    } else {
        v.get(k)
    }
}
pub fn get<'a>(row: &'a Value, key: &str) -> Option<&'a Value> {
    parts(row, key).iter().try_fold(row, |v, k| step(v, k))
}
pub(crate) fn put(row: &mut Value, key: &str, value: Value) -> io::Result<()> {
    let path = parts(row, key);
    let mut v = row;
    for k in path {
        if let Some(i) = idx(&k).filter(|_| !v.is_object()) {
            if i > 1_000_000 {
                return Err(error("array index too large"));
            }
            if !v.is_array() {
                *v = json!([]);
            }
            let a = v.as_array_mut().unwrap();
            if a.len() <= i {
                a.resize(i + 1, Value::Null);
            }
            v = &mut a[i];
        } else {
            if !v.is_object() {
                *v = json!({});
            }
            v = &mut v[k];
        }
    }
    *v = value;
    Ok(())
}
fn expand(v: &mut Value, recurse: bool, depth: usize) {
    if depth > 128 {
        return;
    }
    if let Value::String(s) = v {
        let s = s.trim();
        if !(s.starts_with(['{', '[', '"']) || matches!(s, "true" | "false" | "null")) {
            return;
        }
        let Ok(new) = json_value(s.as_bytes()) else {
            return;
        };
        *v = new;
        if recurse {
            expand(v, true, depth + 1);
        }
    } else if recurse {
        match v {
            Value::Array(a) => a.iter_mut().for_each(|e| expand(e, true, depth + 1)),
            Value::Object(m) => m.values_mut().for_each(|e| expand(e, true, depth + 1)),
            _ => (),
        }
    }
}

struct InputFormat {
    re: Regex,
    codes: Vec<char>,
}
impl InputFormat {
    fn new(fmt: &str) -> io::Result<Self> {
        let mut pat = String::from("^");
        let mut codes = vec![];
        let mut it = fmt.chars();
        while let Some(c) = it.next() {
            if c != '%' {
                pat.push_str(&regex::escape(&c.to_string()));
                continue;
            }
            let d = it.next().unwrap_or('%');
            pat.push_str(match d {
                'Y' => r"([0-9]{4})",
                'y' => r"([0-9]{2})",
                'd' | 'm' | 'H' | 'I' | 'M' | 'S' => r"([0-9]{1,2})",
                'b' | 'B' => r"([a-zA-Z]+)",
                'p' => r"((?i:am|pm))",
                'z' => r"([+-][0-9]{2}:?[0-9]{2})",
                'Z' => r"(\S+)",
                _ => {
                    pat.push_str(&regex::escape(&d.to_string()));
                    continue;
                }
            });
            codes.push(d);
        }
        pat.push('$');
        Ok(Self {
            re: Regex::new(&pat).map_err(error)?,
            codes,
        })
    }
    fn parse(&self, s: &str) -> Option<DateTime<Utc>> {
        let caps = self.re.captures(s)?;
        let (mut y, mut m, mut d, mut h, mut min, mut sec) = (1970, 1, 1, 0, 0, 0);
        let mut pm = None;
        for (i, c) in self.codes.iter().enumerate() {
            let s = &caps[i + 1];
            match c {
                'Y' => y = s.parse().ok()?,
                'y' => y = 2000 + s.parse::<i32>().ok()?,
                'm' => m = s.parse().ok()?,
                'd' => d = s.parse().ok()?,
                'H' | 'I' => h = s.parse().ok()?,
                'M' => min = s.parse().ok()?,
                'S' => sec = s.parse().ok()?,
                'p' => pm = Some(s.eq_ignore_ascii_case("pm")),
                'b' | 'B' => {
                    m = [
                        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct",
                        "nov", "dec",
                    ]
                    .iter()
                    .position(|name| s.to_ascii_lowercase().starts_with(name))
                    .unwrap_or(0) as u32
                        + 1
                }
                _ => (),
            }
        }
        if let Some(pm) = pm {
            h = h % 12 + if pm { 12 } else { 0 };
        }
        let local = NaiveDate::from_ymd_opt(y, m, d)?.and_hms_opt(h, min, sec)?;
        Some(Local.from_local_datetime(&local).earliest()?.to_utc())
    }
}
/// Set when parsedate met a value that is not a date.
static UNPARSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn parse_date(s: &str) -> Option<DateTime<Utc>> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(s).or_else(|_| DateTime::parse_from_rfc2822(s)) {
        return Some(dt.to_utc());
    }
    // 24-12-25 is not the year 24: an ISO date has a four-digit year.
    if let Some(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .ok()
        .filter(|_| s.trim().find('-') == Some(4))
    {
        return Some(d.and_hms_opt(0, 0, 0)?.and_utc());
    }
    // The other forms JavaScript's Date accepts. A year or a year and a
    // month are UTC like a full ISO date, and a named zone is honored.
    let s = s.trim();
    // 12/25/24 is 2024 and 12/25/99 is 1999, as in JavaScript.
    let (date, rest) = s.split_once(' ').unwrap_or((s, ""));
    let expanded;
    let s = match date.rsplit_once('/') {
        Some((day, year))
            if year.len() == 2
                && year.bytes().all(|b| b.is_ascii_digit())
                && day.split('/').count() == 2
                && day.split('/').all(|n| n.len() <= 2) =>
        {
            let century = if year < "50" { "20" } else { "19" };
            expanded = format!("{day}/{century}{year}{}{rest}", if rest.is_empty() { "" } else { " " });
            expanded.as_str()
        }
        _ => s,
    };
    if s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit()) {
        return Some(NaiveDate::from_ymd_opt(s.parse().ok()?, 1, 1)?.and_hms_opt(0, 0, 0)?.and_utc());
    }
    // chrono reads the 2024 of "Dec 2024" as day 20 of the year 24. A year
    // is the four digits written in the text, or the text is not a date.
    let written = |year: i32| {
        let want = format!("{year:04}");
        s.split(|c: char| !c.is_ascii_digit()).any(|run| run == want)
    };
    use chrono::Datelike;
    let month = s.as_bytes();
    if month.len() == 7 && month[4] == b'-' && s.bytes().filter(u8::is_ascii_digit).count() == 6 {
        if let Ok(d) = NaiveDate::parse_from_str(&format!("{s}-01"), "%Y-%m-%d") {
            return Some(d.and_hms_opt(0, 0, 0)?.and_utc());
        }
    }
    for f in [
        "%Y-%m-%dT%H:%M:%S%.f%z",
        "%Y-%m-%d %H:%M:%S%.f%z",
        "%Y-%m-%d %H:%M:%S%.f %z",
        "%Y-%m-%dT%H:%M%z",
        "%a %b %d %H:%M:%S %Y %z",
        "%a %b %d %Y %H:%M:%S GMT%z",
    ] {
        if let Some(dt) = DateTime::parse_from_str(s, f).ok().filter(|d| written(d.year())) {
            return Some(dt.to_utc());
        }
    }
    let universal = ["Z", " Z", " UTC", " GMT", " UT"]
        .iter()
        .find_map(|zone| s.strip_suffix(zone));
    let times = [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
        "%m/%d/%Y %H:%M:%S",
        "%m/%d/%Y %H:%M",
        "%m/%d/%Y %I:%M:%S %p",
        "%m/%d/%Y %I:%M %p",
        "%Y/%m/%d %H:%M:%S",
        "%Y/%m/%d %H:%M",
        "%b %d, %Y %H:%M:%S",
        "%b %d, %Y %H:%M",
        "%B %d, %Y %H:%M:%S",
        "%b %d %Y %H:%M:%S",
        "%d %b %Y %H:%M:%S",
        "%d %B %Y %H:%M:%S",
        "%a %b %d %H:%M:%S %Y",
        "%a, %d %b %Y %H:%M:%S",
    ];
    let dates = [
        "%m/%d/%Y", "%b %d, %Y", "%B %d, %Y", "%Y/%m/%d", "%b %d %Y", "%B %d %Y", "%d %b %Y",
        "%d %B %Y",
    ];
    if let Some(text) = universal {
        for f in times {
            if let Some(d) =
                NaiveDateTime::parse_from_str(text, f).ok().filter(|d| written(d.year()))
            {
                return Some(d.and_utc());
            }
        }
        for f in dates {
            if let Some(d) = NaiveDate::parse_from_str(text, f).ok().filter(|d| written(d.year())) {
                return Some(d.and_hms_opt(0, 0, 0)?.and_utc());
            }
        }
    }
    for f in times {
        if let Some(d) = NaiveDateTime::parse_from_str(s, f).ok().filter(|d| written(d.year())) {
            return Some(Local.from_local_datetime(&d).earliest()?.to_utc());
        }
    }
    // A month and a year is the first of that month: Dec 2024.
    let first = format!("1 {s}");
    let months = ["%d %b %Y", "%d %B %Y"]
        .iter()
        .filter(|_| s.split_whitespace().count() == 2)
        .filter_map(|f| NaiveDate::parse_from_str(&first, f).ok());
    for d in dates
        .iter()
        .filter_map(|f| NaiveDate::parse_from_str(s, f).ok())
        .chain(months)
    {
        if written(d.year()) {
            return Some(
                Local
                    .from_local_datetime(&d.and_hms_opt(0, 0, 0)?)
                    .earliest()?
                    .to_utc(),
            );
        }
    }
    None
}
fn format_date(dt: DateTime<Utc>, fmt: &str, zone: Option<chrono_tz::Tz>) -> String {
    let d = zone.map_or_else(
        || dt.with_timezone(&Local).naive_local(),
        |z| dt.with_timezone(&z).naive_local(),
    );
    let mut chars = fmt.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let c = chars.next().unwrap_or('%');
        if c == 's' {
            out.push_str(
                &Local
                    .from_local_datetime(&d)
                    .earliest()
                    .map_or(dt.timestamp(), |t| t.timestamp())
                    .to_string(),
            );
        } else if "YymdHIMSbBap%".contains(c) {
            out.push_str(&d.format(&format!("%{c}")).to_string());
        } else {
            out.push('%');
            out.push(c);
        }
    }
    out
}
#[derive(Default)]
struct Options {
    fields: Vec<String>,
    files: Vec<String>,
    sheet: Option<String>,
    all: bool,
    no_header: bool,
    recursive: bool,
    output: Option<String>,
    input_format: Option<InputFormat>,
    output_format: Option<String>,
    zone: Option<chrono_tz::Tz>,
    epoch: bool,
    output_epoch: bool,
}
fn xls(o: &Options, mut send: impl FnMut(Value) -> io::Result<()>) -> io::Result<()> {
    if o.files.is_empty() {
        return Err(error("fromxls requires at least one file argument"));
    }
    for path in &o.files {
        let mut book = open_workbook_auto(path).map_err(error)?;
        let mut names = book.sheet_names();
        if !o.all {
            if let Some(s) = &o.sheet {
                names = vec![s.clone()];
            } else {
                names.truncate(1);
            }
        }
        for name in names {
            let range = book
                .worksheet_range(&name)
                .map_err(|_| error(format!("Sheet '{name}' not found in {path}")))?;
            let offset = range.start().map_or(0, |(_, c)| c as usize);
            let mut fields = o.fields.clone();
            let mut header = !o.no_header && fields.is_empty();
            for cells in range.rows() {
                let Some(last) = cells.iter().rposition(|c| !matches!(c, Data::Empty)) else {
                    continue;
                };
                let mut vals = vec![String::new(); offset];
                for c in &cells[..=last] {
                    vals.push(match c {
                        Data::DateTime(d) => d
                            .as_datetime()
                            .map(|dt| dt.and_utc().to_rfc3339_opts(SecondsFormat::Millis, true))
                            .unwrap_or_default(),
                        Data::Float(n) => js(*n),
                        _ => c.to_string(),
                    });
                }
                if header {
                    fields = vals.iter().map(|s| s.trim().to_string()).collect();
                    header = false;
                    continue;
                }
                if vals.iter().all(|s| s.trim().is_empty()) {
                    continue;
                }
                let mut row = json!({});
                for (i, s) in vals.into_iter().enumerate() {
                    let n = s.trim().parse::<f64>().ok().filter(|n| n.is_finite());
                    let value = if !s.is_empty() && s.trim().is_empty() {
                        json!(0)
                    } else {
                        n.map_or(Value::String(s), Value::from)
                    };
                    put(&mut row, fields.get(i).unwrap_or(&i.to_string()), value)?;
                }
                if o.all {
                    row["sheet"] = json!(name);
                }
                send(row)?;
            }
        }
    }
    Ok(())
}
pub fn records(
    files: &[String],
    mut process: impl FnMut(Value) -> io::Result<()>,
) -> io::Result<()> {
    let stdin = io::stdin();
    let default = ["-".to_string()];
    for path in if files.is_empty() {
        &default[..]
    } else {
        files
    } {
        let input: Box<dyn BufRead> = if path == "-" {
            Box::new(stdin.lock())
        } else {
            Box::new(io::BufReader::new(std::fs::File::open(path)?))
        };
        for (number, line) in input.lines().enumerate() {
            let line = line?;
            match json_value(line.as_bytes()) {
                Ok(v @ Value::Object(_)) => process(v)?,
                _ if line.trim().is_empty() => {}
                // A chart or conversion of part of the input looks complete.
                _ => {
                    return Err(error(format!(
                        "malformed JSON record on line {}",
                        number + 1
                    )))
                }
            }
        }
    }
    Ok(())
}
fn parse_options(cmd: &str, flags: &[String]) -> io::Result<Options> {
    let mut o = Options::default();
    let mut args = flags.iter();
    while let Some(arg) = args.next() {
        let (flag, mut inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(a, b)| (a, Some(b)));
        let mut value = || {
            inline
                .take()
                .or_else(|| args.next().map(String::as_str))
                .ok_or_else(|| error(format!("Missing argument to {flag}")))
        };
        match (cmd, flag) {
            ("fromxls", "-k" | "--key" | "-f" | "--field") => {
                o.fields.extend(value()?.split(',').map(str::to_string))
            }
            ("fromxls", "--sheet" | "-s") => o.sheet = Some(value()?.into()),
            ("fromxls", "--no-header" | "-n") => o.no_header = true,
            ("fromxls", "--all-sheets") => o.all = true,
            ("expandjson", "-r" | "--recursive") => o.recursive = true,
            (_, "--key" | "-k") => o.fields.push(value()?.into()),
            ("parsedate", "--output" | "-o") => o.output = Some(value()?.into()),
            ("parsedate", "--epoch" | "-e") => o.epoch = true,
            ("parsedate", "--output-epoch" | "-E") => o.output_epoch = true,
            ("parsedate", "--format" | "-f") => o.input_format = Some(InputFormat::new(value()?)?),
            ("parsedate", "--output-format" | "-F") => o.output_format = Some(value()?.into()),
            ("parsedate", "--timezone" | "-z") => o.zone = Some(value()?.parse().map_err(error)?),
            (_, "--") => {
                o.files.extend(args.cloned());
                break;
            }
            _ if flag.starts_with('-') && flag != "-" => {
                return Err(error(format!("Unknown option: {flag}")))
            }
            _ => o.files.push(arg.clone()),
        }
    }
    Ok(o)
}

pub(crate) fn input_files(cmd: &str, flags: &[String]) -> io::Result<Vec<String>> {
    Ok(parse_options(cmd, flags)?.files)
}

pub(crate) fn spreadsheet(
    flags: &[String],
    send: impl FnMut(Value) -> io::Result<()>,
) -> io::Result<()> {
    xls(&parse_options("fromxls", flags)?, send)
}

pub(crate) struct Transform {
    cmd: String,
    options: Options,
}
impl Transform {
    pub(crate) fn stdin_only(cmd: &str, flags: &[String]) -> Option<Self> {
        let options = parse_options(cmd, flags).ok()?;
        if !options.files.is_empty()
            || cmd == "parsedate" && options.fields.last().is_none_or(String::is_empty)
        {
            return None;
        }
        Some(Self {
            cmd: cmd.into(),
            options,
        })
    }
    pub(crate) fn apply(&self, row: Value) -> io::Result<Value> {
        transform(&self.cmd, &self.options, row)
    }
}
pub(crate) fn write(v: &Value, out: &mut dyn Write) -> io::Result<()> {
    emit(v, out)?;
    writeln!(out)
}

fn transform(cmd: &str, o: &Options, mut row: Value) -> io::Result<Value> {
    if cmd == "expandjson" {
        if o.fields.is_empty() {
            for v in row
                .as_object_mut()
                .unwrap()
                .values_mut()
                .filter(|v| v.is_string())
            {
                expand(v, o.recursive, 0);
            }
        } else {
            for key in &o.fields {
                if let Some(mut v @ Value::String(_)) = get(&row, key).cloned() {
                    expand(&mut v, o.recursive, 0);
                    put(&mut row, key, v)?;
                }
            }
        }
    } else {
        let k = o.fields.last().unwrap();
        if let Some(v) = get(&row, k).filter(|v| !v.is_null() && v.as_str() != Some("")) {
            let s = v
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| v.to_string());
            // The TS CLI catches per-record errors and continues with the next record.
            let dt = if o.epoch {
                s.trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .and_then(|n| DateTime::from_timestamp_millis((n * 1000.) as i64))
            } else if let Some(f) = &o.input_format {
                f.parse(&s)
            } else {
                parse_date(&s)
            };
            // TypeScript raises this error and its command loop then
            // drops the record without a word. Keep the record, name
            // the value, and report the failure in the exit status.
            if let Some(dt) = dt {
                let result = if o.output_epoch {
                    json!(dt.timestamp())
                } else if let Some(fmt) = &o.output_format {
                    json!(format_date(dt, fmt, o.zone))
                } else {
                    json!(dt.to_rfc3339_opts(SecondsFormat::Millis, true))
                };
                put(
                    &mut row,
                    o.output
                        .as_deref()
                        .unwrap_or(&format!("parsed_{}", k.replace('/', "_"))),
                    result,
                )?;
            } else {
                eprintln!("Cannot parse date from key '{k}', value: {s}");
                UNPARSED.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
    Ok(row)
}
pub fn run(cmd: &str, flags: &[String], out: &mut dyn Write) -> io::Result<i32> {
    let o = parse_options(cmd, flags)?;
    if cmd == "fromxls" {
        xls(&o, |row| write(&row, out))?;
        return Ok(0);
    }
    if cmd == "parsedate" && o.fields.last().is_none_or(String::is_empty) {
        return Err(error("Must specify --key"));
    }
    records(&o.files, |row| write(&transform(cmd, &o, row)?, out))?;
    Ok(exit())
}
pub(crate) fn exit() -> i32 {
    i32::from(UNPARSED.load(std::sync::atomic::Ordering::Relaxed))
}
