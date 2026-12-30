//! Learn the exact bytes *between* scalar tokens, including all keys,
//! punctuation and whitespace. A hit compares every one of those bytes,
//! validates each token and checks the final suffix. Only offsets into the
//! current line change. Nested keys have their own canonical emission order.
use super::{
    layout::{write_key, Layout, Record, Slots},
    scalar::{scalar, Kind},
    FieldText,
};
use crate::value::Value;

const SHAPES: usize = 32;
const MAX_NODES: usize = 512;
const MAX_LITERAL_BYTES: usize = 16 * 1024;

// Compare a short literal in one bounded word load. Bytes after the
// prefix belong to the next scalar and are excluded by the mask.
#[derive(Eq, PartialEq)]
enum Prefix {
    Word {
        bytes: [u8; 8],
        mask: u64,
        len: u8,
    },
    Pair {
        first: [u8; 8],
        last: [u8; 8],
        len: u8,
    },
    Longer(Box<[u8]>),
}

impl Prefix {
    fn new(data: &[u8]) -> Self {
        // Two overlapping words cover 9 to 16 bytes. Both loads
        // stay inside the literal, even when the input ends there.
        if (9..=16).contains(&data.len()) {
            return Self::Pair {
                first: *data.first_chunk().unwrap(),
                last: *data.last_chunk().unwrap(),
                len: data.len() as u8,
            };
        }
        if !(1..=8).contains(&data.len()) {
            return Self::Longer(data.into());
        }
        let mut bytes = [0; 8];
        bytes[..data.len()].copy_from_slice(data);
        Self::Word {
            bytes,
            mask: u64::MAX >> (8 * (8 - data.len())),
            len: data.len() as u8,
        }
    }

    #[inline]
    fn strip<'a>(&self, data: &'a [u8]) -> Option<&'a [u8]> {
        match self {
            Self::Word { bytes, mask, len } => {
                let n = *len as usize;
                if let Some(word) = data.first_chunk::<8>() {
                    (u64::from_le_bytes(*word) & mask == u64::from_le_bytes(*bytes))
                        .then(|| &data[n..])
                } else {
                    data.strip_prefix(&bytes[..n])
                }
            }
            Self::Pair { first, last, len } => {
                let n = *len as usize;
                let prefix = data.get(..n)?;
                (prefix.starts_with(first) && prefix.ends_with(last)).then(|| &data[n..])
            }
            Self::Longer(literal) => data.strip_prefix(literal.as_ref()),
        }
    }
}

pub(crate) enum Node {
    Scalar(usize),
    Object(Vec<(Box<str>, Node)>),
    Array(Vec<Node>),
}

struct Shape {
    layout: Layout,
    fields: Vec<Node>,
    steps: Vec<Prefix>,
    suffix: Box<[u8]>,
    canonical: bool,
    // Number of identical steps at the start of each sibling template.
    common: [u16; SHAPES],
    // This shape has a cheap fallback if finding it becomes expensive.
    compact: bool,
}

#[derive(Default, Clone, Copy)]
struct Span {
    start: u32,
    end: u32,
    kind: Kind,
}

pub(crate) struct Json<'a> {
    shape: &'a Shape,
    spans: &'a [Span],
    line: &'a [u8],
    fast: bool,
}

