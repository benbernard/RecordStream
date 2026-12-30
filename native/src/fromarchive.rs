//! Read one member at a time. Member names are metadata, never filesystem paths.
use crate::value::{write_row, Row, Value};
use regex::Regex;
use std::{
    collections::HashSet,
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
};
use zip::{unstable::read::ZipIterable, CompressionMethod};

fn invalid(message: &str) -> io::Error {
    io::Error::other(format!("fromarchive: {message}"))
}

pub(crate) struct Source {
    pattern: Regex,
    csv: bool,
    name: Option<String>,
    row: Option<String>,
    filename: Option<String>,
    path: String,
    left: u64,
}

impl Source {
    pub(crate) fn from_args(args: &[String]) -> io::Result<Self> {
        Self::parse(args).ok_or_else(|| invalid("expected [options] ARCHIVE"))
    }

    fn parse(args: &[String]) -> Option<Self> {
        let mut it = args.iter();
        let (mut path, mut name, mut row, mut filename) = (None, None, None, None);
        let mut pattern = "*";
        let mut format = "jsonl";
        let mut csv = false;
        let mut left = 67108864;
        while let Some(arg) = it.next() {
            if path.is_some() {
                return None;
            }
            let (flag, attached) = arg
                .split_once('=')
                .map_or((arg.as_str(), None), |(k, v)| (k, Some(v)));
            let mut operand = || attached.or_else(|| it.next().map(String::as_str));
            match flag {
                "--match" => pattern = operand()?,
                "--format" => format = operand()?,
                "--header" if attached.is_none() => csv = true,
                "--name-key" => name = Some(operand()?.to_owned()),
                "--row-key" => row = Some(operand()?.to_owned()),
                "--filename-key" | "--fk" => filename = Some(operand()?.to_owned()),
                "--max-bytes" => {
                    let n = operand()?;
                    if !n.bytes().all(|b| b.is_ascii_digit()) {
                        return None;
                    }
                    left = n.parse().ok()?;
                    if !(1..=2147483647).contains(&left) {
                        return None;
                    }
                }
                _ if !arg.starts_with('-') => path = Some(arg.clone()),
                _ => return None,
            }
        }
        let mut fields = HashSet::new();
        for key in [&name, &row, &filename].into_iter().flatten() {
            if !fields.insert(key)
                || key.starts_with(['!', '@', '#'])
                || key.contains(['/', '\\'])
                || matches!(key.as_str(), "" | "__proto__" | "constructor" | "prototype")
            {
                return None;
            }
        }
        if format != if csv { "csv" } else { "jsonl" } {
            return None;
        }
        let glob = regex::escape(pattern)
            .replace(r"\*", ".*")
            .replace(r"\?", ".");
        let pattern = Regex::new(&format!("(?s)^{glob}$")).ok()?;
        Some(Self {
            pattern,
            csv,
            name,
            row,
            filename,
            path: path?,
            left,
        })
    }

