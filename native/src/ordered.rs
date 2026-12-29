//! Stateful streaming operations retain only operation state and the current line.
use crate::value::Value;
use crate::{
    expr::{scalar, truth, Expr, Row},
    stream::decode,
};
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
};

pub enum Flow {
    Next,
    Exit(i32),
}
pub type Operation = Box<dyn FnMut(Option<&[u8]>, &mut Vec<u8>) -> Option<Flow>>;
pub fn json(out: &mut Vec<u8>, row: &Row) -> Option<Flow> {
    crate::value::write_row(out, row).ok()?;
    out.push(10);
    Some(Flow::Next)
}

pub fn run(op: Operation, args: &[String], out: &mut impl Write) -> io::Result<i32> {
    resume(op, args, out, io::stdin())
}

pub fn resume(
    mut op: impl FnMut(Option<&[u8]>, &mut Vec<u8>) -> Option<Flow>,
    args: &[String],
    out: &mut impl Write,
    source: impl Read + Send + 'static,
) -> io::Result<i32> {
    let mut input = BufReader::with_capacity(128 * 1024, source);
    if input.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
        input.consume(3);
    }
    let mut line = Vec::new();
    let mut bytes = Vec::new();
    let mut line_no = 0;
    loop {
        line_no += 1;
        line.clear();
        crate::stream::before_line(&input, out)?;
        let eof = input.read_until(10, &mut line)? == 0;
        if simdutf8::basic::from_utf8(&line).is_err() {
            eprintln!("recs: input is not valid UTF-8");
            return Ok(2);
        }
        bytes.clear();
        let data = (!eof).then(|| line.strip_suffix(b"\n").unwrap_or(&line));
        // Text::CSV_XS needs a record terminator after a closing
        // quote. Keep an unterminated physical line distinct from LF.
        let unterminated = args[0] == "fromcsv"
            && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
            && !*crate::value::PURE
            && !eof
            && !line.ends_with(b"\n")
            && (line.ends_with(b"\r")
                || (line.ends_with(b"\"")
                    && !args.iter().any(|s| s == "--quote" || s == "--escape")));
        let Some(flow) = (!unterminated).then(|| op(data, &mut bytes)).flatten() else {
            if matches!(
                args[0].as_str(),
                "fromcsv" | "fromsplit" | "fromre" | "frommultire" | "fromkv"
            ) {
                if args[0] == "fromcsv" {
                    let pos = line.iter().position(|c| *c == b'"').unwrap_or(0) + 1;
                    eprintln!("fromcsv: parse error: invalid quote, roughly at position {pos}, line {line_no}, file NONE");
                } else {
                    eprintln!("invalid input for {}", args[0]);
                }
                return Ok(255);
            }
            return Ok(crate::json::invalid(
                &line,
                crate::arguments::fast_options(&args[1..]).is_some(),
            ));
        };
        out.write_all(&bytes)?;
        if let Flow::Exit(code) = flow {
            return Ok(code);
        }
        if eof {
            return Ok(0);
        }
    }
}

fn options(args: &[String]) -> Vec<String> {
    args.iter()
        .flat_map(|a| {
            if a.starts_with("--") {
                if let Some((flag, v)) = a.split_once('=') {
                    return vec![flag.to_owned(), v.to_owned()];
                }
            }
            vec![a.clone()]
        })
        .collect()
}

fn select(args: &[String]) -> Option<Vec<String>> {
    let mut names = vec![];
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        if !matches!(flag.as_str(), "-k" | "--key" | "--keys") {
            return None;
        }
        names.extend(args.next()?.split(',').map(str::to_owned));
    }
    Some(names)
}

fn flatten(row: &mut Row, name: String, value: Value, depth: i32, sep: &str) -> Option<()> {
    if depth != 0 {
        match value {
            Value::Object(obj) => {
                for (k, v) in obj {
                    flatten(
                        row,
                        format!("{name}{sep}{k}"),
                        v,
                        depth.saturating_sub(1),
                        sep,
                    )?;
                }
                return Some(());
            }
            Value::Array(arr) => {
                for (i, v) in arr.into_iter().enumerate() {
                    flatten(
                        row,
                        format!("{name}{sep}{i}"),
                        v,
                        depth.saturating_sub(1),
                        sep,
                    )?;
                }
                return Some(());
            }
            _ => {}
        }
    }
    let name = crate::expr::chain_alias(&name).unwrap_or(name);
    *crate::expr::path_mut(row, &name)? = value;
    Some(())
}