impl Json<'_> {
    fn raw(&self, span: Span) -> &[u8] {
        &self.line[span.start as usize..span.end as usize]
    }

    pub(crate) fn field(&self, index: usize) -> &Node {
        &self.shape.fields[index]
    }

    pub(crate) fn plain(&self, i: usize) -> Option<&[u8]> {
        let raw = self.raw(self.spans[i]);
        if matches!(self.spans[i].kind, Kind::String) && memchr::memchr(b'\\', raw).is_none() {
            Some(&raw[1..raw.len() - 1])
        } else {
            None
        }
    }

    pub(crate) fn scalar_at(&self, i: usize) -> Option<Value> {
        let span = self.spans[i];
        span.kind.read(self.raw(span), self.fast)
    }

    fn emit(&self, node: &Node, out: &mut Vec<u8>) -> Option<()> {
        match node {
            Node::Scalar(i) => {
                let span = self.spans[*i];
                span.kind.write(self.raw(span), self.fast, out)?;
            }
            Node::Object(children) => {
                out.push(b'{');
                for (index, (key, child)) in children.iter().enumerate() {
                    if index > 0 {
                        out.push(b',');
                    }
                    write_key(out, key);
                    self.emit(child, out)?;
                }
                out.push(b'}');
            }
            Node::Array(children) => {
                out.push(b'[');
                for (index, child) in children.iter().enumerate() {
                    if index > 0 {
                        out.push(b',');
                    }
                    self.emit(child, out)?;
                }
                out.push(b']');
            }
        }
        Some(())
    }
}

impl Record<'_, Json<'_>> {
    pub fn text(&self, key: &str) -> Option<FieldText<'_>> {
        let Some(index) = self.layout.index(key) else {
            return Some(FieldText::Unquoted(std::borrow::Cow::Borrowed(&[])));
        };
        let Node::Scalar(i) = self.slots.shape.fields[index] else {
            return None;
        };
        let span = self.slots.spans[i];
        span.kind.text(self.slots.raw(span), self.slots.fast)
    }
}

impl Slots for Json<'_> {
    #[inline]
    fn scalar(&self, index: usize) -> Option<Value> {
        let Node::Scalar(i) = self.shape.fields[index] else {
            return None;
        };
        self.scalar_at(i)
    }

    fn write(&self, index: usize, out: &mut Vec<u8>) -> Option<()> {
        self.emit(&self.shape.fields[index], out)
    }

    fn canonical(&self) -> Option<&[u8]> {
        (self.shape.canonical
            && (self.fast
                || self.spans[..self.shape.steps.len()]
                    .iter()
                    .all(|s| s.kind.verbatim())))
        .then_some(self.line)
    }
}

// Build a bounded template only on a miss. Reject duplicate keys at every
// depth, including on PP, where the full decoder retains the final value.
// Never keep the original line, large strings or a pointer into an I/O buffer.
struct Learn<'a> {
    input: &'a [u8],
    pos: usize,
    last: usize,
    bytes: usize,
    nodes: usize,
    canonical: bool,
    steps: Vec<Prefix>,
}

impl<'a> Learn<'a> {
    fn space(&mut self) {
        while matches!(self.input.get(self.pos), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.canonical = false;
            self.pos += 1;
        }
    }
    fn take(&mut self, byte: u8) -> bool {
        self.space();
        if self.input.get(self.pos) != Some(&byte) {
            return false;
        }
        self.pos += 1;
        true
    }
    fn literal(&mut self) -> Option<&'a [u8]> {
        let data = &self.input[self.last..self.pos];
        self.bytes += data.len();
        (self.bytes <= MAX_LITERAL_BYTES).then_some(data)
    }
    fn object(&mut self, depth: usize) -> Option<Vec<(Box<str>, Node)>> {
        if !self.take(b'{') {
            return None;
        }
        let mut pairs = vec![];
        if !self.take(b'}') {
            loop {
                if !self.take(b'"') {
                    return None;
                }
                let rest = &self.input[self.pos..];
                let end = memchr::memchr2(b'"', b'\\', rest)?;
                if rest[end] != b'"' || end > 1024 || rest[..end].iter().any(|&b| b < 32) {
                    return None;
                }
                let name = std::str::from_utf8(&rest[..end]).ok()?;
                self.pos += end + 1;
                if !self.take(b':') {
                    return None;
                }
                let child = self.value(depth)?;
                pairs.push((name.into(), child));
                if self.take(b'}') {
                    break;
                }
                if !self.take(b',') {
                    return None;
                }
            }
        }
        self.canonical &= pairs.windows(2).all(|w| w[0].0 < w[1].0);
        Some(pairs)
    }
    fn value(&mut self, depth: usize) -> Option<Node> {
        self.nodes += 1;
        if depth >= 64 || self.nodes > MAX_NODES {
            return None;
        }
        self.space();
        match self.input.get(self.pos)? {
            b'{' => {
                let mut fields = self.object(depth + 1)?;
                fields.sort_unstable_by(|a, b| a.0.cmp(&b.0));
                if fields.windows(2).any(|w| w[0].0 == w[1].0) {
                    return None;
                }
                return Some(Node::Object(fields));
            }
            b'[' => {
                self.pos += 1;
                let mut items = vec![];
                if !self.take(b']') {
                    loop {
                        items.push(self.value(depth + 1)?);
                        if self.take(b']') {
                            break;
                        }
                        if !self.take(b',') {
                            return None;
                        }
                    }
                }
                return Some(Node::Array(items));
            }
            _ => (),
        }
        let prefix = Prefix::new(self.literal()?);
        self.pos += scalar(&self.input[self.pos..])?.0;
        self.last = self.pos;
        let i = self.steps.len();
        self.steps.push(prefix);
        Some(Node::Scalar(i))
    }
}

