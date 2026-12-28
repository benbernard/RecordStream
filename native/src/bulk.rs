//! Operators which need the end of the stream before they can emit output.
//! Keep a rewindable input so a late Perl-specific scalar or a malformed
//! record can still be handed to the original command without losing rows.
use crate::{
    compat,
    expr::{key, scalar, Row},
    stream::{decode, keys},
};
use rayon::prelude::*;
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
};
use tempfile::{spooled_tempfile, SpooledTempFile};
use unicode_width::UnicodeWidthStr;

const MEMORY: usize = 8 * 1024 * 1024;

pub(crate) struct Source {
    pub(crate) reader: Box<dyn ReadSeek>,
    start: u64,
}
pub(crate) trait ReadSeek: Read + Seek {}
impl<R: Read + Seek> ReadSeek for R {}

impl Source {
    pub(crate) fn open(path: Option<&str>) -> io::Result<Self> {
        if let Some(p) = path {
            return Ok(Self {
                reader: Box::new(File::open(p)?),
                start: 0,
            });
        }
        #[cfg(unix)]
        {
            use std::os::fd::AsFd;
            let mut file = File::from(io::stdin().as_fd().try_clone_to_owned()?);
            if file.metadata()?.is_file() {
                let start = file.stream_position()?;
                return Ok(Self {
                    reader: Box::new(file),
                    start,
                });
            }
        }
        let mut spool = spooled_tempfile(MEMORY);
        io::copy(&mut io::stdin().lock(), &mut spool)?;
        spool.rewind()?;
        Ok(Self {
            reader: Box::new(spool),
            start: 0,
        })
    }
    pub(crate) fn rewind(&mut self) -> io::Result<()> {
        self.reader.seek(SeekFrom::Start(self.start))?;
        Ok(())
    }
}

struct Aggregate {
    key: Option<String>,
    functions: Vec<(String, String, String)>,
    groups: HashMap<String, usize>,
    rows: Vec<Row>,
    counts: Vec<u64>,
}
impl Aggregate {
    fn parse(args: &[String]) -> Option<Self> {
        let mut groups = None;
        let mut functions = vec![];
        let mut it = args.iter();
        while let Some(opt) = it.next() {
            let spec = it.next()?;
            match opt.as_str() {
                "-k" | "--key" if key(spec) && groups.is_none() => groups = Some(spec.clone()),
                "-a" | "--aggregator" => {
                    let (op, k) = spec.split_once(',').unwrap_or((spec.as_str(), ""));
                    let name = match op {
                        "count" if spec == "count" => op.to_string(),
                        "sum" | "max" | "min" | "avg" | "average" if key(k) => format!("{op}_{k}"),
                        _ => return None,
                    };
                    if functions.iter().any(|(n, _, _)| n == &name) {
                        return None;
                    }
                    functions.push((name, op.to_owned(), k.to_owned()));
                }
                _ => return None,
            }
        }
        if functions.is_empty() || functions.iter().any(|(n, _, _)| Some(n) == groups.as_ref()) {
            return None;
        }
        Some(Self {
            key: groups,
            functions,
            groups: HashMap::new(),
            rows: vec![],
            counts: vec![],
        })
    }

    fn push(&mut self, row: &Row) -> Option<()> {
        let group = if let Some(k) = &self.key {
            match row.get(k)? {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => return None,
            }
        } else {
            String::new()
        };
        let index = *self.groups.entry(group).or_insert_with(|| {
            let mut group = Row::new();
            if let Some(k) = &self.key {
                group.insert(k.clone(), row[k].clone());
            }
            self.rows.push(group);
            self.counts.push(0);
            self.rows.len() - 1
        });
        self.counts[index] += 1;
        let state = &mut self.rows[index];
        for (name, op, k) in &self.functions {
            let old = state.get(name).and_then(Value::as_i64);
            let x = if op == "count" {
                1
            } else {
                row.get(k)?.as_i64()?
            };
            let v = match op.as_str() {
                "min" => old.unwrap_or(x).min(x),
                "max" => old.unwrap_or(x).max(x),
                _ => old.unwrap_or(0).checked_add(x)?,
            };
            state.insert(name.clone(), v.into());
        }
        Some(())
    }

    // Perl XS writes integral division results with a decimal point. Use
    // Rust only for means whose shortest spelling is also Perl's %.15g.
    fn finalize_means(&mut self) -> bool {
        for (name, op, _) in &self.functions {
            if !matches!(op.as_str(), "average" | "avg") {
                continue;
            }
            if self.rows.is_empty() {
                return false;
            }
            for (row, count) in self.rows.iter_mut().zip(&self.counts) {
                let n = row[name].as_i64().unwrap();
                if n.unsigned_abs() > (1 << 53) {
                    return false;
                }
                let mean = n as f64 / *count as f64;
                if (mean != 0.0 && mean.abs() < 0.0001)
                    || mean.abs() >= 1e15
                    || mean
                        .to_string()
                        .chars()
                        .filter(char::is_ascii_digit)
                        .count()
                        > 15
                {
                    return false;
                }
                row.insert(name.clone(), mean.into());
            }
        }
        true
    }

