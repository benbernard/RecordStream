//! Paged inspection. Stages hand the next stage the exact stdout bytes, not
//! a serialization of the records visible in the window. A sparse byte index
//! makes scrolling independent of the number of preceding records.
use super::{inspect, model::*, session};
use serde_json::{json, Number, Value as V};
use std::{
    collections::{BTreeSet, HashMap},
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, UNIX_EPOCH},
};

const STRIDE: usize = 256;
const LINE_LIMIT: u64 = 32 * 1024 * 1024;

/// Large-file prompt only. Exclude any partial last line from both the
/// numerator and denominator. There is no useful estimate for binary data.
pub fn estimated_rows(path: &Path) -> Option<u64> {
    let meta = path.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let mut bytes = vec![0; 128 * 1024];
    let n = File::open(path).ok()?.read(&mut bytes).ok()?;
    if bytes[..n].contains(&0) {
        return None;
    }
    let end = memchr::memrchr(b'\n', &bytes[..n])? + 1;
    let rows = memchr::memchr_iter(b'\n', &bytes[..end]).count();
    Some((meta.len() as u128 * rows as u128 / end as u128) as u64)
}

pub fn stamp(path: &Path) -> io::Result<V> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() {
        return Err(io::Error::other(format!(
            "Not a regular file: {}",
            path.display()
        )));
    }
    let modified = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    Ok(json!(format!("{}-{modified}", meta.len())))
}

pub fn file(dir: &Path, input: &V, meta: &V) -> io::Result<PathBuf> {
    if meta["direct"] == true {
        return Ok(PathBuf::from(text(&input["source"]["path"])));
    }
    if meta["legacy"] == true {
        return session::legacy_file(dir, meta);
    }
    session::artifact(dir, text(&meta["token"]))
}

pub fn num(v: &V) -> usize {
    v.as_u64()
        .and_then(|n| n.try_into().ok())
        .unwrap_or_default()
}

pub fn len(meta: &V) -> usize {
    num(&meta["recordCount"]).max(num(&meta["lineCount"]))
}

pub fn is_text(meta: &V) -> bool {
    meta["text"] == true
}

#[derive(Default)]
struct Field {
    types: BTreeSet<&'static str>,
    present: usize,
    populated: usize,
    samples: Vec<String>,
}
#[derive(Default)]
struct Index {
    offsets: Vec<u64>,
    fields: Vec<(String, Field)>,
    by_name: HashMap<String, usize>,
    count: usize,
}

impl Index {
    fn add(&mut self, offset: u64, row: Option<&V>) {
        if self.count.is_multiple_of(STRIDE) {
            self.offsets.push(offset);
        }
        self.count += 1;
        let Some(obj) = row.and_then(V::as_object) else {
            return;
        };
        for (key, value) in obj {
            let i = if let Some(&i) = self.by_name.get(key) {
                i
            } else {
                let i = self.fields.len();
                self.by_name.insert(key.clone(), i);
                self.fields.push((key.clone(), Field::default()));
                i
            };
            let field = &mut self.fields[i].1;
            field.types.insert(inspect::type_name(value));
            field.present += 1;
            if !value.is_null() {
                field.populated += 1;
                if field.samples.len() < 3 {
                    let mut sample = match value {
                        V::String(s) => s.chars().take(80).collect::<String>(),
                        v => inspect::display(v).chars().take(80).collect(),
                    };
                    if sample.chars().count() == 80 {
                        sample.push('…');
                    }
                    if !field.samples.contains(&sample) {
                        field.samples.push(sample);
                    }
                }
            }
        }
    }

    fn meta(&self, text: bool, size: u64, start: Instant) -> V {
        let schema: Vec<_> = self
            .fields
            .iter()
            .map(|(name, f)| {
                let mut types = f.types.clone();
                if f.present < self.count {
                    types.insert("missing");
                }
                json!({"name":name, "types":types,"sampleValues":f.samples,
                "populatedPct":(100*f.populated+self.count/2)/self.count.max(1)})
            })
            .collect();
        json!({"paged":true, "fieldNames":self.fields.iter().map(|(name,_)|name).collect::<Vec<_>>(),
            "text":text,"sizeBytes":size,"recordCount":if text{0}else{self.count},
            "lineCount":if text{self.count}else{0},"offsets":self.offsets,"schema":schema,
            "computedAt":now(),"computeTimeMs":start.elapsed().as_secs_f64()*1000.})
    }
}