fn transform(args: &[String]) -> Option<Operation> {
    let mut depth = 1;
    let mut sep = String::from("-");
    let mut fields = vec![];
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let arg = it.next()?;
        match flag.as_str() {
            "--depth" => depth = arg.parse().ok()?,
            "--separator" => sep = arg.clone(),
            f => {
                let depth = match f {
                    "--key" | "-k" | "--field" | "-f" => depth,
                    "--deep" => -1,
                    _ => {
                        let n = f.strip_prefix('-')?.parse::<i32>().ok()?;
                        if !(1..=9).contains(&n) {
                            return None;
                        }
                        n
                    }
                };
                fields.push((arg.clone(), depth, None));
            }
        }
    }
    Some(records(move |mut row, out| {
        // Each option owns a key group. Bind it to the first record as
        // modified by the options before it, then reuse that binding.
        for (spec, d, bound) in &mut fields {
            if bound.is_none() {
                *bound = Some(crate::groups::select(spec, &mut row).ok()?);
            }
            for k in bound.as_ref()? {
                let val = if let Some((parent, leaf)) = k.rsplit_once('/') {
                    if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                        if let Err(e) = crate::groups::container_exists(&row, k) {
                            eprintln!("{e}");
                            return Some(Flow::Exit(255));
                        }
                    }
                    let node = crate::expr::path_mut(&mut row, parent)?;
                    if node.is_null() {
                        *node = Row::new().into();
                    }
                    let Some(obj) = node.as_object_mut() else {
                        eprintln!("Cannot flatten into non-hash reference, skipping spec {k}");
                        continue;
                    };
                    obj.remove(leaf)
                } else {
                    row.remove(k)
                };
                flatten(&mut row, k.clone(), val.unwrap_or(Value::Null), *d, &sep)?;
            }
        }
        json(out, &row)
    }))
}

fn records(mut apply: impl FnMut(Row, &mut Vec<u8>) -> Option<Flow> + 'static) -> Operation {
    Box::new(move |line, out| match line {
        Some(data) => apply(decode(data, false)?, out),
        None => Some(Flow::Next),
    })
}

fn top(args: &[String]) -> Option<Operation> {
    let mut n = 10;
    let mut fields = vec![];
    let mut sep = String::from("9t%7Oz%]");
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--key" | "-k" => fields.push(it.next()?.clone()),
            "--topn" | "-n" => n = it.next()?.parse::<i64>().ok()?,
            "--delimiter" => sep = it.next()?.clone(),
            _ => return None,
        }
    }
    if n == 0 {
        return None;
    }
    let mut seen = HashMap::new();
    let spec = fields.join(",");
    let mut bound = false;
    Some(records(move |mut row, out| {
        if !bound {
            fields = if spec.is_empty() {
                vec![]
            } else {
                let selected = match crate::groups::select(&spec, &mut row) {
                    Ok(keys) => keys,
                    Err(e) => {
                        eprintln!("{e}");
                        return Some(Flow::Exit(255));
                    }
                };
                selected
            };
            bind_group_names(&mut fields, &mut row)?;
            bound = true;
        }
        let mut group = String::new();
        let mut reference = false;
        for k in &fields {
            let value = crate::expr::path_mut(&mut row, k)?;
            if value.is_null() {
                eprintln!("Use of uninitialized value in concatenation (.) or string");
            }
            reference |= matches!(value, Value::Object(_) | Value::Array(_));
            let str_value = value.text();
            group.push_str(&str_value);
            if *crate::value::PURE && matches!(value, Value::Number(crate::value::Number::Int(_))) {
                *value = str_value.into();
            }
            group.push_str(&sep);
        }
        // Each record owns fresh references. Reusing an allocation
        // must not suppress a later group, even with identical contents.
        let position = if reference && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
        {
            1
        } else {
            let count = seen.entry(group).or_insert(0i64);
            *count += 1;
            *count
        };
        if position <= n {
            json(out, &row)?;
        }
        Some(Flow::Next)
    }))
}

// KeyGroups probes a literal on the first row before returning
// the path cached by an earlier in-memory snippet.
fn bind_group_names(names: &mut [String], row: &mut Row) -> Option<()> {
    for name in names {
        if let Some(resolved) = crate::expr::chain_alias(name) {
            crate::expr::path_mut(row, name)?;
            *name = resolved;
        } else {
            crate::expr::bind_chain_key(name, name);
        }
    }
    Some(())
}

fn delta(args: &[String]) -> Option<Operation> {
    let mut fields = select(args)?;
    if fields.is_empty() {
        return None;
    }
    let mut previous: Option<Row> = None;
    Some(records(move |mut row, out| {
        if previous.is_none() {
            fields = crate::groups::select(&fields.join(","), &mut row).ok()?;
            bind_group_names(&mut fields, &mut row)?;
        }
        if let Some(mut last) = previous.take() {
            for k in &fields {
                let next = crate::expr::path_mut(&mut row, k)?;
                let old = crate::expr::path_mut(&mut last, k)?;
                *old = if truth(next) && truth(old) {
                    crate::expr::numeric(next)
                        .math(crate::expr::numeric(old), "-")?
                        .into()
                } else {
                    Value::Null
                };
            }
            json(out, &last)?;
        }
        previous = Some(row);
        Some(Flow::Next)
    }))
}

