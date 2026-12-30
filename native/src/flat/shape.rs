//! Learn the exact bytes *between* scalar tokens, including all keys,
//! punctuation and whitespace. A hit compares every one of those bytes,
//! validates each token and checks the final suffix. Only offsets into the
//! current line change. Nested keys have their own canonical emission order.
use super::{
    layout::{write_key, Layout, Record, Slots},
    scan,
};
use crate::value::Value;

const SHAPES: usize = 8;
const MAX_NODES: usize = 512;
const MAX_LITERAL_BYTES: usize = 16 * 1024;

#[derive(Clone, Copy)]
enum Kind {
    String,
    Number,
    Bool,
    Null,
}
impl Kind {
    #[inline]
    fn scan(self, s: &[u8]) -> Option<(usize, bool)> {
        match self {
            Self::String => Some((scan::string(s)?, true)),
            Self::Number => scan::number(s),
            Self::Bool if s.starts_with(b"true") => Some((4, true)),
            Self::Bool if s.starts_with(b"false") => Some((5, true)),
            Self::Null if s.starts_with(b"null") => Some((4, true)),
            _ => None,
        }
    }
}

struct Step {
    prefix: Box<[u8]>,
    kind: Kind,
}

enum Node {
    Scalar(usize),
    Object(Vec<(Box<str>, Node)>),
    Array(Vec<Node>),
}

struct Shape {
    layout: Layout,
    fields: Vec<Node>,
    steps: Vec<Step>,
    suffix: Box<[u8]>,
}

#[derive(Default, Clone, Copy)]
struct Span {
    start: u32,
    end: u32,
    copy: bool,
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

    fn emit(&self, node: &Node, out: &mut Vec<u8>) -> Option<()> {
        match node {
            Node::Scalar(i) => {
                let span = self.spans[*i];
                let raw = self.raw(span);
                if span.copy || self.fast {
                    out.extend_from_slice(raw);
                } else {
                    crate::json::number_token(raw, false)?.write(out).ok()?;
                }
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

impl Slots for Json<'_> {
    #[inline]
    fn scalar(&self, index: usize) -> Option<Value> {
        let Node::Scalar(i) = self.shape.fields[index] else {
            return None;
        };
        let span = self.spans[i];
        let raw = self.raw(span);
        Some(match self.shape.steps[i].kind {
            Kind::Number if span.copy => std::str::from_utf8(raw).ok()?.parse::<i64>().ok()?.into(),
            Kind::Number => crate::json::number_token(raw, self.fast)?,
            Kind::String => Value::String(sonic_rs::from_slice(raw).ok()?),
            Kind::Bool => (raw.len() == 4).into(),
            Kind::Null => Value::Null,
        })
    }

    fn write(&self, index: usize, out: &mut Vec<u8>) -> Option<()> {
        self.emit(&self.shape.fields[index], out)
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
    steps: Vec<Step>,
}

impl<'a> Learn<'a> {
    fn space(&mut self) {
        while matches!(self.input.get(self.pos), Some(b' ' | b'\n' | b'\r' | b'\t')) {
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
    fn literal(&mut self) -> Option<Box<[u8]>> {
        let data = &self.input[self.last..self.pos];
        self.bytes += data.len();
        (self.bytes <= MAX_LITERAL_BYTES).then(|| data.into())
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
        Some(pairs)
    }
    fn value(&mut self, depth: usize) -> Option<Node> {
        self.nodes += 1;
        if depth >= 64 || self.nodes > MAX_NODES {
            return None;
        }
        self.space();
        let kind = match self.input.get(self.pos)? {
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
            b'n' => Kind::Null,
            b'f' | b't' => Kind::Bool,
            b'"' => Kind::String,
            _ => Kind::Number,
        };
        let prefix = self.literal()?;
        self.pos += kind.scan(&self.input[self.pos..])?.0;
        self.last = self.pos;
        let i = self.steps.len();
        self.steps.push(Step { prefix, kind });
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
            suffix: learn.literal()?,
            steps: learn.steps,
        })
    }

    #[inline]
    fn matches(&self, line: &[u8], spans: &mut [Span]) -> bool {
        debug_assert!(self.steps.len() <= spans.len());
        let mut rest = line;
        for (step, span) in self.steps.iter().zip(spans) {
            let Some(value) = rest.strip_prefix(&*step.prefix) else {
                return false;
            };
            let Some((n, copy)) = step.kind.scan(value) else {
                return false;
            };
            let start = line.len() - value.len();
            *span = Span {
                start: start as u32,
                end: (start + n) as u32,
                copy,
            };
            rest = &value[n..];
        }
        rest == &*self.suffix
    }
}

/// One cache per input worker. Predict the successor of the last match, so
/// recurring sequences can be cheap even when adjacent records differ.
#[derive(Default)]
pub struct Cache {
    shapes: Vec<Shape>,
    spans: Vec<Span>,
    next: [usize; SHAPES],
    last: usize,
    replace: usize,
    misses: u8,
    skip: u16,
}

impl Cache {
    #[cold]
    fn miss(&mut self, line: &[u8]) {
        self.misses += 1;
        if self.misses > SHAPES as u8 {
            self.misses = 0;
            self.skip = 2047;
            self.shapes.clear();
            self.last = 0;
            self.next.fill(0);
            return;
        }
        if let Some(shape) = Shape::learn(line) {
            if shape.steps.len() > self.spans.len() {
                self.spans.resize(shape.steps.len(), Span::default());
            }
            let i = if self.shapes.len() < SHAPES {
                self.shapes.push(shape);
                self.shapes.len() - 1
            } else {
                let i = self.replace;
                self.shapes[i] = shape;
                self.replace = (i + 1) % SHAPES;
                i
            };
            self.next[self.last] = i;
            self.next[i] = i;
            self.last = i;
        }
    }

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
        let guess = self.next[self.last];
        let index = if self
            .shapes
            .get(guess)
            .is_some_and(|s| s.matches(line, &mut self.spans))
        {
            guess
        } else if let Some(i) = (0..self.shapes.len())
            .find(|&i| i != guess && self.shapes[i].matches(line, &mut self.spans))
        {
            i
        } else {
            self.miss(line);
            return None;
        };
        self.next[self.last] = index;
        self.last = index;
        self.misses = 0;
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