fn read_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<usize> {
    line.clear();
    let n = reader.take(LINE_LIMIT + 1).read_until(b'\n', line)?;
    if n as u64 > LINE_LIMIT {
        return Err(io::Error::other(
            "One line exceeds 32 MiB. Split the input into shorter lines to inspect it.",
        ));
    }
    if line.last() == Some(&b'\n') {
        line.pop();
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(n)
}

fn decode(line: &[u8], number: usize) -> io::Result<Option<V>> {
    let line = line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line);
    if line.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    let row: V = crate::extensions::json_value(line).map_err(|e| {
        if let Err(utf8) = std::str::from_utf8(line) {
            return io::Error::other(format!(
                "Invalid UTF-8 on line {number}, byte {}",
                utf8.valid_up_to() + 1
            ));
        }
        // serde_json sees a one-line buffer. Keep the physical line in the
        // file and omit the contradictory local "at line 1" suffix.
        let detail = e.to_string();
        let detail = detail
            .split_once(" at line ")
            .map_or(detail.as_str(), |p| p.0);
        io::Error::other(format!(
            "Invalid JSON on line {number}, column {}: {detail}",
            e.column()
        ))
    })?;
    if !row.is_object() {
        return Err(io::Error::other(format!(
            "Expected a JSON object on line {number}"
        )));
    }
    Ok(Some(row))
}

/// Locate a bad record when a native command only reported a chunk-local
/// error or accepted an array as a record. Never reopen a stream or FIFO.
pub fn check_records(path: &Path, mut check: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    if !path.is_file() {
        return Ok(());
    }
    let mut reader = BufReader::with_capacity(128 * 1024, File::open(path)?);
    let mut bytes = Vec::new();
    let mut line = 0;
    while read_line(&mut reader, &mut bytes)? > 0 {
        line += 1;
        check()?;
        if decode(&bytes, line)?.is_none() {
            return Err(io::Error::other(format!(
                "Blank record on line {line}. This operation expects one JSON object per line."
            )));
        }
    }
    Ok(())
}

// Compare decimal values without converting them to f64. A float cast can
// merge adjacent large IDs even when the source spells both as integers.
fn decimal_key(n: &Number) -> Number {
    let raw = n.as_str();
    let unsigned = raw.trim_start_matches('-');
    if !unsigned.contains(['.', 'e', 'E'])
        && (unsigned.len() <= 129 || unsigned.len() - unsigned.trim_end_matches('0').len() <= 128)
    {
        return if raw == "-0" {
            Number::from(0)
        } else {
            n.clone()
        };
    }
    let (mantissa, exponent) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
    let Ok(exp) = exponent.parse::<i64>() else {
        return n.clone();
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    let nonzero = digits.trim_start_matches('0');
    if nonzero.is_empty() {
        return Number::from(0);
    }
    let coeff = nonzero.trim_end_matches('0');
    let power = i128::from(exp) - fraction.len() as i128 + (nonzero.len() - coeff.len()) as i128;
    let mut result = if raw.starts_with('-') {
        "-".to_owned()
    } else {
        String::new()
    };
    // Bound any expansion caused by an exponent in an untrusted input.
    if (0..=128).contains(&power) {
        result.push_str(coeff);
        result.extend(std::iter::repeat_n('0', power as usize));
    } else if (-128..0).contains(&power) {
        let point = coeff.len() as i128 + power;
        if point > 0 {
            let (head, tail) = coeff.split_at(point as usize);
            result.push_str(head);
            result.push('.');
            result.push_str(tail);
        } else {
            result.push_str("0.");
            result.extend(std::iter::repeat_n('0', (-point) as usize));
            result.push_str(coeff);
        }
    } else {
        result.push_str(&format!("{coeff}e{power}"));
    }
    result.parse().unwrap_or_else(|_| n.clone())
}

fn comparison_key(mut value: V) -> V {
    fn normalize(value: &mut V) {
        match value {
            V::Number(n) => *n = decimal_key(n),
            V::Array(a) => a.iter_mut().for_each(normalize),
            V::Object(obj) => obj.values_mut().for_each(normalize),
            _ => {}
        }
    }
    normalize(&mut value);
    value
}

fn field_key(mut row: V, field: &str) -> Option<V> {
    row.get_mut(field).map(|value| comparison_key(value.take()))
}

/// Stream the literal-field comparison used by quick filters that cannot
/// be expressed by the scalar fast language. Keep the original JSON bytes.
pub fn match_json(
    mut input: impl BufRead,
    mut output: impl Write,
    field: &str,
    value: Option<&V>,
) -> io::Result<()> {
    let expected = value.cloned().map(comparison_key);
    let mut bytes = Vec::new();
    let mut number = 0;
    while read_line(&mut input, &mut bytes)? > 0 {
        number += 1;
        if decode(&bytes, number)?.is_some_and(|row| field_key(row, field) == expected) {
            output.write_all(&bytes)?;
            output.write_all(b"\n")?;
        }
    }
    output.flush()
}

pub enum Scan<'a> {
    Check(usize, &'a [u8]),
    Sample(V),
    Progress { percent: u64, rows: usize },
}

/// Only the first page is shared during indexing. Progress reports never
/// clone the growing index. Check for cancellation even on blank lines.
pub fn scan(
    path: &Path,
    text: bool,
    start: Instant,
    mut check: impl FnMut(Scan) -> io::Result<()>,
) -> io::Result<V> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut reader = BufReader::with_capacity(128 * 1024, file);
    let mut index = Index::default();
    let (mut number, mut at) = (0, 0u64);
    let mut bytes = Vec::new();
    let mut last_report = Instant::now();
    loop {
        let n = read_line(&mut reader, &mut bytes)?;
        if n == 0 {
            break;
        }
        number += 1;
        check(Scan::Check(number - 1, &bytes))?;
        if text {
            index.add(at, None);
        } else if let Some(row) = decode(&bytes, number)? {
            index.add(at, Some(&row));
        }
        at += n as u64;
        if size > 512 * 1024
            && number % 128 == 0
            && (number == 128 || last_report.elapsed() >= Duration::from_millis(250))
        {
            if number == 128 {
                check(Scan::Sample(index.meta(text, size, start)))?;
            }
            check(Scan::Progress {
                percent: (at.saturating_mul(100) / size).min(99),
                rows: index.count,
            })?;
            last_report = Instant::now();
        }
    }
    Ok(index.meta(text, size, start))
}

