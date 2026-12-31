//! Stable external sort. Sequence numbers break ties across runs, including
//! when -r reverses Perl's final (already stable) sequence.
use crate::expr::{key, lookup, scalar, Row};
use std::{
    cmp::Ordering,
    collections::BinaryHeap,
    fs::File,
    io::{self, BufReader, BufWriter, Seek, Write},
};
use tempfile::tempfile;

#[derive(PartialOrd, Ord, PartialEq, Eq)]
pub enum Key {
    Number(u128),
    Bytes(Vec<u8>),
}
type Entry = (Key, u64, Vec<u8>);

#[derive(PartialEq, Eq)]
struct Head {
    entry: Entry,
    run: usize,
    reverse: bool,
}
impl Ord for Head {
    fn cmp(&self, other: &Self) -> Ordering {
        let cmp = self.entry.cmp(&other.entry).then(self.run.cmp(&other.run));
        if self.reverse {
            cmp
        } else {
            cmp.reverse()
        }
    }
}
impl PartialOrd for Head {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
const RUN_BYTES: usize = 64 * 1024 * 1024;
const FAN_IN: usize = 32;

#[derive(Clone)]
struct Field {
    name: String,
    numeric: bool,
    descending: bool,
    all: bool,
}

pub struct Sort {
    fields: Vec<Field>,
    first: Option<(Row, Option<u64>)>,
    numeric: bool,
    lazy_columns: bool,
    invalid: Option<String>,
    reverse: bool,
    records: Vec<Entry>,
    runs: Vec<File>,
    seq: u64,
    bytes: usize,
    limit: usize,
    /// Time ordering runs, writing them and merging, for RECS_TRACE_JOBS.
    spent: [std::time::Duration; 3],
}

impl Sort {
    pub fn flat_keys(&self) -> bool {
        !self.fields.is_empty() && self.fields.iter().all(|f| !f.all && !f.name.contains('/'))
    }
    pub fn parse(args: &[String]) -> Option<Self> {
        let mut it = args.iter();
        let mut reverse = false;
        let mut fields = vec![];
        let mut invalid = None;
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "-r" | "--reverse" => reverse = true,
                "--key" | "-k" => {
                    for spec in it
                        .next()?
                        .trim_end_matches(',')
                        .split(',')
                        .filter(|k| !k.is_empty())
                    {
                        let (name, kind) = spec.rsplit_once('=').unwrap_or((spec, ""));
                        let name = crate::groups::canonical_key(name);
                        if name.is_empty() {
                            return None;
                        }
                        let descending = kind.starts_with('-');
                        let kind = kind.strip_prefix(['+', '-']).unwrap_or(kind);
                        let all = kind.ends_with('*');
                        let numeric = match kind.strip_suffix('*').unwrap_or(kind) {
                            "n" | "num" | "nat" | "natural" | "numeric" => true,
                            "" | "l" | "lex" | "lexical" => false,
                            other => {
                                invalid.get_or_insert_with(|| other.to_owned());
                                false
                            }
                        };
                        crate::expr::register_nested_key(name);
                        fields.push(Field {
                            name: name.into(),
                            numeric,
                            descending,
                            all,
                        });
                    }
                }
                _ => return None,
            }
        }
        let numeric = matches!(fields.as_slice(), [f] if f.numeric && !f.descending && !f.all);
        Some(Self {
            fields,
            first: None,
            numeric,
            lazy_columns: false,
            invalid,
            reverse,
            records: vec![],
            runs: vec![],
            seq: 0,
            bytes: 0,
            limit: RUN_BYTES,
            spent: Default::default(),
        })
    }

    // Mixed stateful chains already own rows. Keep those objects intact,
    // with the same comparator, stable order and final reversal as a run.
    pub(crate) fn order_rows(&mut self, rows: &mut [Row]) -> io::Result<()> {
        if rows.len() < 2 {
            return Ok(());
        }
        if let Some(kind) = &self.invalid {
            eprintln!("Not a valid comparator: {kind}");
            return Err(crate::status_error(255));
        }
        for field in &mut self.fields {
            if let Some(spec) = field.name.strip_prefix('@') {
                field.name = crate::expr::fuzzy(&rows[0], spec);
            }
        }
        for row in rows.iter() {
            self.check_first_key(row, None)?;
        }
        rows.sort_by_cached_key(|row| {
            self.make_key(|k| Some(lookup(row, k).cloned().unwrap_or_default()))
        });
        if self.reverse {
            rows.reverse();
        }
        Ok(())
    }

    pub fn compare(&self, a: &Row, b: &Row) -> Ordering {
        let key =
            |row: &Row| self.make_key(|name| Some(lookup(row, name).cloned().unwrap_or_default()));
        key(a).cmp(&key(b))
    }
    pub fn push_line(&mut self, line: &[u8]) -> io::Result<bool> {
        self.push_cached(line, None)
    }
    pub fn push_cached(
        &mut self,
        line: &[u8],
        cache: Option<&mut crate::flat::Cache>,
    ) -> io::Result<bool> {
        // Perl does not evaluate the comparator for a singleton. Delay
        // resolving absent paths until we actually have a second record.
        if self.invalid.is_some() {
            // The comparator is only invoked during finalization. Continue
            // validating input, but retain at most the singleton result.
            let Some(row) = crate::json::decode(line, false) else {
                return Ok(false);
            };
            if self.seq == 0 {
                self.first = Some((row, crate::json::frame_id(line)));
            }
            self.seq += 1;
            return Ok(true);
        }
        // A prior chain stage can bind a short key to a longer name.
        // Use the same name for both flat and general object decoders.
        if self.seq == 0 && self.first.is_none() {
            for field in &mut self.fields {
                if let Some(name) = crate::expr::chain_alias(&field.name) {
                    field.name = name;
                }
            }
        }
        let id = crate::json::frame_id(line);
        let plain = |tag: &u64| *tag & crate::json::UNBLESSED != 0;
        if self
            .first
            .as_ref()
            .and_then(|(_, tag)| tag.as_ref())
            .is_some_and(plain)
            || ((self.seq != 0 || self.first.is_some()) && id.as_ref().is_some_and(plain))
        {
            eprintln!("Can't call method on unblessed reference");
            return Err(crate::status_error(255));
        }
        if let Some((first, tag)) = self.first.take() {
            if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                for field in &mut self.fields {
                    if let Some(spec) = field.name.strip_prefix('@') {
                        field.name = crate::expr::fuzzy(&first, spec);
                    }
                }
            }
            self.comparable(first, tag)?;
        }
        if id.is_none() {
            if let Some(record) = cache.and_then(|c| c.parse(line, false)) {
                if let Some(k) = self.borrowed_key(|name| record.get(name)) {
                    let mut encoded = Vec::with_capacity(line.len() + 1);
                    if record.write(&mut encoded, None).is_some() {
                        return self.insert(k, encoded);
                    }
                }
            } else if let Some(flat) = crate::flat::Flat::parse(line) {
                if let Some(k) = self.borrowed_key(|name| flat.get(name)) {
                    let mut encoded = Vec::with_capacity(line.len() + 1);
                    if flat.write(&mut encoded, None).is_some() {
                        return self.insert(k, encoded);
                    }
                }
            }
        }
        let Some(row) = crate::json::decode(line, false) else {
            return Ok(false);
        };
        if self.seq == 0 {
            self.first = Some((row, id));
            return Ok(true);
        }
        self.comparable(row, id)
    }
    fn comparable(&mut self, row: Row, id: Option<u64>) -> io::Result<bool> {
        // A later key is only read if the preceding keys tie. It is
        // safe to sort with missing inputs represented by null, but
        // creating those paths eagerly would change the emitted records.
        if self.fields.len() > 1
            && self
                .fields
                .iter()
                .skip(1)
                .any(|f| lookup(&row, &f.name).is_none_or(|v| v.is_null()))
        {
            self.lazy_columns = true;
        }
        self.check_first_key(&row, id)?;
        self.push(&row, id)
    }

    // The projected sorter retains the input line, not the edited row.
    // A borrowed key already passed the no-warning checks. Even when the
    // second key is borrowed it starts comparison of a deferred first row.
    pub(crate) fn check_projected(&mut self, row: Option<Row>) -> io::Result<()> {
        if self.seq == 0 {
            self.first = row.map(|row| (row, None));
        } else {
            if let Some((first, id)) = self.first.take() {
                self.check_first_key(&first, id)?;
            }
            if let Some(row) = row {
                self.check_first_key(&row, None)?;
            }
        }
        Ok(())
    }

    fn check_first_key(&self, row: &Row, id: Option<u64>) -> io::Result<()> {
        for field in self.fields.iter().take(1) {
            let name = field
                .name
                .strip_prefix('@')
                .map(|s| crate::expr::fuzzy(row, s))
                .or_else(|| crate::expr::chain_alias(&field.name));
            let name = name.as_deref().unwrap_or(&field.name);
            crate::expr::bind_chain_key(field.name.trim_start_matches('@'), name);
            crate::groups::container_exists(row, name)?;
            if crate::groups::missing_tied(row, name, id) {
                eprintln!("Use of uninitialized value in comparison");
                continue;
            }
            let Some(v) = crate::expr::read(row, name) else {
                continue;
            };
            if v.is_null() {
                eprintln!("Use of uninitialized value in comparison");
            } else if field.numeric && !(field.all && v.as_str() == Some("ALL")) {
                v.warn_numeric("numeric comparison");
                if v.num().float().is_nan() {
                    // Perl's <=> returns undef when either operand is NaN.
                    eprintln!("Use of uninitialized value $val in numeric ne (!=)");
                }
            }
        }
        Ok(())
    }

    // The first comparison may warn about malformed numbers or undef.
    // Leave those cases on the original path, including singleton delay.
    fn borrowed_key(&self, get: impl Fn(&str) -> Option<crate::value::Value>) -> Option<Key> {
        self.build_key(|f| {
            if !key(&f.name) {
                return None;
            }
            let value = get(&f.name)?;
            (!value.is_null() && (!f.numeric || value.as_str().is_none())).then_some(value)
        })
    }
    fn make_key(&self, get: impl Fn(&str) -> Option<crate::value::Value>) -> Option<Key> {
        self.build_key(|field| get(&field.name))
    }
    // Lexicographically comparable composite keys. Escape NUL and use a
    // smaller terminator so a prefix sorts before any longer field. Flip
    // the sign bit for signed integers and invert descending components.
    fn build_key(&self, get: impl Fn(&Field) -> Option<crate::value::Value>) -> Option<Key> {
        if self.numeric {
            return Some(Key::Number(get(&self.fields[0])?.num().sort_key()));
        }
        let mut bytes = vec![];
        for field in &self.fields {
            let v = get(field)?;
            let start = bytes.len();
            let all = field.all && v.as_str() == Some("ALL");
            if field.all {
                bytes.push(u8::from(all));
            }
            if !all {
                if field.numeric {
                    bytes.extend_from_slice(&v.num().sort_key().to_be_bytes());
                } else {
                    for b in scalar(&v)?.bytes() {
                        bytes.push(b);
                        if b == 0 {
                            bytes.push(255);
                        }
                    }
                    bytes.extend_from_slice(&[0, 0]);
                }
            }
            if field.descending {
                for b in &mut bytes[start..] {
                    *b = !*b;
                }
            }
        }
        Some(Key::Bytes(bytes))
    }
    fn push(&mut self, row: &Row, id: Option<u64>) -> io::Result<bool> {
        let Some(k) = self.make_key(|name| Some(lookup(row, name).cloned().unwrap_or_default()))
        else {
            return Ok(false);
        };
        let mut line = vec![];
        crate::value::write_tagged(&mut line, row, id)?;
        line.push(10);
        self.insert(k, line)
    }
    pub(crate) fn insert(&mut self, k: Key, line: Vec<u8>) -> io::Result<bool> {
        if let Key::Bytes(bytes) = &k {
            self.bytes += bytes.capacity();
        }
        self.bytes += std::mem::size_of::<Entry>() + line.capacity();
        self.records.push((k, self.seq, line));
        self.seq += 1;
        if self.bytes >= self.limit {
            self.spill()?;
        }
        Ok(true)
    }

    fn order(&mut self) {
        let start = std::time::Instant::now();
        self.order_records();
        self.spent[0] += start.elapsed();
    }
    fn order_records(&mut self) {
        let cmp = |a: &Entry, b: &Entry| {
            let ord = a.0.cmp(&b.0).then(a.1.cmp(&b.1));
            if self.reverse {
                ord.reverse()
            } else {
                ord
            }
        };
        // On this thread: the pool's workers are still parsing, and the
        // thread limit counts them.
        self.records.sort_unstable_by(cmp);
    }

    fn spill(&mut self) -> io::Result<()> {
        self.order();
        let start = std::time::Instant::now();
        let mut f = BufWriter::with_capacity(128 * 1024, tempfile()?);
        for entry in self.records.drain(..) {
            write_entry(&mut f, &entry)?;
        }
        self.bytes = 0;
        self.runs.push(f.into_inner()?);
        self.spent[1] += start.elapsed();
        if self.runs.len() == FAN_IN {
            let mut merged = BufWriter::with_capacity(128 * 1024, tempfile()?);
            self.merge(|entry| write_entry(&mut merged, entry))?;
            self.runs.push(merged.into_inner()?);
        }
        Ok(())
    }

    fn runs(&mut self) -> io::Result<Runs> {
        let mut runs = Runs {
            inputs: Vec::new(),
            heap: BinaryHeap::new(),
            numeric: self.numeric,
            reverse: self.reverse,
        };
        for mut file in self.runs.drain(..) {
            file.rewind()?;
            let index = runs.inputs.len();
            runs.inputs.push(BufReader::with_capacity(128 * 1024, file));
            runs.advance(index)?;
        }
        Ok(runs)
    }

    fn merge(&mut self, mut emit: impl FnMut(&Entry) -> io::Result<()>) -> io::Result<()> {
        let mut runs = self.runs()?;
        while let Some(entry) = runs.next()? {
            emit(&entry)?;
        }
        Ok(())
    }

    // The chain orders original input slices, keeping the ordinary
    // stable tie breaker and the same memory limit and spill strategy.
    pub(crate) fn ordered_input(mut self) -> io::Result<impl io::Read> {
        if self.runs.is_empty() {
            self.order();
        } else if !self.records.is_empty() {
            self.spill()?;
        }
        Ok(OrderedInput {
            runs: self.runs()?,
            records: self.records.into_iter(),
            pending: io::Cursor::new(vec![]),
        })
    }

    pub(crate) fn projected_keys(&self) -> Option<Keys> {
        if self.invalid.is_some() || !self.flat_keys() || !self.fields.iter().all(|f| key(&f.name))
        {
            return None;
        }
        Some(Keys(Self {
            fields: self.fields.clone(),
            numeric: self.numeric,
            ..Self::parse(&[])?
        }))
    }

    pub fn finish(mut self, out: &mut impl Write) -> io::Result<()> {
        let start = std::time::Instant::now();
        let runs = self.runs.len();
        let result = self.finish_records(out);
        if crate::jobs::trace() {
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
            eprintln!(
                "recs-sort runs={runs} order_ms={:.1} spill_ms={:.1} finish_ms={:.1}",
                ms(self.spent[0]),
                ms(self.spent[1]),
                ms(start.elapsed()),
            );
        }
        result
    }
    fn finish_records(&mut self, out: &mut impl Write) -> io::Result<()> {
        if let Some(kind) = self.invalid.as_ref().filter(|_| self.seq > 1) {
            eprintln!("Not a valid comparator: {kind}");
            return Err(crate::status_error(255));
        }
        if let Some((single, id)) = self.first.take() {
            crate::value::write_tagged(out, &single, id)?;
            return writeln!(out);
        }
        // Evaluating a secondary comparator also binds its key for
        // subsequent chain stages, but only when a tie exists. Detect
        // ties across run boundaries before forwarding the first row.
        if self.lazy_columns
            || (crate::value::is_intermediate()
                && self
                    .fields
                    .iter()
                    .skip(1)
                    .any(|field| field.name.contains('/')))
        {
            // No run needs to fit in memory. Each row in a tie group
            // has an equal neighbour in the final merge order, even
            // if that neighbour was spilled to another temporary file.
            let fields = std::mem::take(&mut self.fields);
            // A type error in a later tie group must fail the sort before
            // it emits anything. Stage only potentially fallible paths,
            // spilling the staged output as well as the sorted runs.
            let mut staged = fields
                .iter()
                .skip(1)
                .any(|f| f.name.contains('/') || f.name.starts_with('@'))
                .then(|| tempfile::spooled_tempfile(1024 * 1024));
            let mut sink: &mut dyn Write = match staged.as_mut() {
                Some(file) => file,
                None => out,
            };
            let mut previous: Option<(Row, Option<u64>)> = None;
            let mut visit = |entry: &Entry| -> io::Result<()> {
                // Runs contain our own encoded rows. Restore nested record
                // methods and comparison flags before the final key walk.
                let mut row =
                    crate::json::internal_input(true, || crate::json::decode(&entry.2, false))
                        .ok_or_else(|| io::Error::other("invalid sorted record"))?;
                let id = crate::json::internal_input(true, || {
                    crate::json::row_id(entry.2.strip_suffix(b"\n").unwrap_or(&entry.2))
                });
                if let Some((mut last, tag)) = previous.take() {
                    for (i, field) in fields.iter().enumerate() {
                        let get =
                            |row: &mut Row, id: Option<u64>| -> io::Result<crate::value::Value> {
                                let key = field
                                    .name
                                    .strip_prefix('@')
                                    .map(|s| crate::expr::fuzzy(row, s))
                                    .or_else(|| crate::expr::chain_alias(&field.name));
                                let name = key.as_deref().unwrap_or(&field.name);
                                if i > 0 && field.name.contains('/') {
                                    crate::expr::bind_chain_key(
                                        field.name.trim_start_matches('@'),
                                        name,
                                    );
                                }
                                crate::groups::container_exists(row, name)?;
                                let v = if crate::groups::missing_tied(row, name, id) {
                                    crate::value::Value::Null
                                } else {
                                    crate::expr::read(row, name).cloned().unwrap_or_default()
                                };
                                if i > 0 && v.is_null() {
                                    eprintln!("Use of uninitialized value in comparison");
                                }
                                Ok(v)
                            };
                        let (a, b) = (get(&mut last, tag)?, get(&mut row, id)?);
                        let equal = if field.all
                            && (a.as_str() == Some("ALL") || b.as_str() == Some("ALL"))
                        {
                            a == b
                        } else if field.numeric {
                            a.num().cmp_numeric(b.num()) == Some(Ordering::Equal)
                        } else {
                            a.text() == b.text()
                        };
                        if !equal {
                            break;
                        }
                    }
                    crate::value::write_tagged(&mut sink, &last, tag)?;
                    writeln!(sink)?;
                }
                previous = Some((row, id));
                Ok(())
            };
            if self.runs.is_empty() {
                self.order();
                self.records.iter().try_for_each(visit)?;
            } else {
                if !self.records.is_empty() {
                    self.spill()?;
                }
                self.merge(&mut visit)?;
            }
            if let Some((last, tag)) = previous {
                crate::value::write_tagged(&mut sink, &last, tag)?;
                writeln!(sink)?;
            }
            if let Some(mut file) = staged {
                file.rewind()?;
                io::copy(&mut file, out)?;
            }
            return Ok(());
        }
        if self.runs.is_empty() {
            self.order();
            for (_, _, line) in std::mem::take(&mut self.records) {
                out.write_all(&line)?;
            }
            Ok(())
        } else {
            if !self.records.is_empty() {
                self.spill()?;
            }
            self.merge(|e| out.write_all(&e.2))
        }
    }
}