fn duration(s: &str) -> Option<i64> {
    if let Ok(x) = s.parse::<i64>() {
        return Some(x);
    }
    let mut rest = s.trim();
    let mut total = 0_i64;
    while !rest.is_empty() {
        let split = rest.find(|c: char| !c.is_ascii_digit())?;
        let n = rest[..split].parse::<i64>().ok()?;
        rest = rest[split..].trim_start();
        let unit = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let scale = match rest[..unit].to_ascii_lowercase().trim_end_matches('s') {
            "" | "second" | "sec" => 1,
            "m" | "min" | "minute" => 60,
            "h" | "hr" | "hour" => 3600,
            "d" | "day" => 86400,
            "w" | "week" => 604800,
            _ => return None,
        };
        total = total.checked_add(n.checked_mul(scale)?)?;
        rest = rest[unit..].trim_start();
    }
    Some(total)
}
pub fn timestamp(text: &str) -> Option<i64> {
    use chrono::{DateTime, NaiveDate, NaiveDateTime};
    if let Ok(d) =
        DateTime::parse_from_rfc3339(text).or_else(|_| DateTime::parse_from_rfc2822(text))
    {
        return Some(d.timestamp());
    }
    use chrono::{Datelike, Local, TimeZone};
    // Date::Manip DM5 interprets these abbreviations as fixed offsets,
    // independently of whether that locale observes DST on this date.
    let mut raw = text.trim();
    let mut offset = None;
    if let Some((prefix, zone)) = raw.rsplit_once(' ') {
        offset = match zone.to_ascii_uppercase().as_str() {
            "UTC" | "GMT" | "UT" => Some(0),
            "EST" | "CDT" => Some(-5),
            "EDT" => Some(-4),
            "CST" | "MDT" => Some(-6),
            "MST" | "PDT" => Some(-7),
            "PST" => Some(-8),
            "CET" | "BST" => Some(1),
            "CEST" | "EET" => Some(2),
            "EEST" => Some(3),
            "JST" => Some(9),
            _ => None,
        };
        if offset.is_some() {
            raw = prefix.trim_end();
        }
    }
    if raw.ends_with('Z') && raw.contains('T') {
        raw = &raw[..raw.len() - 1];
        offset = Some(0);
    }
    let wall_time = |t: NaiveDateTime| match offset {
        Some(h) => Some(t.and_utc().timestamp() - h * 3600),
        None => Local
            .from_local_datetime(&t)
            .earliest()
            .map(|t| t.timestamp()),
    };
    static ORDINAL: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(\d)(?:st|nd|rd|th)\b").unwrap());
    let fixed = ORDINAL.replace_all(raw, "$1");
    // Chrono requires a minute component for a clock time.
    static CLOCK: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i) ([0-9]{1,2})(am|pm)$").unwrap());
    let with_minutes = CLOCK.replace(&fixed, " $1:00$2");
    let raw = with_minutes.as_ref();
    // Only exact midnight can use hour 24.
    for suffix in [" 24:00:00", " 24:00", "T24:00:00", "T24:00"] {
        if let Some(day) = raw.strip_suffix(suffix) {
            let date = NaiveDate::parse_from_str(day, "%Y-%m-%d")
                .ok()?
                .succ_opt()?;
            return wall_time(date.and_hms_opt(0, 0, 0)?);
        }
    }
    for fmt in ["%Y-%m-%d %H:%M:%S%.f %z", "%Y-%m-%d %H:%M %z"] {
        if let Ok(t) = DateTime::parse_from_str(raw, fmt) {
            return Some(t.timestamp());
        }
    }
    // The Apache log parser in the reference takes the wall time from
    // the date prefix and discards the trailing offset.
    if let Ok(t) = DateTime::parse_from_str(raw, "%d/%b/%Y:%H:%M:%S %z") {
        return wall_time(t.naive_local());
    }
    for fmt in [
        "%Y/%m/%d %H:%M:%S%.f",
        "%Y/%m/%d %H:%M",
        "%m/%d/%Y %I:%M %p",
        "%m/%d/%Y %H:%M",
        "%b %d %H:%M:%S %Y",
        "%H:%M:%S %d %b %Y",
        "%H:%M %d %b %Y",
        "%Y%m%dT%H%M%S",
        "%Y-%m-%dT%H%M%S",
        "%B %d, %Y %H:%M:%S",
        "%B %d %Y %H:%M:%S",
        "%B %d %Y %I:%M%P",
        "%Y %b %d %H:%M:%S",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M",
        "%Y-%m-%d %I:%M %p",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%d %b %Y %H:%M",
        "%d %b %Y %H:%M:%S",
        "%b %d %Y %H:%M",
        "%b %d %Y %H:%M:%S",
        "%m/%d/%Y %H:%M:%S",
        "%d/%b/%Y:%H:%M:%S",
        "%a %b %d %H:%M:%S %Y",
    ] {
        if let Ok(t) = NaiveDateTime::parse_from_str(raw, fmt) {
            return wall_time(t);
        }
    }
    for fmt in [
        "%Y-%m-%d",
        "%Y%m%d",
        "%Y/%m/%d",
        "%b %d %Y",
        "%d %b %Y",
        "%B %d, %Y",
        "%A, %B %d, %Y",
        "%G-W%V-%u",
    ] {
        if let Ok(date) = NaiveDate::parse_from_str(raw, fmt) {
            return wall_time(date.and_hms_opt(0, 0, 0)?);
        }
    }
    // Date::Manip recognizes month/day with a period or slash. Omitting
    // the year uses the local calendar year, even for a JSON decimal.
    let mut fields = raw.split(['.', '/']);
    let month = fields.next()?.parse().ok()?;
    let day = fields.next()?.parse().ok()?;
    let year = match fields.next() {
        Some(s) if s.len() == 4 && fields.next().is_none() => s.parse().ok()?,
        None => Local::now().year(),
        _ => return None,
    };
    wall_time(NaiveDate::from_ymd_opt(year, month, day)?.and_hms_opt(0, 0, 0)?)
}
fn normalize(args: &[String]) -> Option<Operation> {
    let (mut epoch, mut strict, mut field, mut threshold) = (false, false, None, None);
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "-e" | "--epoch" => epoch = true,
            "-s" | "--strict" => strict = true,
            "-k" | "--key" => field = Some(it.next()?.clone()),
            "-n" | "--n" | "--threshold" => {
                let raw = it.next()?;
                threshold = Some((duration(raw)?, raw.parse::<i64>().is_err()));
            }
            _ => return None,
        }
    }
    let (k, (t, fractional)) = (field?, threshold?);
    if t <= 0 {
        return None;
    }
    let mut prior = None;
    let mut bound = None;
    Some(records(move |mut row, out| {
        let name = k.strip_prefix('@').map(|key| {
            if crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                crate::expr::fuzzy(&row, key)
            } else {
                bound
                    .get_or_insert_with(|| crate::expr::fuzzy(&row, key))
                    .clone()
            }
        });
        let key = name.as_deref().unwrap_or(&k);
        crate::expr::bind_chain_key(k.trim_start_matches('@'), key);
        let v = crate::expr::path_mut(&mut row, key)?;
        let time = if epoch {
            v.num().float() as i64
        } else if let Some(n) = timestamp(&v.text()).filter(|n| *n != 0) {
            n
        } else {
            eprintln!("I can't understand Key: {k}, with value: {}", v.text());
            return Some(Flow::Exit(25));
        };
        let current = time / t * t;
        let reuse = !strict && prior.is_some() && prior == current.checked_sub(t);
        if !reuse {
            prior = Some(current);
        }
        // Date::Manip yields a floating threshold. Comparing the previous
        // period as an integer changes the scalar reused for this row.
        let value = if fractional && !reuse {
            Value::from(prior? as f64)
        } else {
            prior?.into()
        };
        row.insert(format!("n_{}", k.replacen('/', "_", 1)), value);
        json(out, &row)
    }))
}