impl Shape {
    fn learn(input: &[u8]) -> Option<Self> {
        let mut learn = Learn {
            input,
            pos: 0,
            last: 0,
            bytes: 0,
            nodes: 0,
            canonical: true,
            steps: vec![],
        };
        let (names, fields) = learn.object(1)?.into_iter().unzip();
        learn.space();
        if learn.pos != input.len() {
            return None;
        }
        Some(Self {
            layout: Layout::new(names)?,
            fields,
            suffix: learn.literal()?.into(),
            canonical: learn.canonical,
            common: [0; SHAPES],
            compact: learn.nodes <= super::INLINE
                && learn.nodes == learn.steps.len()
                && input.len() <= 1024
                && super::Flat::parse(input).is_some(),
            steps: learn.steps,
        })
    }

    #[inline]
    fn matches(&self, line: &[u8], spans: &mut [Span], from: usize) -> Result<(), usize> {
        debug_assert!(self.steps.len() <= spans.len());
        let mut rest = if from == 0 {
            line
        } else {
            &line[spans[from - 1].end as usize..]
        };
        for (i, (step, span)) in self.steps[from..]
            .iter()
            .zip(&mut spans[from..])
            .enumerate()
        {
            let Some(value) = step.strip(rest) else {
                return Err(from + i);
            };
            let Some((n, kind)) = scalar(value) else {
                return Err(from + i);
            };
            let start = line.len() - value.len();
            *span = Span {
                start: start as u32,
                end: (start + n) as u32,
                kind,
            };
            rest = &value[n..];
        }
        if rest == &*self.suffix {
            Ok(())
        } else {
            Err(self.steps.len())
        }
    }
}

/// Reusable scratch for one chunk or serial reader. A worker can start
/// with an empty cache at any record boundary. No record depends on the
/// previous worker's predictions. The learned successor is just a hint.
#[derive(Default)]
pub struct Cache {
    storage: Option<Box<super::Storage>>,
    shapes: Vec<Shape>,
    spans: Vec<Span>,
    next: [u8; SHAPES],
    last: usize,
    replace: usize,
    pressure: u16,
    misses: u8,
    skip: u16,
}