struct Runs {
    inputs: Vec<BufReader<File>>,
    heap: BinaryHeap<Head>,
    numeric: bool,
    reverse: bool,
}

impl Runs {
    fn advance(&mut self, run: usize) -> io::Result<()> {
        if let Some(entry) = read_entry(&mut self.inputs[run], self.numeric)? {
            self.heap.push(Head {
                entry,
                run,
                reverse: self.reverse,
            });
        }
        Ok(())
    }
    fn next(&mut self) -> io::Result<Option<Entry>> {
        let Some(head) = self.heap.pop() else {
            return Ok(None);
        };
        self.advance(head.run)?;
        Ok(Some(head.entry))
    }
}

struct OrderedInput {
    runs: Runs,
    records: std::vec::IntoIter<Entry>,
    pending: io::Cursor<Vec<u8>>,
}

impl io::Read for OrderedInput {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        let mut n = 0;
        while n < dst.len() {
            if self.pending.position() < self.pending.get_ref().len() as u64 {
                n += self.pending.read(&mut dst[n..])?;
                continue;
            }
            let item = match self.records.next() {
                Some(entry) => entry,
                None => match self.runs.next()? {
                    Some(entry) => entry,
                    None => break,
                },
            };
            self.pending = io::Cursor::new(item.2);
        }
        Ok(n)
    }
}