pub(crate) fn substream(
    args: &[String],
    filename: std::rc::Rc<std::cell::RefCell<String>>,
) -> Option<Operation> {
    enum Predicate {
        Native(Box<Expr>),
        Script(Box<crate::snippets::Evaluator>),
    }
    impl Predicate {
        fn test(&mut self, row: &mut Row, line: u64, filename: &str) -> Option<bool> {
            match self {
                Self::Native(e) => Some(truth(&e.run_at(row, line)?)),
                Self::Script(vm) => vm.matches(row, line, filename),
            }
        }
    }
    let mut begin = None;
    let mut end = None;
    let js = args.windows(2).any(|p| {
        p[0] == "--lang" && matches!(p[1].as_str(), "js" | "javascript" | "ts" | "typescript")
    });
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let code = it.next()?;
        if flag == "--lang" {
            continue;
        }
        let predicate = if let Some(e) = Expr::ordered(code).filter(|_| !js) {
            Predicate::Native(Box::new(e))
        } else {
            Predicate::Script(Box::new(
                crate::snippets::Evaluator::predicate(code.clone(), js).ok()?,
            ))
        };
        match flag.as_str() {
            "--begin" | "-b" => begin = Some(predicate),
            "--end" | "-e" => end = Some(predicate),
            _ => return None,
        }
    }
    let mut line_no = 0;
    let mut end_line = 0;
    let mut active = false;
    let mut seen = false;
    Some(Box::new(move |line, out| {
        let Some(line) = line else {
            return Some(Flow::Exit(i32::from(!seen)));
        };
        let mut row = decode(line, false)?;
        line_no += 1;
        if !active {
            active = match &mut begin {
                None => true,
                Some(expr) => expr.test(&mut row, line_no, &filename.borrow())?,
            };
        }
        if active {
            seen = true;
            json(out, &row)?;
            if let Some(expr) = &mut end {
                end_line += 1;
                // Perl pushes the record before testing the end predicate.
                // Keep that output even if the predicate then dies.
                match expr.test(&mut row, end_line, &filename.borrow()) {
                    Some(true) => {
                        // A downstream stage may receive more records even
                        // after requesting its caller stop reading input.
                        active = false;
                        return Some(Flow::Exit(0));
                    }
                    Some(false) => {}
                    None => {
                        eprintln!("substream: end predicate failed");
                        return Some(Flow::Exit(255));
                    }
                }
            }
        }
        Some(Flow::Next)
    }))
}