impl Cache {
    /// Borrow this worker's offset buffer for one validated object.
    #[inline(never)]
    pub fn compact<'a>(
        &'a mut self,
        line: &'a [u8],
        fast: bool,
    ) -> Option<super::Flat<'a, &'a mut super::Storage>> {
        super::Flat::read(line, fast, self.storage.get_or_insert_default().as_mut())
    }

    // One full cache of cold misses fits. After warmup, each match
    // repays one unit of work. A lucky hit between expensive replacements
    // must not reset the entire counter. For small compact objects, even
    // repeated searches through many siblings can cost more than Flat.
    const LEARN: u16 = 16;
    const LIMIT: u16 = SHAPES as u16 * Self::LEARN;

    /// Excessive layout turnover also makes sending a fresh dictionary
    /// with each row expensive. A pipe writer can retire at a row boundary.
    #[cfg(target_os = "linux")]
    pub(crate) fn backing_off(&self) -> bool {
        self.skip != 0
    }

    fn over_budget(&mut self, cost: u16) -> bool {
        self.pressure += cost;
        if self.pressure <= Self::LIMIT && self.misses <= SHAPES as u8 {
            return false;
        }
        self.pressure = 0;
        self.misses = 0;
        self.skip = 8191;
        self.shapes.clear();
        self.last = 0;
        self.replace = 0;
        self.next.fill(0);
        true
    }

    #[cold]
    fn miss(&mut self, line: &[u8]) {
        // Isolated unsupported lines (e.g. escaped keys) don't evict
        // anything. Still back off after a whole cache of misses.
        self.misses += 1;
        let shape = Shape::learn(line);
        if self.over_budget(if shape.is_some() { Self::LEARN } else { 0 }) {
            return;
        }
        if let Some(mut shape) = shape {
            if shape.steps.len() > self.spans.len() {
                self.spans.resize(shape.steps.len(), Span::default());
            }
            let index = self.shapes.len();
            let i = if index < SHAPES { index } else { self.replace };
            for (j, other) in self.shapes.iter_mut().enumerate() {
                let common = shape
                    .steps
                    .iter()
                    .zip(&other.steps)
                    .take_while(|(a, b)| a == b)
                    .count() as u16;
                shape.common[j] = common;
                other.common[i] = common;
            }
            if index < SHAPES {
                self.shapes.push(shape);
            } else {
                self.shapes[i] = shape;
                self.replace = (i + 1) % SHAPES;
            }
            self.next[self.last] = i as u8;
            self.next[i] = i as u8;
            self.last = i;
        }
    }

    // A late mismatch should not rescan the prefix (possibly a huge
    // string) for every variant. Only try siblings that agree on every
    // validated step and differ on the failed one. Identical prefixes
    // always use the same scalar scanner. Offsets and kinds are reused
    // only within the current line.
    fn alternative(
        &mut self,
        line: &[u8],
        mut previous: usize,
        mut matched: usize,
    ) -> Option<usize> {
        let mut probes = 0u16;
        for (i, shape) in self.shapes.iter().enumerate() {
            if i != previous && self.shapes[previous].common[i] as usize == matched {
                probes += 1;
                match shape.matches(line, &mut self.spans, matched) {
                    Ok(()) => {
                        if probes > 2 && shape.compact && self.over_budget(probes - 2) {
                            return None;
                        }
                        return Some(i);
                    }
                    Err(n) => {
                        previous = i;
                        matched = n;
                    }
                }
            }
        }
        self.miss(line);
        None
    }

    /// Try one complete public JSON record, excluding the LF. A miss is
    /// inconclusive, including when this call learned a new layout. Pass
    /// the same line to the compact or general decoder before diagnosing
    /// input. The result borrows both the chunk and this cache. Own any
    /// retained values or output before advancing to the next record.
    #[inline]
    pub fn parse<'a>(&'a mut self, line: &'a [u8], fast: bool) -> Option<Record<'a, Json<'a>>> {
        if self.skip != 0 {
            self.skip -= 1;
            return None;
        }
        if crate::json::is_internal()
            || crate::value::is_intermediate()
            || line.len() > u32::MAX as usize
        {
            return None;
        }
        let guess = self.next[self.last] as usize;
        let Some(predicted) = self.shapes.get(guess) else {
            self.miss(line);
            return None;
        };
        let index = match predicted.matches(line, &mut self.spans, 0) {
            Ok(()) => guess,
            Err(n) => self.alternative(line, guess, n)?,
        };
        self.next[self.last] = index as u8;
        self.last = index;
        self.misses = 0;
        self.pressure = self.pressure.saturating_sub(1);
        let shape = &self.shapes[index];
        Some(Record {
            layout: &shape.layout,
            slots: Json {
                shape,
                spans: &self.spans,
                line,
                fast,
            },
        })
    }
}