/// What a worker thread made of one piece of input: a key and an
/// encoded record for each line it could handle, laid end to end in one
/// buffer. The sorting thread copies them out, so nothing a worker
/// allocated is ever freed by another thread.
#[derive(Default)]
pub struct Batch {
    arena: Vec<u8>,
    items: Vec<Item>,
}
enum Item {
    /// Key and record as ranges of the arena.
    Bytes(usize, usize, usize),
    Number(u128, usize, usize),
    /// A line, by its position in the piece, that needs the ordinary
    /// path: a warning, a missing key, a type tag or a decoding error.
    Raw(usize, usize),
}

/// Parallel preparation. Workers share a `Keys` that never changes. The
/// thread that owns the `Sort` inserts what they return in input order,
/// so sequence numbers, diagnostics and the output are those of the
/// sequential loop.
pub struct Keys(Sort);

impl Sort {
    /// The key layout for worker threads, once it can no longer change:
    /// the first record has been compared, the comparator is valid and
    /// no key depends on the record or on an earlier chain stage.
    pub fn keys(&self) -> Option<Keys> {
        if self.invalid.is_some()
            || self.first.is_some()
            || self.seq == 0
            || self
                .fields
                .iter()
                .any(|f| f.name.starts_with('@') || crate::expr::chain_alias(&f.name).is_some())
        {
            return None;
        }
        Some(Keys(Self {
            fields: self.fields.clone(),
            first: None,
            numeric: self.numeric,
            lazy_columns: false,
            invalid: None,
            reverse: self.reverse,
            records: vec![],
            runs: vec![],
            seq: 0,
            bytes: 0,
            limit: self.limit,
            spent: Default::default(),
        }))
    }
    /// Insert a batch in input order. A raw line goes through
    /// `push_line`. Returns the first line that is not a valid record.
    pub fn accept(
        &mut self,
        batch: &Batch,
        piece: &[u8],
        line_number: &mut u64,
    ) -> io::Result<Option<(usize, usize)>> {
        for item in &batch.items {
            *line_number += 1;
            let (key, from, to) = match *item {
                Item::Raw(start, end) => {
                    if !self.push_line(&piece[start..end])? {
                        return Ok(Some((start, end)));
                    }
                    continue;
                }
                Item::Number(n, from, to) => (Key::Number(n), from, to),
                Item::Bytes(key, from, to) => (Key::Bytes(batch.arena[key..from].to_vec()), from, to),
            };
            self.insert(key, batch.arena[from..to].to_vec())?;
        }
        Ok(None)
    }
}