fn annotate(args: &[String]) -> Option<Operation> {
    let (code, opts) = args.split_last()?;
    let opts = match opts {
        [flags @ .., flag] if flag == "-e" => flags,
        _ => opts,
    };
    let fields = select(opts)?;
    if fields.is_empty() {
        return None;
    }
    let mut groups = crate::groups::RecordKeys::default();
    let expr = Expr::ordered(code)?;
    expr.dest()?;

    let escaped: Vec<_> = fields
        .iter()
        .filter(|k| !k.starts_with(['!', '@']) && k.contains(r"\/"))
        .map(|k| (k.clone(), k.replace(r"\/", "/")))
        .collect();
    let mut cache: HashMap<String, Vec<(String, Value)>> = HashMap::new();
    let mut line = 0;
    Some(records(move |mut row, out| {
        let keys = groups.select(&fields, &mut row).ok()?;
        // Perl probes the literal before joining its path components.
        // A missing escaped leaf appears as null even when the regrouped
        // selector reads a different nested field for the cache key.
        for (literal, joined) in &escaped {
            if keys.contains(joined)
                && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
            {
                crate::expr::path_mut(&mut row, literal)?;
            }
        }
        let mut reference = false;
        let group = keys
            .iter()
            .map(|k| {
                crate::groups::check_index(k, &row).ok()?;
                let v = crate::expr::path_mut(&mut row, k)?;
                reference |= matches!(v, Value::Object(_) | Value::Array(_));
                scalar(v)
            })
            .collect::<Option<Vec<_>>>()?
            .join("\x1e");
        if reference && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
            line += 1;
            let value = expr.annotation(&mut row, line, &mut vec![])?;
            *crate::expr::path_mut(&mut row, expr.dest()?)? = value;
            return json(out, &row);
        }
        match cache.entry(group) {
            std::collections::hash_map::Entry::Occupied(e) => {
                for (key, change) in e.get() {
                    *crate::expr::path_mut(&mut row, key)? = change.clone();
                }
            }
            std::collections::hash_map::Entry::Vacant(e) => {
                line += 1;
                let mut stores = Vec::new();
                let value = expr.annotation(&mut row, line, &mut stores)?;
                let dest = expr.dest()?;
                stores.push(
                    crate::expr::absent_parent(&row, dest)
                        .unwrap_or(dest)
                        .to_owned(),
                );
                *crate::expr::path_mut(&mut row, dest)? = value;
                let mut changes = Vec::with_capacity(stores.len());
                for key in stores {
                    let change = crate::expr::lookup(&row, &key)?.clone();
                    changes.push((key, change));
                }
                e.insert(changes);
            }
        }
        json(out, &row)
    }))
}

fn pivot(args: &[String]) -> Option<Operation> {
    let [flag, k] = args else {
        return None;
    };
    if !matches!(flag.as_str(), "-f" | "--field") || k.is_empty() {
        return None;
    }
    let is_spec = k.contains(['/', '@']);
    let k = crate::groups::canonical_key(k).to_owned();
    let mut columns: HashMap<String, usize> = HashMap::new();
    let mut rows = vec![];
    Some(Box::new(move |line, out| {
        if let Some(data) = line {
            let mut row = decode(data, false)?;
            let removed;
            let value = if is_spec {
                let key = k.strip_prefix('@').map(|n| crate::expr::fuzzy(&row, n));
                &*crate::expr::path_mut(&mut row, key.as_deref().unwrap_or(&k))?
            } else {
                removed = if let Some(alias) = crate::expr::chain_alias(&k) {
                    let value = crate::expr::lookup(&row, &alias)
                        .cloned()
                        .unwrap_or_default();
                    row.remove(&k);
                    value
                } else {
                    row.remove(&k).unwrap_or(Value::Null)
                };
                &removed
            };
            if value.is_null() && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                eprintln!("Use of uninitialized value $key in hash element");
            }
            let name = scalar(value)?;
            let n = columns.entry(name.clone()).or_default();
            if *n == rows.len() {
                rows.push(Row::new());
            }
            rows[*n].insert(name, Value::Object(row));
            *n += 1;
        } else {
            for row in rows.drain(..) {
                json(out, &row)?;
            }
        }
        Some(Flow::Next)
    }))
}

