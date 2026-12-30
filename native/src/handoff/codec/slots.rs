//! A public row has the same layout and operators on both sides of the
//! socket. Keep string slices and stable subtrees borrowed until a frame
//! is released. Values retained by a consumer must be owned.
use super::{digits, encode, length, quoted_len, text, Cursor};
use crate::{
    flat::{
        layout::{Layout, Record, Slots},
        shape::{Json, Node},
    },
    value::{Row, Value},
};
use std::{io, ops::Range, rc::Rc};

pub(crate) trait Wire: Slots {
    fn send(&self, index: usize, out: &mut Vec<u8>) -> Option<usize>;
}

impl Wire for Json<'_> {
    fn send(&self, index: usize, out: &mut Vec<u8>) -> Option<usize> {
        fn write(json: &Json<'_>, node: &Node, out: &mut Vec<u8>, depth: u8) -> Option<usize> {
            match node {
                Node::Scalar(i) => {
                    if let Some(bytes) = json.plain(*i) {
                        out.push(3);
                        length(out, bytes.len())?;
                        out.extend_from_slice(bytes);
                        return Some(bytes.len() + 2);
                    }
                    encode(out, &json.scalar_at(*i)?, depth)
                }
                Node::Array(items) => {
                    out.push(6);
                    length(out, items.len())?;
                    let mut width = 2 + items.len().saturating_sub(1);
                    for item in items {
                        width += write(json, item, out, depth.checked_sub(1)?)?;
                    }
                    Some(width)
                }
                Node::Object(fields) => {
                    out.push(7);
                    length(out, fields.len())?;
                    let mut width = 2 + fields.len().saturating_sub(1);
                    for (key, item) in fields {
                        text(out, key)?;
                        width += key.len() + 3 + write(json, item, out, depth.checked_sub(1)?)?;
                    }
                    Some(width)
                }
            }
        }
        write(self, self.field(index), out, 64)
    }
}

enum Source<'a> {
    Previous(usize),
    Edit(&'a Value),
}

fn ordered<'a>(
    layout: &'a Layout,
    mut edit: Option<(&'a str, &'a Value)>,
) -> impl Iterator<Item = (&'a str, Source<'a>)> {
    let mut names = layout.sorted().peekable();
    std::iter::from_fn(move || {
        if let Some((name, value)) = edit {
            if names.peek().is_none_or(|(_, next)| name <= *next) {
                if names.peek().is_some_and(|(_, next)| name == *next) {
                    names.next();
                }
                edit = None;
                return Some((name, Source::Edit(value)));
            }
        }
        names
            .next()
            .map(|(index, name)| (name, Source::Previous(index)))
    })
}

// Keep ranges into the current *output* frame, never a previous record
// or an address in the input. Equality includes every key and the length.
pub(in crate::handoff) fn record<S: Wire>(
    out: &mut Vec<u8>,
    previous: &mut Vec<Range<usize>>,
    row: &Record<'_, S>,
    edit: Option<(&str, &Value)>,
) -> Option<usize> {
    let reuse = !previous.is_empty()
        && previous
            .iter()
            .map(|range| &out[range.clone()])
            .eq(ordered(row.layout, edit).map(|(name, _)| name.as_bytes()));
    let count = row.layout.len()
        + usize::from(edit.is_some_and(|(name, _)| row.layout.index(name).is_none()));
    out.push(u8::from(reuse));
    if !reuse {
        previous.clear();
        length(out, count)?;
    }
    let mut width = 3 + count.saturating_sub(1);
    for (name, source) in ordered(row.layout, edit) {
        if !reuse {
            text(out, name)?;
            previous.push(out.len() - name.len()..out.len());
        }
        width += quoted_len(name) + 1;
        width += match source {
            Source::Previous(i) => row.slots.send(i, out)?,
            Source::Edit(value) => encode(out, value, 64)?,
        };
    }
    Some(width)
}

pub(crate) enum Cell<'a> {
    Text(&'a str),
    Typed(Value),
    Nested(&'a [u8], usize),
}

impl Cell<'_> {
    fn owned(&self) -> Value {
        match self {
            Self::Text(s) => (*s).into(),
            Self::Typed(v) => v.clone(),
            Self::Nested(raw, _) => Cursor(raw).value::<false>(64).expect("validated subtree"),
        }
    }
}

impl Slots for &[Cell<'_>] {
    fn scalar(&self, index: usize) -> Option<Value> {
        match &self[index] {
            Cell::Nested(..) => None,
            Cell::Typed(v) if v.is_container() => None,
            value => Some(value.owned()),
        }
    }

    fn write(&self, index: usize, out: &mut Vec<u8>) -> Option<()> {
        self[index].owned().write(out).ok()
    }
}