#[derive(Default)]
pub struct Page {
    pub start: usize,
    pub rows: Vec<V>,
}
impl Page {
    pub fn get(&self, row: usize) -> Option<&V> {
        self.rows.get(row.checked_sub(self.start)?)
    }

    pub fn read(path: &Path, meta: &V, row: usize, limit: usize) -> io::Result<Self> {
        let start = row.min(len(meta));
        if start >= len(meta) {
            return Ok(Self::default());
        }
        let block = start / STRIDE;
        let offset = meta["offsets"][block]
            .as_u64()
            .ok_or_else(|| io::Error::other("Invalid cache index. Press r to recompute."))?;
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut reader = BufReader::new(file);
        let mut bytes = Vec::new();
        let mut rows = Vec::new();
        let mut pos = block * STRIDE;
        let mut size = 0;
        while rows.len() < limit && pos < len(meta) {
            if read_line(&mut reader, &mut bytes)? == 0 {
                return Err(io::Error::other(
                    "Input changed or cache truncated. Press r to reload.",
                ));
            }
            if !is_text(meta) && bytes.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            if pos >= start {
                let value = if is_text(meta) {
                    V::String(String::from_utf8_lossy(&bytes).into_owned())
                } else if let Some(row) = decode(&bytes, pos + 1)? {
                    row
                } else {
                    continue;
                };
                rows.push(value);
                size += bytes.len();
                if size > 8 * 1024 * 1024 {
                    break;
                }
            }
            pos += 1;
        }
        Ok(Self { start, rows })
    }
}