fn decollate(args: &[String]) -> Option<Operation> {
    enum Step {
        Split(crate::collate::Input, regex::Regex, String),
        Array(crate::collate::Input, String),
        Hash(crate::collate::Input, String, Option<String>),
    }
    let mut steps = vec![];
    let mut only = false;
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        if flag == "--only" || flag == "-o" {
            only = true;
            continue;
        }
        if !matches!(
            flag.as_str(),
            "-d" | "-D" | "--deaggregator" | "--dldeaggregator"
        ) {
            return None;
        }
        let specs = it.next()?;
        let domain = matches!(flag.as_str(), "--dldeaggregator" | "-D");
        for s in specs.split(|ch| ch == ':' && !domain) {
            let dl = domain && s.contains('(');
            let (name, raw) = crate::collate::call(s, dl)?;
            let perl = dl && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default();
            // In Perl DL, split(...) calls the built-in at compile time.
            // A bare {{key}} also runs before a current record exists.
            // The <<...>> form delays the lookup until each input row.
            if perl && (name == "split" || raw.first().is_some_and(|s| s.trim().starts_with("{{")))
            {
                return None;
            }
            let name = if perl {
                name.strip_prefix('_').unwrap_or(name)
            } else {
                name
            };
            let args = raw
                .iter()
                .map(|x| x.trim_matches(['\'', '"']))
                .collect::<Vec<_>>();
            let source = |s: &str| {
                let spec = if perl { *raw.first()? } else { s };
                crate::collate::Input::parse(spec, dl, false)
            };
            steps.push(match (name, args.as_slice()) {
                ("unarray", [src, dst]) => Step::Array(source(src)?, dst.to_string()),
                ("unhash", [src, k, ..]) if args.len() <= 3 => Step::Hash(
                    source(src)?,
                    k.to_string(),
                    args.get(2).map(|s| s.to_string()),
                ),
                ("split", [src, delim, dst]) if perl => Step::Split(
                    source(src)?,
                    crate::collate::field_regex(delim, false)?,
                    dst.to_string(),
                ),
                ("split", [src, delim, dst]) => {
                    let pat = if let Some(body) =
                        delim.strip_prefix('/').and_then(|s| s.strip_suffix("/i"))
                    {
                        format!("(?i){body}")
                    } else if let Some(body) =
                        delim.strip_prefix('/').and_then(|s| s.strip_suffix('/'))
                    {
                        body.to_owned()
                    } else {
                        regex::escape(delim)
                    };
                    Step::Split(
                        crate::collate::Input::Key(src.to_string()),
                        regex::Regex::new(&pat).ok()?,
                        dst.to_string(),
                    )
                }
                _ => return None,
            })
        }
    }
    fn apply(steps: &[Step], row: &Row, out: &mut Vec<u8>, only: bool) -> Option<Flow> {
        let Some((op, rest)) = steps.split_first() else {
            return json(out, row);
        };
        let mut emit = |k: &String, v: Value, more: Option<(&String, &Value)>| -> Option<Flow> {
            let mut child = row.clone();
            child.insert(k.clone(), v);
            if let Some((key, value)) = more {
                child.insert(key.clone(), value.clone());
            }
            if only {
                // TS compares cloned JSON by strict identity, so arrays and
                // objects count as changed even if their contents are equal.
                child.retain(|key, value| {
                    matches!(value, Value::Array(_) | Value::Object(_))
                        || row.get(key) != Some(value)
                });
            }
            apply(rest, &child, out, only)
        };
        let source = match op {
            Step::Array(src, _) | Step::Hash(src, ..) | Step::Split(src, ..) => src,
        };
        let value = match source.get(row) {
            Ok(value) => value,
            Err(err) => {
                if crate::exit_code(&err).is_none() {
                    eprintln!("{err}");
                }
                return Some(Flow::Exit(crate::exit_code(&err).unwrap_or(255)));
            }
        };
        match op {
            Step::Array(_, dst) => {
                if !value.is_null() {
                    let Some(a) = value.as_array() else {
                        if crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                            return Some(Flow::Next);
                        }
                        eprintln!("Can't use scalar as an ARRAY ref");
                        return Some(Flow::Exit(255));
                    };
                    for v in a {
                        if let exit @ Flow::Exit(_) = emit(dst, v.clone(), None)? {
                            return Some(exit);
                        }
                    }
                }
            }
            Step::Hash(_, key, val) => {
                if !value.is_null() {
                    let Some(map) = value.as_object() else {
                        if crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                            return Some(Flow::Next);
                        }
                        eprintln!("Can't use scalar as a HASH ref");
                        return Some(Flow::Exit(255));
                    };
                    for (k, v) in map {
                        if let exit @ Flow::Exit(_) =
                            emit(key, k.clone().into(), val.as_ref().map(|name| (name, v)))?
                        {
                            return Some(exit);
                        }
                    }
                }
            }
            Step::Split(_, pat, dst) => {
                if value.is_null() && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
                {
                    eprintln!("Use of uninitialized value $values in split");
                }
                let text = value.text();
                if !text.is_empty() {
                    // Perl split with a negative limit retains the trailing
                    // empty field, but suppresses a zero-width start match.
                    // Capturing groups become extra fields, including null
                    // for a group that did not participate in this match.
                    let mut start = 0;
                    for captures in pat.captures_iter(&text) {
                        let m = captures.get(0)?;
                        if m.range() == (0..0) {
                            continue;
                        }
                        if let exit @ Flow::Exit(_) =
                            emit(dst, text[start..m.start()].into(), None)?
                        {
                            return Some(exit);
                        }
                        for part in captures.iter().skip(1) {
                            let value = part.map_or(Value::Null, |m| m.as_str().into());
                            if let exit @ Flow::Exit(_) = emit(dst, value, None)? {
                                return Some(exit);
                            }
                        }
                        start = m.end();
                    }
                    if let exit @ Flow::Exit(_) = emit(dst, text[start..].into(), None)? {
                        return Some(exit);
                    }
                }
            }
        }
        Some(Flow::Next)
    }
    Some(records(move |row, out| apply(&steps, &row, out, only)))
}