impl Keys {
    pub(crate) fn borrowed(
        &self,
        get: impl Fn(&str) -> Option<crate::value::Value>,
    ) -> Option<Key> {
        self.0.borrowed_key(get)
    }
    pub(crate) fn project(&self, get: impl Fn(&str) -> Option<crate::value::Value>) -> Option<Key> {
        self.0.make_key(|key| Some(get(key).unwrap_or_default()))
    }

    /// The part of `Sort::push_line` that neither warns nor changes
    /// state: the same key and the same bytes. Anything else stays raw.
    pub fn prepare(&self, piece: &[u8], batch: &mut Batch, cache: &mut crate::flat::Cache) {
        batch.arena.clear();
        batch.items.clear();
        let mut start = 0;
        for end in memchr::memchr_iter(10, piece).chain(std::iter::once(piece.len())) {
            if start == piece.len() {
                break;
            }
            let item = self
                .ready(&piece[start..end], &mut batch.arena, cache)
                .unwrap_or(Item::Raw(start, end));
            batch.items.push(item);
            start = end + 1;
        }
    }
    fn ready(
        &self,
        line: &[u8],
        arena: &mut Vec<u8>,
        cache: &mut crate::flat::Cache,
    ) -> Option<Item> {
        let sort = &self.0;
        if let Some(record) = cache.parse(line, false) {
            if let Some(key) = sort.borrowed_key(|name| record.get(name)) {
                return Self::store(arena, key, |out| record.write(out, None));
            }
        } else if let Some(flat) = cache.compact(line, false) {
            if let Some(key) = sort.borrowed_key(|name| flat.get(name)) {
                return Self::store(arena, key, |out| flat.write(out, None));
            }
        }
        // The general decoder. `comparable` only warns or changes the
        // record for a key that is missing, null or, under a numeric
        // comparison, not a number. Those lines stay raw.
        let row = crate::bulk::quiet(line)?;
        let plain = sort.fields.iter().all(|f| {
            lookup(&row, &f.name).is_some_and(|v| {
                !v.is_null() && (!f.numeric || matches!(v, crate::value::Value::Number(_)))
            })
        });
        if !plain {
            return None;
        }
        let key = sort.make_key(|name| lookup(&row, name).cloned())?;
        Self::store(arena, key, |out| {
            crate::value::write_tagged(out, &row, None).ok()?;
            out.push(10);
            Some(())
        })
    }