impl Wire for &[Cell<'_>] {
    fn send(&self, index: usize, out: &mut Vec<u8>) -> Option<usize> {
        match &self[index] {
            Cell::Text(s) => {
                out.push(3);
                text(out, s)?;
                Some(quoted_len(s))
            }
            Cell::Typed(v) => encode(out, v, 64),
            Cell::Nested(raw, width) => {
                out.extend_from_slice(raw);
                Some(*width)
            }
        }
    }
}

impl<'a> Cursor<'a> {
    // Validate the entire subtree and calculate its width. Only copy
    // tags whose payload and type survive another public JSON boundary.
    // For decimal tags and exceptional values delegate to value().
    fn stable(&mut self, depth: u8) -> Option<usize> {
        match self.byte()? {
            0 | 2 => Some(4),
            1 => Some(5),
            3 => Some(quoted_len(self.string()?)),
            4 => {
                let n = i64::from_le_bytes(self.take(8)?.try_into().ok()?);
                (n != i64::MIN).then(|| digits(n.unsigned_abs()) + usize::from(n < 0))
            }
            tag @ (6 | 7) => {
                let count = self.length()?;
                let mut width = 2 + count.saturating_sub(1);
                let mut last = None;
                for _ in 0..count {
                    if tag == 7 {
                        let key = self.string()?;
                        if last.is_some_and(|prev| prev >= key) {
                            return None;
                        }
                        width += quoted_len(key) + 1;
                        last = Some(key);
                    }
                    width += self.stable(depth.checked_sub(1)?)?;
                }
                Some(width)
            }
            _ => None,
        }
    }

    fn cell(&mut self) -> Option<Cell<'a>> {
        match self.0.first()? {
            3 => {
                self.byte()?;
                return Some(Cell::Text(self.string()?));
            }
            6 | 7 => {
                let start = self.0;
                if let Some(width) = self.stable(64) {
                    let bytes = &start[..start.len() - self.0.len()];
                    return Some(Cell::Nested(bytes, width));
                }
                self.0 = start;
            }
            _ => (),
        }
        Some(Cell::Typed(self.value::<false>(64)?))
    }
}

pub(crate) struct Frame<'a> {
    layout: Rc<Layout>,
    values: Vec<Cell<'a>>,
}

impl Frame<'_> {
    pub(crate) fn record(&self) -> Record<'_, &[Cell<'_>]> {
        Record {
            layout: &self.layout,
            slots: &self.values,
        }
    }

    pub(crate) fn into_row(self) -> Row {
        self.layout
            .sorted()
            .map(|(i, name)| (name.to_owned(), self.values[i].owned()))
            .collect()
    }
}

pub(in crate::handoff) struct Frames<'a> {
    input: Cursor<'a>,
    names: Vec<&'a str>,
    shapes: Vec<Rc<Layout>>,
    previous: Option<usize>,
    count: usize,
}

impl<'a> Frames<'a> {
    pub(in crate::handoff) fn new(bytes: &'a [u8]) -> Self {
        Self {
            input: Cursor(bytes),
            names: vec![],
            shapes: vec![],
            previous: None,
            count: 0,
        }
    }

    fn row(&mut self) -> Option<Frame<'a>> {
        if self.count >= super::super::MAX_ROWS {
            return None;
        }
        let mut values = Vec::new();
        let c = &mut self.input;
        let index = match c.byte()? {
            0 => {
                self.names.clear();
                let count = c.length()?;
                // Even an empty name needs a four-byte size and a tag.
                if count > c.0.len() / 5 {
                    return None;
                }
                values.reserve(count);
                for _ in 0..count {
                    let key = c.string()?;
                    if self.names.last().is_some_and(|last| *last >= key) {
                        return None;
                    }
                    self.names.push(key);
                    values.push(c.cell()?);
                }
                if let Some(i) = self.shapes.iter().position(|s| {
                    s.len() == count && s.sorted().map(|(_, k)| k).eq(self.names.iter().copied())
                }) {
                    i
                } else {
                    let names = self.names.iter().map(|&s| s.into()).collect();
                    let layout = Rc::new(Layout::new(names)?);
                    if self.shapes.len() == 16 {
                        self.shapes.clear();
                    }
                    self.shapes.push(layout);
                    self.shapes.len() - 1
                }
            }
            1 => {
                let i = self.previous?;
                let count = self.shapes[i].len();
                values.reserve(count);
                for _ in 0..count {
                    values.push(c.cell()?);
                }
                i
            }
            _ => return None,
        };
        self.previous = Some(index);
        self.count += 1;
        Some(Frame {
            layout: self.shapes[index].clone(),
            values,
        })
    }
}

impl<'a> Iterator for Frames<'a> {
    type Item = io::Result<Frame<'a>>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.input.0.is_empty() {
            return None;
        }
        Some(self.row().ok_or_else(|| {
            self.input.0 = &[];
            io::Error::new(io::ErrorKind::InvalidData, "invalid handoff frame")
        }))
    }
}