// Use the histogram rather than holding every row for the median. Put
// decimal values on a common scale so adjacent IDs stay ordered and adding
// two central ranks cannot overflow. Display the mean to three places.
fn numeric_summary(counts: &HashMap<Option<V>, usize>) -> V {
    use num_bigint::BigInt;

    fn formatted(units: &BigInt, places: usize) -> String {
        let mut digits = units.magnitude().to_string();
        if digits.len() <= places {
            digits.insert_str(0, &"0".repeat(places + 1 - digits.len()));
        }
        digits.insert(digits.len() - places, '.');
        if units.sign() == num_bigint::Sign::Minus {
            digits.insert(0, '-');
        }
        digits
    }

    // CSV columns are strings. In a mixed column keep text out of the
    // arithmetic and count only JSON numbers.
    let text_column = !counts.keys().flatten().any(V::is_number);
    let mut numbers = Vec::new();
    let mut total = 0;
    let mut scale = 0;
    for (value, &count) in counts {
        let n = match value {
            Some(V::Number(n)) => n.clone(),
            Some(V::String(s)) if text_column => {
                let s = s.trim();
                if let Ok(n) = s.parse::<Number>() {
                    decimal_key(&n)
                } else if let Ok(n) = s.parse::<i128>() {
                    Number::from_i128(n).unwrap()
                } else if let Some(n) = s.parse().ok().and_then(Number::from_f64) {
                    decimal_key(&n)
                } else {
                    continue;
                }
            }
            _ => continue,
        };
        // Do not allocate a power of ten specified by an unbounded exponent.
        // Frequencies and filters are still exact outside this display limit.
        let raw = n.as_str();
        if raw.len() > 1024 || raw.contains(['e', 'E']) {
            return V::Null;
        }
        let places = raw
            .split_once('.')
            .map_or(0, |(_, fraction)| fraction.len());
        scale = scale.max(places);
        let Ok(units) = raw.replace('.', "").parse::<BigInt>() else {
            return V::Null;
        };
        numbers.push((units, places, count, n));
        total += count;
    }
    if total == 0 {
        return V::Null;
    }
    let ten = BigInt::from(10u8);
    let mut sum = BigInt::default();
    for (units, places, count, _) in &mut numbers {
        if *places < scale {
            *units *= ten.pow((scale - *places) as u32);
        }
        sum += &*units * *count;
    }
    numbers.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let rank = |mut k: usize| {
        for (units, _, count, _) in &numbers {
            if k < *count {
                return units;
            }
            k -= count;
        }
        unreachable!()
    };
    let middle = (rank((total - 1) / 2) + rank(total / 2)) * 5u8;
    let midpoint = formatted(&middle, scale + 1);
    let median = midpoint.trim_end_matches('0').trim_end_matches('.');
    let divisor = ten.pow(scale as u32) * total;
    let half = &divisor / 2u8;
    let bias = if sum.sign() == num_bigint::Sign::Minus {
        -half
    } else {
        half
    };
    let mean = formatted(&((sum * 1000u16 + bias) / divisor), 3);
    json!({"min": numbers[0].3, "max": numbers.last().unwrap().3,
        "mean":mean, "median":median})
}