    // The caller can replay an unencodable row in order. Neither a
    // partial record nor its key should remain in the worker's buffer.
    fn store(
        arena: &mut Vec<u8>,
        key: Key,
        write: impl FnOnce(&mut Vec<u8>) -> Option<()>,
    ) -> Option<Item> {
        let mark = arena.len();
        if let Key::Bytes(bytes) = &key {
            arena.extend_from_slice(bytes);
        }
        let from = arena.len();
        if write(arena).is_none() {
            arena.truncate(mark);
            return None;
        }
        Some(match key {
            Key::Bytes(_) => Item::Bytes(mark, from, arena.len()),
            Key::Number(n) => Item::Number(n, from, arena.len()),
        })
    }
}

#[test]
fn failed_worker_write_discards_the_key_and_the_partial_record() {
    let mut arena = b"previous row\n".to_vec();
    for key in [Key::Number(42), Key::Bytes(b"foo".to_vec())] {
        let item = Keys::store(&mut arena, key, |out| {
            out.extend_from_slice(b"partial");
            None
        });
        assert!(item.is_none());
        assert_eq!(&arena, b"previous row\n");
    }
}

fn write_entry(w: &mut impl Write, (k, seq, line): &Entry) -> io::Result<()> {
    w.write_all(&seq.to_le_bytes())?;
    match k {
        Key::Number(n) => w.write_all(&n.to_le_bytes())?,
        Key::Bytes(s) => {
            w.write_all(&(s.len() as u64).to_le_bytes())?;
            w.write_all(s)?;
        }
    }
    w.write_all(&(line.len() as u64).to_le_bytes())?;
    w.write_all(line)
}