// The DB file is Perl's left-hand side. Within a key, matches retain DB
// order. Perl emits unmatched DB keys in randomized hash order. This
// implementation emits those groups in ascending key order.
fn join(args: &[String]) -> Option<Operation> {
    let (mut left, mut right, mut accumulate) = (false, false, false);
    let mut fields = vec![];
    let mut it = args.iter();
    let mut operation = None;
    let mut js = false;
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--lang" => {
                js = matches!(
                    it.next()?.as_str(),
                    "js" | "javascript" | "ts" | "typescript"
                )
            }
            "--outer" => {
                left = true;
                right = true;
            }
            "--left" => left = true,
            "--right" => right = true,
            "--inner" => {}
            "--operation" => operation = Some(it.next()?.clone()),
            "--accumulate-right" => accumulate = true,
            s if !s.starts_with('-') => fields.push(s),
            _ => return None,
        }
    }
    let [input, db, path] = fields.as_slice() else {
        return None;
    };
    let input = input.split(',').map(str::to_owned).collect::<Vec<_>>();
    let db = db.split(',').map(str::to_owned).collect::<Vec<_>>();
    // Perl installs the override only for a true option value.
    let mut program = if let Some(code) = operation.filter(|s| js || (!s.is_empty() && s != "0")) {
        let keys = input.iter().chain(&db).cloned().map(Value::from).collect();
        Some(crate::snippets::Evaluator::join(code, js, keys).ok()?)
    } else {
        None
    };
    if !crate::files::is_input(path) {
        return None;
    }
    // Perl fetches a reference for each join key, which leaves a null
    // in both records when a field does not exist. TS reads without writing.
    let ts = js || crate::groups::TYPESCRIPT.get().copied().unwrap_or_default();
    let mut bindings = HashMap::<String, String>::new();
    let mut group = move |row: &mut Row, fields: &[String]| -> Option<String> {
        fields
            .iter()
            .map(|key| {
                // Perl compiles a fuzzy join spec on its first lookup.
                // If a later row lacks the bound field it gets a null
                // at that path, not a new field using the short prefix.
                let name = match key.strip_prefix('@') {
                    Some(spec) if !ts => bindings
                        .entry(key.clone())
                        .or_insert_with(|| crate::expr::fuzzy(row, spec))
                        .as_str(),
                    _ => key.as_str(),
                };
                if let Some(value) = crate::expr::lookup(row, name) {
                    return scalar(value);
                }
                if !ts {
                    crate::expr::path_mut(row, name)?;
                }
                Some(String::new())
            })
            .collect::<Option<Vec<_>>>()
            .map(|pieces| pieces.join("\x1e"))
    };
    let mut lookup: HashMap<String, Vec<Row>> = HashMap::new();
    let mut insertion_order = vec![];
    for (i, line) in BufReader::new(std::fs::File::open(path).ok()?)
        .split(10)
        .enumerate()
    {
        let line = line.ok()?;
        let bytes = if i == 0 {
            line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&line)
        } else {
            &line
        };
        // Validate the lookup file just like the primary input. Returning
        // None here would misreport invalid data as a command-line error.
        if simdutf8::basic::from_utf8(bytes).is_err() {
            return Some(Box::new(|_, _| {
                eprintln!("recs: input is not valid UTF-8");
                Some(Flow::Exit(2))
            }));
        }
        let mut row = decode(bytes, false)?;
        let k = group(&mut row, &db)?;
        if js && !lookup.contains_key(&k) {
            insertion_order.push(k.clone());
        }
        lookup.entry(k).or_default().push(row);
    }
    let mut seen = std::collections::HashSet::new();
    Some(Box::new(move |line, out| {
        if let Some(line) = line {
            let mut row = decode(line, false)?;
            let k = group(&mut row, &input)?;
            if let Some(matches) = lookup.get_mut(&k) {
                for item in matches {
                    if accumulate {
                        if let Some(vm) = &mut program {
                            *item = vm.merge(item, &row).ok()?;
                            continue;
                        }
                        for (name, value) in &row {
                            item.entry(name.clone()).or_insert_with(|| value.clone());
                        }
                    } else {
                        if let Some(vm) = &mut program {
                            let r = vm.merge(item, &row).ok()?;
                            json(out, &r)?;
                            continue;
                        }
                        let mut merged = row.clone();
                        merged.extend(item.clone());
                        json(out, &merged)?;
                    }
                }
                if js || (left && !accumulate) {
                    seen.insert(k);
                }
            } else if right {
                json(out, &row)?;
            }
        } else if js {
            for k in &insertion_order {
                if (accumulate && seen.contains(k)) || (left && !seen.contains(k)) {
                    for item in &lookup[k] {
                        json(out, item)?;
                    }
                }
            }
        } else if left {
            let mut remaining: Vec<_> = lookup
                .iter()
                .filter(|(name, _)| !seen.contains(*name))
                .collect();
            remaining.sort_unstable_by_key(|(k, _)| *k);
            for (_, rows) in remaining {
                for row in rows {
                    json(out, row)?;
                }
            }
        }
        Some(Flow::Next)
    }))
}