    fn finish(mut self, out: &mut impl Write) -> io::Result<()> {
        if self.rows.is_empty() {
            self.rows.push(
                self.functions
                    .into_iter()
                    .map(|(name, _, _)| (name, Value::Null))
                    .collect(),
            );
        }
        for row in self.rows {
            serde_json::to_writer(&mut *out, &row)?;
            out.write_all(b"\n")?;
        }
        Ok(())
    }
}

struct Table {
    names: Vec<String>,
    widths: Vec<usize>,
    lines: BufWriter<SpooledTempFile>,
    header: bool,
    separator: Option<String>,
    clear: bool,
}
impl Table {
    fn push(&mut self, row: &Row) -> io::Result<bool> {
        for (k, w) in self.names.iter().zip(&mut self.widths) {
            let v = row.get(k).unwrap_or(&Value::Null);
            let text = match v {
                Value::Bool(_) | Value::Object(_) | Value::Array(_) => v.to_string(),
                _ => scalar(v).unwrap(),
            };
            *w = (*w).max(text.width());
            self.lines.write_all(&(text.len() as u64).to_le_bytes())?;
            self.lines.write_all(text.as_bytes())?;
        }
        Ok(true)
    }

    fn finish(mut self, out: &mut impl Write) -> io::Result<()> {
        let empty = self.lines.stream_position()? == 0;
        if let Some(delim) = &self.separator {
            if self.header {
                if !empty {
                    out.write_all(self.names.join(delim).as_bytes())?;
                }
                writeln!(out)?;
            }
        } else if self.header {
            if empty {
                return out.write_all(b"\n\n");
            }
            for (name, w) in self.names.iter().zip(&mut self.widths) {
                *w = (*w).max(name.width());
            }
            for underline in [false, true] {
                for (i, (k, &w)) in self.names.iter().zip(&self.widths).enumerate() {
                    if i != 0 {
                        out.write_all(b"   ")?;
                    }
                    if underline {
                        write!(out, "{:-<w$}", "")?;
                    } else {
                        write!(out, "{k}{:pad$}", "", pad = w - k.width())?;
                    }
                }
                writeln!(out)?;
            }
        }
        self.lines.rewind()?;
        let mut buf = BufReader::with_capacity(128 * 1024, self.lines.into_inner()?);
        let mut storage = Vec::new();
        let mut i = 0;
        let mut last = vec![String::new(); self.names.len()];
        while !buf.fill_buf()?.is_empty() {
            let mut size = [0; 8];
            buf.read_exact(&mut size)?;
            storage.resize(u64::from_le_bytes(size) as usize, 0);
            buf.read_exact(&mut storage)?;
            let mut value = std::str::from_utf8(&storage).map_err(io::Error::other)?;
            if self.clear {
                if value == last[i] {
                    value = "";
                } else {
                    last[i] = value.to_owned();
                    for cell in &mut last[i + 1..] {
                        cell.clear();
                    }
                }
            }
            if i != 0 {
                out.write_all(self.separator.as_deref().unwrap_or("   ").as_bytes())?;
            }
            if self.separator.is_some() {
                out.write_all(value.as_bytes())?;
            } else {
                write!(
                    out,
                    "{value}{:pad$}",
                    "",
                    pad = self.widths[i] - value.width()
                )?;
            }
            i += 1;
            if i == self.names.len() {
                writeln!(out)?;
                i = 0;
            }
        }
        Ok(())
    }
}