fn read_entry(r: &mut impl io::BufRead, numeric: bool) -> io::Result<Option<Entry>> {
    if r.fill_buf()?.is_empty() {
        return Ok(None);
    }
    let mut buf = [0; 8];
    r.read_exact(&mut buf)?;
    let seq = u64::from_le_bytes(buf);
    r.read_exact(&mut buf)?;
    let key = if numeric {
        let mut wide = [0; 16];
        wide[..8].copy_from_slice(&buf);
        r.read_exact(&mut wide[8..])?;
        Key::Number(u128::from_le_bytes(wide))
    } else {
        let mut s = vec![0; u64::from_le_bytes(buf) as usize];
        r.read_exact(&mut s)?;
        Key::Bytes(s)
    };
    r.read_exact(&mut buf)?;
    let mut line = vec![0; u64::from_le_bytes(buf) as usize];
    r.read_exact(&mut line)?;
    Ok(Some((key, seq, line)))
}

#[test]
fn external_matches_memory() {
    for spec in ["x", "x=n", "x=-n,n", "x=lex,n=-num"] {
        for reverse in [true, false] {
            let mut args = vec!["-k".into(), spec.into()];
            if reverse {
                args.push("-r".into());
            }
            let run = |limit| {
                let mut sort = Sort::parse(&args).unwrap();
                sort.limit = limit;
                for n in 0..100 {
                    let row =
                        Row::from([("x".into(), (n * 37 % 11).into()), ("n".into(), n.into())]);
                    assert!(sort.push(&row, None).unwrap());
                }
                let mut bytes = vec![];
                sort.finish(&mut bytes).unwrap();
                bytes
            };
            assert_eq!(run(1), run(RUN_BYTES));
        }
    }
}

