//! Operators which need the end of the stream before they can emit output.
use crate::value::Value;
use crate::{
    expr::{scalar, Row},
    stream::decode,
};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, BufWriter, Read, Seek, Write},
};
use tempfile::{spooled_tempfile, SpooledTempFile};
use unicode_width::UnicodeWidthStr;

/// Decode a record without ever printing. Only a line that is not an
/// object can draw a warning from `decode`, so such a line counts as a
/// failure here and the caller decodes it again where warnings belong:
/// on the main thread, in input order.
pub(crate) fn quiet(line: &[u8]) -> Option<Row> {
    let text = line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line);
    let first = text.iter().find(|b| !matches!(b, b' ' | b'\n' | b'\r' | b'\t'))?;
    (*first == b'{').then(|| decode(line, false)).flatten()
}

const MEMORY: usize = 8 * 1024 * 1024;
/// Bytes read before the worker pool starts. See docs/native/multicore.md.
const POOL_AFTER: u64 = 1024 * 1024;

use crate::collate::Aggregate;

struct Table {
    first: bool,
    patterns: Vec<String>,
    dynamic: bool,
    names: Vec<String>,
    widths: Vec<usize>,
    lines: BufWriter<SpooledTempFile>,
    header: bool,
    separator: Option<String>,
    clear: bool,
}
fn table_text(row: &Row, key: &str) -> io::Result<String> {
    let v = crate::expr::lookup(row, key).unwrap_or(&Value::Null);
    match v.inner() {
        // totable JSON-encodes all references, including nested recs
        // records. A user object can throw while being serialized.
        Value::Bool(_)
        | Value::Object(_)
        | Value::Record(_)
        | Value::Array(_)
        | Value::PerlRef(_) => {
            let mut text = Vec::new();
            v.write(&mut text)?;
            String::from_utf8(text).map_err(io::Error::other)
        }
        _ => Ok(scalar(v).unwrap()),
    }
}