/// Frequency results stay type-aware, so a string "null" is not merged with
/// an absent field. Limit distinct values before allocating an unbounded map.
pub fn frequencies(
    path: &Path,
    field: &str,
    mut check: impl FnMut(usize) -> io::Result<()>,
) -> io::Result<V> {
    let mut reader = BufReader::new(File::open(path)?);
    let mut bytes = Vec::new();
    let mut counts = HashMap::<Option<V>, usize>::new();
    let mut total = 0usize;
    let mut i = 0;
    while read_line(&mut reader, &mut bytes)? > 0 {
        i += 1;
        if i % 256 == 0 {
            check(total)?;
        }
        if let Some(row) = decode(&bytes, i)? {
            total += 1;
            *counts.entry(field_key(row, field)).or_default() += 1;
            if counts.len() > 100_000 {
                return Err(io::Error::other(
                    "Over 100,000 distinct values. Use collate to group the full field.",
                ));
            }
        }
    }
    let numeric = numeric_summary(&counts);
    let nulls = counts.get(&Some(V::Null)).copied().unwrap_or_default();
    let missing = counts.get(&None).copied().unwrap_or_default();
    let mut items: Vec<_> = counts
        .into_iter()
        .map(|(v, n)| {
            let absent = v.is_none();
            (v.unwrap_or_default(), n, absent)
        })
        .collect();
    items.sort_by(|(a, x, m), (b, y, n)| {
        y.cmp(x)
            .then(m.cmp(n))
            .then_with(|| a.to_string().cmp(&b.to_string()))
    });
    Ok(json!({"items":items, "total":total, "numeric":numeric, "nulls":nulls, "missing":missing}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn large_file_estimate_uses_complete_sample_lines() {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        // A 128 KiB sample ends partway through a line. Using the whole
        // sample length instead of the complete rows would undercount.
        let mut row = [b'x'; 1025];
        row[1024] = b'\n';
        for _ in 0..500 {
            f.write_all(&row).unwrap();
        }
        assert_eq!(estimated_rows(f.path()), Some(500));
        fs::write(f.path(), b"\0\0\nbinary").unwrap();
        assert_eq!(estimated_rows(f.path()), None);
        fs::write(f.path(), b"no full line").unwrap();
        assert_eq!(estimated_rows(f.path()), None);
    }

    #[test]
    fn sparse_pages_skip_blank_lines_and_preserve_rendered_empty_lines() {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        for n in 0..1100 {
            writeln!(f, "\r\n{{\"name\":\"地方\",\"n\":{n}}}").unwrap();
        }
        for text in [false, true] {
            let meta = scan(f.path(), text, Instant::now(), |_| Ok(())).unwrap();
            assert_eq!(len(&meta), if text { 2200 } else { 1100 });
            let page = Page::read(f.path(), &meta, 1039, 10).unwrap();
            assert_eq!(page.rows.len(), 10);
            if text {
                assert!(page.get(1039).unwrap().as_str().unwrap().contains("519"));
                assert_eq!(page.get(1040).unwrap(), "");
            } else {
                assert_eq!(page.get(1040).unwrap()["n"], 1040);
            }
        }
    }

    #[test]
    fn corrupt_input_is_never_silently_skipped() {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        write!(f, "{{}}\n\nbad json\n").unwrap();
        let err = scan(f.path(), false, Instant::now(), |_| Ok(())).unwrap_err();
        assert!(err.to_string().contains("line 3"));
        assert!(!err.to_string().contains("line 1"));
        let err = check_records(f.path(), || Ok(())).unwrap_err();
        assert!(err.to_string().contains("Blank record on line 2"));
        let err = decode(b"{\"x\":\"\xff\"}", 50).unwrap_err();
        assert!(err.to_string().contains("UTF-8 on line 50, byte 7"));
    }

    #[test]
    fn filters_preserve_original_bytes_and_separate_null_from_absence() {
        let input = b"{\"x\":[1.0,{\"n\":1e0}]}\n{\"x\":[\"1\",{\"n\":1}]}\n{\"x\":null}\n{}\n";
        for (key, expected) in [
            (Some(json!([1,{"n":1}])), "{\"x\":[1.0,{\"n\":1e0}]}\n"),
            (Some(V::Null), "{\"x\":null}\n"),
            (None, "{}\n"),
        ] {
            let mut matches = vec![];
            match_json(&input[..], &mut matches, "x", key.as_ref()).unwrap();
            assert_eq!(matches, expected.as_bytes());
        }
    }

    #[test]
    fn decimal_equivalence_keeps_ids_exact_and_limits_exponent_expansion() {
        let key = |s: &str| decimal_key(&s.parse().unwrap());
        for (left, right) in [
            ("-0.0", "0"),
            (
                "0.10000000000000000000000000000001",
                "10000000000000000000000000000001e-32",
            ),
            ("12.3000e1", "123"),
            ("18446744073709551617", "1844674407370955161.7e1"),
            ("-0.030000", "-3e-2"),
            ("1e-10000", "10e-10001"),
        ] {
            assert_eq!(key(left), key(right), "{left} and {right}");
        }
        assert_ne!(key("18446744073709551617"), key("18446744073709551616.0"));
        assert_eq!(key(&format!("1{}", "0".repeat(129))), key("1e129"));
        let huge = key("1e-10000");
        assert!(huge.as_str().len() < 16);
        let counts = HashMap::from([(Some(V::Number(huge)), 1)]);
        assert!(numeric_summary(&counts).is_null());
    }

    #[test]
    fn a_reserved_looking_field_is_still_an_ordinary_key() {
        for key in [
            "$serde_json::private::Number",
            r"\u0024serde_json::private::Number",
        ] {
            let input = format!(r#"{{"x":{{"{key}":"42","n":18446744073709551617}}}}"#);
            let row = decode(input.as_bytes(), 1).unwrap().unwrap();
            assert_eq!(row["x"]["$serde_json::private::Number"], "42");
            assert_eq!(row["x"]["n"].to_string(), "18446744073709551617");
            let row = crate::extensions::json_value(&serde_json::to_vec(&row).unwrap()).unwrap();
            assert!(row["x"].is_object());
        }
    }

    #[test]
    fn spotlight_uses_both_middle_ranks_and_exact_integer_totals() {
        let counts = HashMap::from([
            (Some(json!(-4)), 2),
            (Some(json!(1)), 2),
            (Some(json!("9")), 7),
            (Some(V::Null), 9),
            (None, 12),
        ]);
        let stats = numeric_summary(&counts);
        assert_eq!(stats["median"], "-1.5");
        assert_eq!(stats["mean"], "-1.500");
        let large = HashMap::from([(Some(json!(u64::MAX)), 2), (Some(json!(u64::MAX - 1)), 2)]);
        let stats = numeric_summary(&large);
        assert_eq!(stats["median"], "18446744073709551614.5");
        assert_eq!(stats["mean"], "18446744073709551614.500");
        let rounded = HashMap::from([(Some(json!(1)), 1999), (Some(json!(0)), 1)]);
        assert_eq!(numeric_summary(&rounded)["mean"], "1.000");
        let fraction = HashMap::from([(Some(json!(-1.001)), 1), (Some(json!(-1)), 1)]);
        let stats = numeric_summary(&fraction);
        assert_eq!(stats["median"], "-1.0005");
        assert_eq!(stats["mean"], "-1.001");
    }
}