    fn member(
        &mut self,
        name: &str,
        size: u64,
        reader: impl Read,
        emit: &mut impl FnMut(&Row) -> io::Result<()>,
    ) -> io::Result<()> {
        self.left = self
            .left
            .checked_sub(size)
            .ok_or_else(|| invalid("archive byte limit exceeded"))?;
        let mut bytes = Vec::new();
        // Never rely on advertised ZIP sizes to limit the inflater.
        reader.take(size + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != size {
            return Err(invalid("member length mismatch"));
        }
        if !self.pattern.is_match(name) {
            return Ok(());
        }
        if bytes.starts_with(b"PK\x03\x04")
            || bytes.starts_with(b"PK\x05\x06")
            || bytes.get(257..262) == Some(b"ustar")
        {
            return Err(invalid("nested archive"));
        }
        let contents = std::str::from_utf8(&bytes).map_err(|_| invalid("expected UTF-8"))?;
        if self.csv && contents.lines().any(|line| line.ends_with('\r')) {
            return Err(invalid("bare CR at end of CSV line"));
        }
        let mut lines = contents.lines();
        let columns = if self.csv {
            let fields = crate::delimited::strict_csv_line(
                lines.next().ok_or_else(|| invalid("missing CSV header"))?,
            )
            .ok_or_else(|| invalid("invalid CSV header"))?;
            let mut seen = HashSet::new();
            if fields.iter().any(|f| f.is_empty() || !seen.insert(f)) {
                return Err(invalid("invalid CSV header"));
            }
            Some(fields)
        } else {
            None
        };
        for (index, line) in lines.enumerate() {
            let mut record: Row = if let Some(fields) = &columns {
                let cells = crate::delimited::strict_csv_line(line)
                    .filter(|cells| cells.len() == fields.len())
                    .ok_or_else(|| invalid("invalid CSV row"))?;
                fields
                    .iter()
                    .cloned()
                    .zip(cells.into_iter().map(Value::String))
                    .collect()
            } else {
                crate::json::decode(line.as_bytes(), true)
                    .ok_or_else(|| invalid("expected a JSON object"))?
            };
            for (key, value) in [
                (&self.name, Value::from(name)),
                (&self.row, Value::from((index + 1) as i64)),
                (&self.filename, Value::from(self.path.as_str())),
            ] {
                if let Some(key) = key {
                    if record.insert(key.clone(), value).is_some() {
                        return Err(invalid("metadata field already exists"));
                    }
                }
            }
            emit(&record)?;
        }
        Ok(())
    }

    fn zip(
        &mut self,
        mut file: File,
        emit: &mut impl FnMut(&Row) -> io::Result<()>,
    ) -> io::Result<()> {
        check_directory(&mut file)?;
        file.rewind()?;
        // ZipArchive indexes by name and would silently lose duplicate entries.
        // Use independent file offsets for central directory and member data.
        let mut archive = ZipIterable::try_new(file, Default::default())
            .map_err(io::Error::other)?
            .enforce_header_consistency(true);
        let mut entries = archive
            .files_with_reader(File::open(&self.path)?, Default::default())
            .map_err(io::Error::other)?;
        while let Some(entry) = entries.next() {
            let mut entry = entry.map_err(io::Error::other)?;
            if entry.is_dir() && entry.size() == 0 {
                continue;
            }
            if entry
                .unix_mode()
                .is_some_and(|mode| !matches!(mode >> 12, 0 | 8))
                || !entry.is_file()
                || entry.encrypted()
                || !matches!(
                    entry.compression(),
                    CompressionMethod::Stored | CompressionMethod::Deflated
                )
            {
                return Err(invalid("unsupported ZIP member"));
            }
            let name = text(entry.name_raw())?.to_owned();
            self.member(&name, entry.size(), &mut entry, emit)?;
        }
        Ok(())
    }

    fn tar(
        &mut self,
        mut file: File,
        emit: &mut impl FnMut(&Row) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut header = [0; 512];
        loop {
            file.read_exact(&mut header)?;
            if header == [0; 512] {
                file.read_exact(&mut header)?;
                if header != [0; 512] {
                    return Err(invalid("invalid tar ending"));
                }
                return Ok(());
            }
            let checksum = octal(&header[148..156])?;
            header[148..156].fill(b' ');
            if checksum != header.iter().map(|b| u64::from(*b)).sum::<u64>() {
                return Err(invalid("tar checksum mismatch"));
            }
            let size = octal(&header[124..136])?;
            match header[156] {
                b'5' if size == 0 => continue,
                b'0' | 0 => {}
                _ => return Err(invalid("unsupported tar member")),
            }
            let name = text(&header[..100])?;
            let prefix = text(&header[345..500])?;
            let name = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            self.member(&name, size, (&mut file).take(size), emit)?;
            file.seek_relative(((512 - size % 512) % 512) as i64)?;
        }
    }
}

fn text(bytes: &[u8]) -> io::Result<&str> {
    std::str::from_utf8(bytes.split(|b| *b == 0).next().unwrap_or_default())
        .map_err(|_| invalid("invalid member name"))
}

fn octal(bytes: &[u8]) -> io::Result<u64> {
    u64::from_str_radix(text(bytes)?.trim(), 8).map_err(|_| invalid("invalid tar number"))
}

pub fn run(args: &[String], out: &mut impl Write) -> io::Result<i32> {
    records(Source::from_args(args)?, &mut |row| {
        write_row(out, row)?;
        writeln!(out)
    })?;
    Ok(0)
}

pub(crate) fn records(
    mut source: Source,
    emit: &mut impl FnMut(&Row) -> io::Result<()>,
) -> io::Result<()> {
    if !std::fs::metadata(&source.path)?.is_file() {
        return Err(invalid("expected a regular archive"));
    }
    let mut file = File::open(&source.path)?;
    // A tar header begins with the member name, and PKG/data.jsonl is a
    // name. Only a complete ZIP signature marks a ZIP file.
    let mut magic = [0; 4];
    let read = file.read(&mut magic)?;
    file.rewind()?;
    if read == 4 && matches!(&magic, b"PK\x03\x04" | b"PK\x05\x06" | b"PK\x07\x08") {
        source.zip(file, emit)?;
    } else {
        source.tar(file, emit)?;
    }
    Ok(())
}

// ZipIterable stops at the advertised count. Check that it describes the
// entire classic directory, including when an archive claims to be empty.
fn check_directory(file: &mut File) -> io::Result<()> {
    let size = file.metadata()?.len();
    let start = size.saturating_sub(65557);
    file.seek(SeekFrom::Start(start))?;
    let mut tail = vec![0; (size - start) as usize];
    file.read_exact(&mut tail)?;
    let end = tail
        .windows(4)
        .rposition(|sig| sig == b"PK\x05\x06")
        .ok_or_else(|| invalid("missing ZIP directory"))?;
    let e = &tail[end..];
    let word = |b: &[u8], i| u16::from_le_bytes([b[i], b[i + 1]]) as u64;
    let long = |i| word(e, i) + (word(e, i + 2) << 16);
    if e.len() < 22
        || 22 + word(e, 20) != e.len() as u64
        || long(4) != 0
        || word(e, 8) != word(e, 10)
        || word(e, 10) == 65535
        || long(12) == u32::MAX as u64
        || long(16) == u32::MAX as u64
        || long(12) + long(16) != start + end as u64
    {
        return Err(invalid("invalid, multi-volume or ZIP64 directory"));
    }
    file.seek(SeekFrom::Start(long(16)))?;
    for _ in 0..word(e, 10) {
        let mut header = [0; 46];
        file.read_exact(&mut header)?;
        if &header[..4] != b"PK\x01\x02" {
            return Err(invalid("invalid ZIP directory entry"));
        }
        if [20, 24, 42]
            .into_iter()
            .any(|i| header[i..i + 4] == [0xff; 4])
        {
            return Err(invalid("unsupported ZIP64 member"));
        }
        let extra = word(&header, 28) + word(&header, 30) + word(&header, 32);
        file.seek(SeekFrom::Current(extra as i64))?;
    }
    if file.stream_position()? != start + end as u64 {
        return Err(invalid("inconsistent ZIP member count"));
    }
    Ok(())
}