impl Table {
    fn push(&mut self, row: &Row, id: Option<u64>) -> io::Result<bool> {
        if self.first && id.is_some_and(Value::is_annotation) && self.patterns.is_empty() {
            // Tied and ordinary inputs can resolve different names for
            // the same literal spec, so expand it for each row.
            self.patterns = std::mem::take(&mut self.names);
            self.widths.clear();
        }
        self.first = false;
        let mut probe = std::borrow::Cow::Borrowed(row);
        for pattern in &mut self.patterns {
            if let Some(k) = pattern.strip_prefix('@') {
                *pattern = crate::expr::group_guess(&probe, k);
                if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                    crate::expr::path_mut(probe.to_mut(), pattern);
                }
            }
            let mut new_names = if pattern == "!.!returnrefs!sort" {
                row.keys().filter(|k| !k.is_empty()).cloned().collect()
            } else {
                crate::groups::available(pattern, row)?
            };
            // KeyGroups first checks a cached accessor (indexed by
            // hyphen-joined components), then walks the actual path to
            // get its column name. A previously selected literal can
            // satisfy that check even when the path has no parent.
            if new_names.is_empty()
                && pattern.contains('/')
                && !pattern.starts_with('!')
                && !pattern.contains('\\')
                && self.names.contains(&pattern.replace('/', "-"))
                && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
            {
                if !self.names.iter().any(String::is_empty) {
                    eprintln!("Use of uninitialized value $key in hash element");
                }
                new_names.push(String::new());
            }
            if pattern.starts_with('!')
                && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
            {
                // A literal key such as "h/v" is selected by the regex
                // walk, then read back as a path. This can also change
                // the displayed value of the parent column.
                for key in &new_names {
                    if key.contains('/')
                        && row.contains_key(key)
                        && !crate::groups::missing_tied(row, key, id)
                    {
                        crate::expr::path_mut(probe.to_mut(), key);
                    }
                }
            }
            crate::groups::annotation_keys(row, &mut new_names, id);
            for name in new_names {
                crate::groups::check_index(&name, row)?;
                if !self.names.contains(&name) {
                    self.names.push(name.clone());
                    self.widths.push(0)
                }
                if self.dynamic {
                    let i = self.names.iter().position(|k| k == &name).unwrap();
                    self.widths[i] = self.widths[i].max(table_text(row, &name)?.width());
                }
            }
        }
        if self.dynamic {
            // Perl sizes only fields selected on this record, then displays
            // every selected column on every row. A scalar on a later row
            // can reveal arrays and hashes omitted by an earlier regex walk.
            crate::value::write_operands(&mut self.lines, &probe)?;
            writeln!(self.lines)?;
            return Ok(true);
        }
        // A later record may introduce columns. Earlier records implicitly
        // supply empty cells for those columns, without rewriting the spool.
        self.lines
            .write_all(&(self.names.len() as u64).to_le_bytes())?;
        for (k, w) in self.names.iter().zip(&mut self.widths) {
            let text = table_text(&probe, k)?;
            // Widths are measured in key order, before a later slash
            // key can vivify its earlier parent. Rendering happens last.
            let width = if matches!(probe, std::borrow::Cow::Owned(_)) && !k.contains('/') {
                table_text(row, k)?.width()
            } else {
                text.width()
            };
            *w = (*w).max(width);
            self.lines.write_all(&(text.len() as u64).to_le_bytes())?;
            self.lines.write_all(text.as_bytes())?;
        }
        Ok(true)
    }

    fn finish(mut self, out: &mut impl Write) -> io::Result<()> {
        let empty = self.lines.stream_position()? == 0;
        // A late column can refer back to a field already spooled
        // under another name by a preceding in-memory stage.
        let mut aliases = vec![];
        for (i, key) in self.names.iter().enumerate() {
            if let Some(alias) = crate::expr::chain_alias(key) {
                if let Some(j) = self.names[..i].iter().position(|n| n == &alias) {
                    self.widths[i] = self.widths[i].max(self.widths[j]);
                    aliases.push((i, j, Vec::new()));
                }
            }
        }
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
        let mut last = vec![String::new(); self.names.len()];
        while !buf.fill_buf()?.is_empty() {
            let mut size = [0; 8];
            let row = if self.dynamic {
                storage.clear();
                buf.read_until(b'\n', &mut storage)?;
                let row = crate::json::internal_input(true, || decode(&storage, false))
                    .ok_or_else(|| io::Error::other("invalid table spool"))?;
                for name in &self.names {
                    crate::groups::container_exists(&row, name)?;
                }
                Some(row)
            } else {
                buf.read_exact(&mut size)?;
                None
            };
            let count = u64::from_le_bytes(size) as usize;
            for i in 0..self.names.len() {
                if let Some(row) = &row {
                    storage = table_text(row, &self.names[i])?.into_bytes();
                } else if i < count {
                    buf.read_exact(&mut size)?;
                    storage.resize(u64::from_le_bytes(size) as usize, 0);
                    buf.read_exact(&mut storage)?;
                    for (dest, src, cell) in &mut aliases {
                        if *src == i && *dest >= count {
                            cell.clone_from(&storage);
                        }
                    }
                } else if let Some((_, _, cell)) = aliases
                    .iter()
                    .find(|(dest, src, _)| *dest == i && *src < count)
                {
                    storage.clone_from(cell)
                } else {
                    storage.clear()
                }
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
                        pad = self.widths[i].saturating_sub(value.width())
                    )?;
                }
            }
            writeln!(out)?;
        }
        Ok(())
    }
}