// Context selection must be serial, including overlaps. Perl queues a
// forced trailing row again when it is in the next match's leading context.
fn ordered_snippet(cmd: &str, opts: &[String]) -> Option<Operation> {
    use std::collections::VecDeque;
    let fast_opts = crate::arguments::fast_options(opts);
    let fast = fast_opts.is_some();
    let opts = fast_opts.as_deref().unwrap_or(opts);
    let (mut after, mut before, mut context) = (0usize, 0usize, 0usize);
    let mut invert = false;
    let mut code = None;
    let mut diagnostic = String::new();
    let mut verbose = false;
    let mut chomp = false;
    let mut it = opts.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-e" if code.is_none() => code = Some(it.next()?),
            // These flags make neighbouring rows available to arbitrary
            // xform code. Expressions accepted below cannot refer to them.
            "-A" | "-B" | "-C" | "--after" | "--before" | "--context" if cmd == "xform" => {
                it.next()?.parse::<usize>().ok()?;
            }
            "-v" if cmd == "grep" => invert = true,
            "-v" | "--verbose" if cmd == "assert" => verbose = true,
            "-c" | "--chomp" if cmd == "eval" => chomp = true,
            "-d" | "--diagnostic" if cmd == "assert" => diagnostic = it.next()?.clone(),
            s if cmd == "grep"
                && (s.starts_with("-A") || s.starts_with("-B") || s.starts_with("-C")) =>
            {
                let count = if s.len() == 2 {
                    it.next()?.as_str()
                } else {
                    &s[2..]
                };
                let n = count.parse().ok()?;
                match s.as_bytes()[1] {
                    b'A' => after = n,
                    b'B' => before = n,
                    _ => context = n,
                }
            }
            s if !s.starts_with('-') && code.is_none() => code = Some(a),
            _ => return None,
        }
    }
    if context > 0 {
        after = context;
        before = context;
    }
    let code = code?.clone();
    let expr = if fast {
        Expr::parse(&code, true)?
    } else {
        Expr::ordered(&code)?
    };
    let cmd = cmd.to_owned();
    let mut previous = VecDeque::new();
    let mut forced = 0;
    let mut seen = false;
    let mut number = 0;
    Some(Box::new(move |line, out| {
        let Some(data) = line else {
            return Some(Flow::Exit(i32::from(cmd == "grep" && !seen)));
        };
        number += 1;
        let mut row = decode(data, fast)?;
        let result = expr.run_at(&mut row, number)?;
        match cmd.as_str() {
            "grep" if truth(&result) == invert => {
                if forced > 0 {
                    json(out, &row)?;
                    forced -= 1;
                }
                if before > 0 {
                    if previous.len() == before {
                        previous.pop_front();
                    }
                    previous.push_back(row);
                }
                Some(Flow::Next)
            }
            "grep" => {
                for r in previous.drain(..) {
                    json(out, &r)?;
                }
                seen = true;
                forced = after;
                json(out, &row)
            }
            "eval" => {
                if chomp && !fast && result.is_null() {
                    eprintln!("Use of uninitialized value $value in scalar chomp");
                }
                let value = scalar(&result)?;
                out.extend_from_slice(
                    if chomp {
                        value.strip_suffix('\n').unwrap_or(&value)
                    } else {
                        &value
                    }
                    .as_bytes(),
                );
                out.push(10);
                Some(Flow::Next)
            }
            "assert" if !truth(&result) => {
                eprintln!("Assertion failed! {diagnostic}\nExpression: « {code} »\nFilename: -\nLine: {number}");
                if verbose {
                    eprintln!("Record: $r = {}", Value::Object(row));
                }
                Some(Flow::Exit(255))
            }
            _ => json(out, &row),
        }
    }))
}

pub fn parse(args: &[String]) -> Option<Operation> {
    let cmd = args[0].as_str();
    let opts = &args[1..];
    match cmd {
        "tojsonarray" if opts.is_empty() => {
            let mut first = true;
            Some(Box::new(move |line, out| {
                if let Some(data) = line {
                    out.push(if first { b'[' } else { b',' });
                    first = false;
                    out.extend_from_slice(data);
                    out.push(10);
                } else {
                    if first {
                        out.push(b'[')
                    }
                    out.extend_from_slice(b"]\n")
                }
                Some(Flow::Next)
            }))
        }
        "toptable" => crate::pivot::parse(opts),
        "join" => join(opts),
        "fromapache" | "fromxferlog" => crate::logs::parse(cmd, opts),
        "delta" => delta(&options(opts)),
        "flatten" => transform(&options(opts)),
        "topn" => top(&options(opts)),
        "normalizetime" => normalize(&options(opts)),
        "substream" => substream(opts, std::rc::Rc::new(std::cell::RefCell::new("-".into()))),
        "annotate" => annotate(opts),
        "stream2table" => pivot(opts),
        "decollate" => decollate(opts),
        "grep" | "xform" | "eval" | "assert" => ordered_snippet(cmd, opts),
        "fromcsv" | "fromsplit" | "tocsv" => crate::delimited::parse(cmd, &options(opts)),
        _ => crate::text::parse(cmd, opts),
    }
}

#[test]
fn typescript_duration() {
    assert_eq!(duration("3d 2h"), Some(266400));
    assert_eq!(duration("1 day 2 hours 30 minutes"), Some(95400));
}