#[test]
fn borrowed_keys_and_payloads_survive_external_merge() {
    for spec in ["x=n", "x,label"] {
        let args = ["-k".into(), spec.into()];
        let mut memory = Sort::parse(&args).unwrap();
        let mut external = Sort::parse(&args).unwrap();
        // Reuse the input buffer and force two rounds of merging with
        // tiny rows. Both keys and payloads must be owned before reuse.
        external.limit = 1;
        let mut cache = crate::flat::Cache::default();
        let mut line = Vec::new();
        for n in 0..2 * FAN_IN + 3 {
            line.clear();
            write!(
                line,
                r#"{{"x":{},"label":"row\n{n}","nested":{{"z":{n},"a":[8.00e-2,true]}}}}"#,
                n * 7 % 11
            )
            .unwrap();
            let row = crate::json::decode(&line, false).unwrap();
            assert!(memory.push(&row, None).unwrap());
            assert!(external.push_cached(&line, Some(&mut cache)).unwrap());
        }
        assert!(memory.runs.is_empty());
        assert!(!external.runs.is_empty());
        let mut expected = Vec::new();
        let mut actual = Vec::new();
        memory.finish(&mut expected).unwrap();
        external.finish(&mut actual).unwrap();
        assert_eq!(actual, expected, "{spec}");
    }
}