enum Kind {
    Group(Box<Aggregate>),
    Table(Table),
    Sort(crate::sort::Sort),
}
pub struct Bulk {
    kind: Kind,
    file: Option<String>,
}
impl Bulk {
    pub fn link_window(&mut self, buffered: bool) {
        if let Kind::Group(a) = &mut self.kind {
            a.link_window(buffered)
        }
    }
    pub fn retains_values(&self) -> bool {
        match &self.kind {
            Kind::Group(a) => a.retains_values(),
            _ => true,
        }
    }
    pub fn flat_sort(&self) -> bool {
        matches!(&self.kind,Kind::Sort(s) if s.flat_keys())
    }
    pub fn parse(args: &[String]) -> Option<Self> {
        let cmd = args[0].as_str();
        if !matches!(cmd, "sort" | "collate" | "multiplex" | "totable") {
            return None;
        }
        let mut opts = &args[1..];
        let mut file = None;
        if opts
            .last()
            .is_some_and(|p| !p.starts_with('-') && crate::files::is_input(p))
            && opts.len() % 2 == 1
            && matches!(cmd, "collate" | "sort" | "totable")
        {
            file = opts.last().cloned();
            opts = &opts[..opts.len() - 1];
        }
        let kind = match cmd {
            "sort" => Kind::Sort(crate::sort::Sort::parse(opts)?),
            "collate" => Kind::Group(Box::new(Aggregate::parse(opts)?)),
            "multiplex" => Kind::Group(Box::new(Aggregate::multiplex(opts)?)),
            "totable" => {
                let mut patterns = vec![];
                let mut header = true;
                let mut clear = false;
                let mut spreadsheet = false;
                let mut delim = "\t".to_string();
                let mut it = opts.iter();
                while let Some(flag) = it.next() {
                    match flag.as_str() {
                        "-k" | "--k" | "--key" | "-f" | "--field" => {
                            let mut keys = it.next()?.as_str();
                            if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                                // Perl split drops all trailing empty fields.
                                // An empty list keeps the default column set.
                                keys = keys.trim_end_matches(',');
                                if keys.is_empty() {
                                    continue;
                                }
                                if keys.starts_with(',') || keys.contains(",,") {
                                    eprintln!("Use of uninitialized value $key in hash element");
                                }
                            }
                            patterns.extend(
                                keys.split(',')
                                    .map(|k| crate::groups::canonical_key(k).to_owned()),
                            );
                        }
                        "-n" | "--no-header" => header = false,
                        "-s" | "--spreadsheet" => spreadsheet = true,
                        "-d" | "--delim" => delim = it.next()?.clone(),
                        "--clear" => clear = true,
                        _ => return None,
                    }
                }
                if patterns.is_empty() {
                    patterns.push("!.!returnrefs!sort".into())
                }
                let mut names = vec![];
                if patterns
                    .iter()
                    .all(|spec| !spec.contains(['!', '@', '/', '#']))
                {
                    for k in patterns.iter().flat_map(|s| s.split(',')) {
                        if !names.iter().any(|n| n == k) {
                            names.push(k.to_owned());
                        }
                    }
                    patterns.clear();
                }
                Kind::Table(Table {
                    first: true,
                    dynamic: !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
                        && patterns
                            .iter()
                            .any(|s| s.starts_with('!') && s != "!.!returnrefs!sort"),
                    patterns,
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

    pub fn run(mut self, _args: &[String], out: &mut impl Write) -> io::Result<i32> {
        let mut consumed = 0;
        #[cfg(target_os = "linux")]
        if self.file.is_none() && crate::handoff::enabled() {
            if matches!(&self.kind, Kind::Group(a) if a.shares_stdin()) {
                crate::handoff::trace("stdin=json reason=shared-stdin");
            } else if let Some(mut reader) = crate::handoff::Reader::open() {
                let mut projection = None;
                while let Some(event) = reader.next() {
                    let crate::handoff::Event::Rows(mut rows) = event else {
                        out.flush()?;
                        continue;
                    };
                    while let Some(frame) = rows.next()? {
                        consumed += 1;
                        if let Kind::Sort(sort) = &mut self.kind {
                            if !sort.push_frame(frame)? {
                                return Ok(crate::json::invalid_at(b"{}", false, consumed));
                            }
                            continue;
                        }
                        if let (Kind::Group(a), Some(plan)) = (&mut self.kind, &mut projection) {
                            let record = frame.record();
                            if a.push_projected(plan, |key| record.get(key))? {
                                continue;
                            }
                        }
                        if !self.accept(frame.into_row(), out)? {
                            return Ok(crate::json::invalid_at(b"{}", false, consumed));
                        }
                        if consumed == 1 {
                            if let Kind::Group(a) = &self.kind {
                                projection = a.projection();
                            }
                        }
                    }
                }
                // Only Event::Flush ends a write across a switch to stdin.
                drop(reader);
            }
        }
        if let Some(path) = self.file.take() {
            return self.read_file(File::open(path)?, out);
        }
        #[cfg(any(unix, windows))]
        let ready = crate::parallel::readiness(&io::stdin());
        #[cfg(not(any(unix, windows)))]
        let ready = || None;
        self.read_from(io::stdin(), &ready, out, consumed)
    }
    /// Read a named input, which can be a regular file or a FIFO.
    pub fn read_file(self, file: File, out: &mut impl Write) -> io::Result<i32> {
        #[cfg(any(unix, windows))]
        let ready = crate::parallel::readiness(&file);
        #[cfg(not(any(unix, windows)))]
        let ready = || None;
        self.read_ready(file, &ready, out)
    }
    /// Read on this thread only. The caller cannot say whether a read
    /// from `src` would wait, so nothing may be held back behind one.
    pub fn read(self, src: impl Read, out: &mut impl Write) -> io::Result<i32> {
        self.read_ready(src, &|| None, out)
    }
    /// `ready` tells whether a read from `src` returns without waiting.
    pub fn read_ready(
        self,
        src: impl Read,
        ready: &dyn Fn() -> Option<bool>,
        out: &mut impl Write,
    ) -> io::Result<i32> {
        self.read_from(src, ready, out, 0)
    }
    fn read_from(
        mut self,
        src: impl Read,
        ready: &dyn Fn() -> Option<bool>,
        out: &mut impl Write,
        mut line_number: u64,
    ) -> io::Result<i32> {
        // Thread-local decoding modes do not reach worker threads. Leave
        // any input read under one of them to this thread.
        let mut pooled = ready().is_some()
            && !crate::json::is_internal()
            && !crate::value::is_intermediate();
        // Small blocks keep the sequential loop in the cache. The pool
        // takes over the source itself and reads its own pieces.
        let capacity = 128 * 1024;
        let mut seen = 0_u64;
        let mut r = BufReader::with_capacity(capacity, src);
        if r.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
            r.consume(3);
        }
        let mut extra = Vec::new();
        let mut cache = crate::flat::Cache::default();
        // Bind once, on the first block that can use a projection. Earlier
        // blocks may already have established the group keys.
        let mut projection = None;
        loop {
            // A pipe can have complete rows available without reaching EOF
            // or filling an entire batch. Only wait for a partial record.
            crate::stream::before_line(&r, out)?;
            if pooled && (seen >= POOL_AFTER || crate::jobs::forced()) {
                pooled = crate::jobs::parallel();
            }
            if pooled && (seen >= POOL_AFTER || crate::jobs::forced()) {
                // The first records have fixed the keys. Workers parse the
                // rest and this thread applies their rows in input order.
                let keys = match &self.kind {
                    Kind::Sort(s) => s.keys(),
                    _ => None,
                };
                if keys.is_some() || !matches!(self.kind, Kind::Sort(_)) {
                    let carry = r.buffer().to_vec();
                    r.consume(carry.len());
                    let status =
                        self.pool(carry, r.get_mut(), ready, keys, &mut line_number, out)?;
                    if let Some(status) = status {
                        return Ok(status);
                    }
                    break;
                }
            }
            let buf = r.fill_buf()?;
            if buf.is_empty() {
                break;
            }
            let mut consumed = 0;
            let block = if let Some(end) = memchr::memrchr(b'\n', buf) {
                consumed = end + 1;
                &buf[..consumed]
            } else {
                extra.clear();
                r.read_until(10, &mut extra)?;
                extra.as_slice()
            };
            seen += block.len() as u64;
            let mut lines = Vec::new();
            if consumed == 0 {
                // read_until completed one record, possibly at EOF.
                lines.push(block.strip_suffix(b"\n").unwrap_or(block));
            } else {
                let mut start = 0;
                for end in memchr::memchr_iter(10, block) {
                    lines.push(&block[start..end]);
                    start = end + 1;
                }
            }
            if let Kind::Sort(s) = &mut self.kind {
                for line in lines {
                    line_number += 1;
                    if !s.push_cached(line, Some(&mut cache))? {
                        return Ok(crate::json::invalid_at(line, false, line_number));
                    }
                }
                r.consume(consumed);
                continue;
            }
            let mut lines = lines.as_slice();
            // Accepted top-level arrays and scalars can warn during decode.
            // Leave their entire block to the existing reader, including
            // its diagnostic order when another line in the block fails.
            let group = match &mut self.kind {
                Kind::Group(a)
                    if !matches!(projection, Some(None))
                        && lines.iter().all(|s| s.trim_ascii_start().starts_with(b"{")) =>
                {
                    Some(a)
                }
                _ => None,
            };
            if let Some(a) = group {
                if line_number == 0 && !lines.is_empty() {
                    let Some(row) = decode(lines[0], false) else {
                        return Ok(crate::json::invalid_at(lines[0], false, 1));
                    };
                    a.push(&row, out)?;
                    line_number = 1;
                    lines = &lines[1..];
                }
                if let Some(plan) = projection.get_or_insert_with(|| a.projection()) {
                    for &line in lines {
                        line_number += 1;
                        if let Some(record) = cache.parse(line, false) {
                            if a.push_projected(plan, |key| record.get(key))? {
                                continue;
                            }
                        } else if let Some(flat) = cache.compact(line, false) {
                            // A stream with a new key on every record can
                            // still supply the same small set of operands.
                            if a.push_projected(plan, |key| flat.get(key))? {
                                continue;
                            }
                        }
                        let Some(row) = decode(line, false) else {
                            return Ok(crate::json::invalid_at(line, false, line_number));
                        };
                        a.push(&row, out)?;
                    }
                    r.consume(consumed);
                    continue;
                }
            }
            // This loop is sequential. Parallel work goes through `pool`.
            // Decode the block without diagnostics first. If a line needs
            // one, the loop below prints each exactly once and in order.
            let rows: Option<Vec<_>> = lines.iter().map(|line| quiet(line)).collect();
            if let Some(rows) = rows {
                for (line, row) in lines.iter().zip(rows) {
                    line_number += 1;
                    if !self.accept(row, out)? {
                        return Ok(crate::json::invalid_at(line, false, line_number));
                    }
                }
            } else {
                // Preserve the output from incremental groups up to the first
                // invalid line. No row in this batch has been applied yet.
                for line in lines {
                    line_number += 1;
                    let Some(row) = decode(line, false) else {
                        return Ok(crate::json::invalid_at(line, false, line_number));
                    };
                    if !self.accept(row, out)? {
                        return Ok(crate::json::invalid_at(line, false, line_number));
                    }
                }
            }
            r.consume(consumed);
        }
        self.finish(out)?;
        Ok(0)
    }
    /// Parse the rest of the input on worker threads. Each piece comes
    /// back as selected values, decoded rows or sort entries and is applied in
    /// input order exactly as the sequential loop applies a block. Returns
    /// the status of a failed line, or None at the end of the input.
    fn pool(
        &mut self,
        carry: Vec<u8>,
        source: &mut impl Read,
        ready: &dyn Fn() -> Option<bool>,
        keys: Option<crate::sort::Keys>,
        line_number: &mut u64,
        out: &mut impl Write,
    ) -> io::Result<Option<i32>> {
        use crate::parallel::Verdict;
        let projection = match &self.kind {
            Kind::Group(a) => a.projection(),
            _ => None,
        };
        enum Decoded {
            Row(Row),
            // First operand in the piece's flat buffer of projected values.
            Fields(usize),
        }
        #[derive(Default)]
        struct Parsed {
            rows: Vec<Decoded>,
            values: Vec<Value>,
            /// Where the line of each row starts in the piece.
            starts: Vec<usize>,
            batch: crate::sort::Batch,
            /// Where the first line that failed to decode starts.
            failed: Option<usize>,
        }
        let work = |cache: &mut crate::flat::Cache, piece: &[u8], parsed: &mut Parsed| {
            parsed.rows.clear();
            parsed.starts.clear();
            parsed.values.clear();
            parsed.failed = None;
            if let Some(keys) = &keys {
                return keys.prepare(piece, &mut parsed.batch, cache);
            }
            let mut start = 0;
            for end in memchr::memchr_iter(10, piece).chain(std::iter::once(piece.len())) {
                if start == piece.len() {
                    break;
                }
                let line = &piece[start..end];
                let mark = parsed.values.len();
                let projected = projection.as_ref().is_some_and(|plan| {
                    if let Some(record) = cache.parse(line, false) {
                        plan.append(|key| record.get(key), &mut parsed.values)
                    } else if let Some(flat) = cache.compact(line, false) {
                        plan.append(|key| flat.get(key), &mut parsed.values)
                    } else {
                        false
                    }
                });
                let row = if projected {
                    Decoded::Fields(mark)
                } else if let Some(row) = quiet(line) {
                    Decoded::Row(row)
                } else {
                    parsed.failed = Some(start);
                    return;
                };
                parsed.rows.push(row);
                parsed.starts.push(start);
                start = end + 1;
            }
        };
        let out = std::cell::RefCell::new(out);
        let ended = crate::parallel::scope(
            crate::jobs::threads(),
            None,
            crate::parallel::STRIDE,
            crate::flat::Cache::default,
            work,
            |engine| {
                engine.stream(
                    source,
                    ready,
                    carry,
                    crate::jobs::grain(crate::parallel::PIPE_PIECE),
                    |parsed: &mut Parsed, piece: &[u8]| {
                        let out = &mut *out.borrow_mut();
                        if let Kind::Sort(sort) = &mut self.kind {
                            let failed = sort.accept(&parsed.batch, piece, line_number)?;
                            return Ok(match failed {
                                Some((start, end)) => Verdict::Stop(crate::json::invalid_at(
                                    &piece[start..end],
                                    false,
                                    *line_number,
                                )),
                                None => Verdict::Next,
                            });
                        }
                        // The rows stay in `parsed` and go back to the
                        // worker that allocated them, which frees them.
                        for (row, &start) in parsed.rows.iter().zip(&parsed.starts) {
                            *line_number += 1;
                            let accepted = match (&mut self.kind, row) {
                                (Kind::Group(a), Decoded::Fields(first)) => {
                                    a.push_values(
                                        projection.as_ref().unwrap(),
                                        &parsed.values[*first..],
                                    )?;
                                    true
                                }
                                (Kind::Group(a), Decoded::Row(row)) => {
                                    a.push(row, out)?;
                                    true
                                }
                                (Kind::Table(t), Decoded::Row(row)) => t.push(row, None)?,
                                _ => unreachable!(),
                            };
                            if !accepted {
                                let end = memchr::memchr(10, &piece[start..])
                                    .map_or(piece.len(), |end| start + end);
                                return Ok(Verdict::Stop(crate::json::invalid_at(
                                    &piece[start..end],
                                    false,
                                    *line_number,
                                )));
                            }
                        }
                        let Some(mut start) = parsed.failed else {
                            return Ok(Verdict::Next);
                        };
                        // Decode again on this thread, which owns the
                        // diagnostic state, as the sequential loop does.
                        let rest = &piece[start..];
                        for end in
                            memchr::memchr_iter(10, rest).chain(std::iter::once(rest.len()))
                        {
                            let end = end + (piece.len() - rest.len());
                            if start == piece.len() {
                                break;
                            }
                            let line = &piece[start..end];
                            *line_number += 1;
                            let row = decode(line, false).map(|row| self.accept(row, out));
                            if !matches!(row.transpose()?, Some(true)) {
                                return Ok(Verdict::Stop(crate::json::invalid_at(
                                    line,
                                    false,
                                    *line_number,
                                )));
                            }
                            start = end + 1;
                        }
                        Ok(Verdict::Next)
                    },
                    || out.borrow_mut().flush(),
                )
            },
        )?;
        Ok(ended.status)
    }
    fn accept(&mut self, row: Row, out: &mut impl Write) -> io::Result<bool> {
        match &mut self.kind {
            Kind::Group(a) => a.push(&row, out).map(|_| true),
            Kind::Table(t) => t.push(&row, None),
            Kind::Sort(_) => unreachable!(),
        }
    }
    pub fn push(&mut self, line: &[u8], out: &mut Vec<u8>) -> io::Result<()> {
        if let Kind::Sort(s) = &mut self.kind {
            if !s.push_line(line)? {
                return Err(crate::status_error(crate::json::invalid(line, false)));
            }
            return Ok(());
        }
        let row = decode(line, false)
            .ok_or_else(|| crate::status_error(crate::json::invalid(line, false)))?;
        self.push_tagged(&row, crate::json::frame_id(line), out)
    }
    pub fn push_tagged(&mut self, row: &Row, id: Option<u64>, out: &mut Vec<u8>) -> io::Result<()> {
        if id.is_some_and(|id| id & crate::json::UNBLESSED != 0)
            && match &self.kind {
                Kind::Group(a) => a.requires_record(),
                Kind::Table(_) => true,
                Kind::Sort(_) => false,
            }
        {
            eprintln!("Can't call method on unblessed reference");
            return Err(crate::status_error(255));
        }
        match &mut self.kind {
            Kind::Group(a) => a.push_tagged(row, id.map(|i| i & !crate::json::UNBLESSED), out),
            Kind::Table(t) => t.push(row, id).map(|_| ()),
            Kind::Sort(s) => {
                let mut line = vec![];
                // Sorting still needs nested reference tags to recognize
                // missing keys in tied hashes, even in the final stage.
                crate::value::write_operands(&mut line, row)?;
                // Even the last sort must inspect class metadata before
                // deciding whether the records can be compared.
                if let Some(id) = id {
                    crate::value::write_id(&mut line, id)?;
                }
                s.push_line(&line)?
                    .then_some(())
                    .ok_or_else(|| io::Error::other("invalid sort record"))
            }
        }
    }
    pub fn finish(self, out: &mut impl Write) -> io::Result<()> {
        match self.kind {
            Kind::Group(a) => a.finish(out)?,
            Kind::Table(t) => t.finish(out)?,
            Kind::Sort(s) => s.finish(out)?,
        }
        Ok(())
    }
}