enum Kind {
    Group(Aggregate),
    Table(Table),
    Sort(crate::sort::Sort),
}
pub struct Bulk {
    kind: Kind,
    file: Option<String>,
}
impl Bulk {
    pub fn parse(args: &[String]) -> Option<Self> {
        let cmd = args[0].as_str();
        if !matches!(cmd, "sort" | "collate" | "multiplex" | "totable") {
            return None;
        }
        let mut opts = &args[1..];
        let mut file = None;
        if opts
            .last()
            .is_some_and(|p| !p.starts_with('-') && std::path::Path::new(p).is_file())
            && opts.len() % 2 == 1
            && matches!(cmd, "collate" | "sort" | "totable")
        {
            file = opts.last().cloned();
            opts = &opts[..opts.len() - 1];
        }
        let kind = match cmd {
            "sort" => Kind::Sort(crate::sort::Sort::parse(opts)?),
            "collate" => Kind::Group(Aggregate::parse(opts)?),
            "multiplex" => {
                let [opt, k, sub, rest @ ..] = opts else {
                    return None;
                };
                if sub != "recs-collate" {
                    return None;
                }
                let mut spec = vec![];
                match opt.as_str() {
                    "-k" | "--key" if key(k) => spec.extend_from_slice(&opts[..2]),
                    // --size limits the number of active keys. Without a
                    // grouping key Perl has a single global bucket.
                    "-n" | "--size" if k.parse::<u32>().is_ok() => {}
                    _ => return None,
                }
                if rest.iter().any(|s| s == "-k" || s == "--key") {
                    return None;
                }
                spec.extend_from_slice(rest);
                Kind::Group(Aggregate::parse(&spec)?)
            }
            "totable" => {
                let mut names = vec![];
                let mut header = true;
                let mut clear = false;
                let mut spreadsheet = false;
                let mut delim = "\t".to_string();
                let mut it = opts.iter();
                while let Some(flag) = it.next() {
                    match flag.as_str() {
                        "-k" | "--key" | "-f" | "--field" => names.extend(keys(it.next()?)?),
                        "-n" | "--no-header" => header = false,
                        "-s" | "--spreadsheet" => spreadsheet = true,
                        "-d" | "--delim" => delim = it.next()?.clone(),
                        "--clear" => clear = true,
                        _ => return None,
                    }
                }
                if names.is_empty()
                    || names
                        .iter()
                        .enumerate()
                        .any(|(i, k)| names[..i].contains(k))
                {
                    return None;
                }
                Kind::Table(Table {
                    widths: vec![0; names.len()],
                    names,
                    lines: BufWriter::with_capacity(128 * 1024, spooled_tempfile(MEMORY)),
                    header,
                    separator: spreadsheet.then_some(delim),
                    clear,
                })
            }
            _ => return None,
        };
        Some(Self { kind, file })
    }

    pub fn run(mut self, args: &[String], out: &mut impl Write) -> io::Result<i32> {
        let mut src = Source::open(self.file.as_deref())?;
        let mut r = BufReader::with_capacity(128 * 1024, &mut src.reader);
        if r.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
            r.consume(3);
        }
        let mut block = Vec::with_capacity(4 * 1024 * 1024);
        let mut selected: Vec<String> = match &self.kind {
            Kind::Table(t) => t.names.clone(),
            Kind::Group(a) => a
                .key
                .iter()
                .cloned()
                .chain(
                    a.functions
                        .iter()
                        .filter(|(_, op, _)| op != "count")
                        .map(|(_, _, k)| k.clone()),
                )
                .collect(),
            Kind::Sort(_) => vec![],
        };
        selected.sort();
        selected.dedup();
        let mut ok = true;
        'batch: loop {
            block.clear();
            r.by_ref().take(4 * 1024 * 1024).read_to_end(&mut block)?;
            if !block.ends_with(b"\n") {
                r.read_until(10, &mut block)?;
            }
            if block.is_empty() {
                break;
            }
            let mut start = 0;
            let mut lines = Vec::new();
            for end in memchr::memchr_iter(10, &block) {
                lines.push(&block[start..end]);
                start = end + 1;
            }
            if start < block.len() {
                lines.push(&block[start..])
            }
            if let Kind::Sort(s) = &mut self.kind {
                for line in lines {
                    if !s.push_line(line)? {
                        ok = false;
                        break 'batch;
                    }
                }
                continue;
            }
            let parse = |line: &&[u8]| {
                if let Some(flat) = crate::flat::Flat::parse(line) {
                    return Some(
                        selected
                            .iter()
                            .filter_map(|k| Some((k.clone(), flat.get(k)?)))
                            .collect::<Row>(),
                    );
                }
                decode(line, false)
            };
            let rows: Option<Vec<_>> = if block.len() < 128 * 1024 {
                lines.iter().map(parse).collect()
            } else {
                lines.par_iter().map(parse).collect()
            };
            let Some(rows) = rows else {
                if simdutf8::basic::from_utf8(&block).is_err() {
                    eprintln!("recs: input is not valid UTF-8");
                    return Ok(2);
                }
                ok = false;
                break;
            };
            for row in rows {
                ok = match &mut self.kind {
                    Kind::Group(a) => a.push(&row).is_some(),
                    Kind::Table(t) => t.push(&row)?,
                    Kind::Sort(_) => unreachable!(),
                };
                if !ok {
                    break 'batch;
                }
            }
        }
        if let Kind::Group(a) = &mut self.kind {
            ok = ok && a.finalize_means();
        }
        if !ok {
            src.rewind()?;
            return compat::replay(
                &args[..args.len() - usize::from(self.file.is_some())],
                src.reader,
            );
        }
        match self.kind {
            Kind::Group(a) => a.finish(out)?,
            Kind::Table(t) => t.finish(out)?,
            Kind::Sort(s) => s.finish(out)?,
        }
        Ok(0)
    }
}
