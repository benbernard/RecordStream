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
use std::{io, ops::Range, sync::Arc};

pub(crate) trait Wire: Slots {
    fn shared(&self) -> Option<&Arc<Layout>> {
        None
    }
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

// A dictionary holds names and positions only. Ranges index this
// output frame and expire at transmission. A shared layout lets repeated
// frames reuse the complete comparison, including the inserted key.
#[derive(Default)]
pub(in crate::handoff) struct Dictionary {
    names: Vec<Range<usize>>,
    layout: Option<Arc<Layout>>,
    extra: Option<Box<str>>,
    order: Vec<usize>,
    width: usize,
}

impl Dictionary {
    pub(in crate::handoff) fn clear(&mut self) {
        self.names.clear();
        self.layout = None;
        self.extra = None;
        self.order.clear();
    }
}

pub(in crate::handoff) fn record<S: Wire>(
    out: &mut Vec<u8>,
    previous: &mut Dictionary,
    row: &Record<'_, S>,
    edit: Option<(&str, &Value)>,
) -> Option<usize> {
    let replace = edit.and_then(|(name, _)| row.layout.index(name));
    let extra = edit.filter(|_| replace.is_none()).map(|(name, _)| name);
    let shared = row.slots.shared();
    const ADDED: usize = usize::MAX;
    if shared
        .zip(previous.layout.as_ref())
        .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
        && extra == previous.extra.as_deref()
    {
        out.push(1);
        let mut width = previous.width;
        for &i in &previous.order {
            width += if i == ADDED || replace == Some(i) {
                encode(out, edit?.1, 64)?
            } else {
                row.slots.send(i, out)?
            };
        }
        return Some(width);
    }

    let count = row.layout.len() + usize::from(extra.is_some());
    let reuse = count != 0
        && previous.names.len() == count
        && previous
            .names
            .iter()
            .map(|r| &out[r.clone()])
            .eq(ordered(row.layout, edit).map(|(name, _)| name.as_bytes()));
    out.push(u8::from(reuse));
    if !reuse {
        previous.names.clear();
        length(out, count)?;
    }
    previous.layout = shared.cloned();
    previous.extra = shared.and(extra).map(Into::into);
    previous.order.clear();
    previous.width =
        3 + count.saturating_sub(1) + row.layout.key_bytes + extra.map_or(0, |k| quoted_len(k) + 1);
    let mut values = 0;
    for (name, source) in ordered(row.layout, edit) {
        if !reuse {
            text(out, name)?;
            previous.names.push(out.len() - name.len()..out.len());
        }
        let (index, width) = match source {
            Source::Previous(i) => (i, row.slots.send(i, out)?),
            Source::Edit(value) => (replace.unwrap_or(ADDED), encode(out, value, 64)?),
        };
        if shared.is_some() {
            previous.order.push(index);
        }
        values += width;
    }
    Some(previous.width + values)
}

enum Cell<'a> {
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

impl Slots for &Frame<'_> {
    fn scalar(&self, index: usize) -> Option<Value> {
        match &self.values[index] {
            Cell::Nested(..) => None,
            Cell::Typed(v) if v.is_container() => None,
            value => Some(value.owned()),
        }
    }

    fn write(&self, index: usize, out: &mut Vec<u8>) -> Option<()> {
        match &self.values[index] {
            Cell::Text(text) => serde_json::to_writer(out, text).ok(),
            Cell::Typed(value) => value.write(out).ok(),
            nested => nested.owned().write(out).ok(),
        }
    }
}

impl Wire for &Frame<'_> {
    fn shared(&self) -> Option<&Arc<Layout>> {
        Some(self.layout)
    }
    #[inline]
    fn send(&self, index: usize, out: &mut Vec<u8>) -> Option<usize> {
        match &self.values[index] {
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
                // A nested object consumes a level even when empty. The
                // owned decoder must accept every subtree we lend here.
                let child_depth = depth.checked_sub(1)?;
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
                    width += self.stable(child_depth)?;
                }
                Some(width)
            }
            _ => None,
        }
    }

    #[inline]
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
    layout: &'a Arc<Layout>,
    values: &'a [Cell<'a>],
}

impl Frame<'_> {
    pub(crate) fn record(&self) -> Record<'_, &Self> {
        Record {
            layout: self.layout,
            slots: self,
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
    values: Vec<Cell<'a>>,
    names: Vec<&'a str>,
    shapes: Vec<Arc<Layout>>,
    previous: Option<usize>,
    count: usize,
}

impl<'a> Frames<'a> {
    pub(in crate::handoff) fn new(bytes: &'a [u8]) -> Self {
        Self {
            input: Cursor(bytes),
            values: vec![],
            names: vec![],
            shapes: vec![],
            previous: None,
            count: 0,
        }
    }

    // Lend one row until the next call. The decoder owns the slot
    // buffer and dictionary, and the socket reader owns all raw bytes.
    fn row(&mut self) -> Option<Frame<'_>> {
        if self.count >= super::super::MAX_ROWS {
            return None;
        }
        let values = &mut self.values;
        values.clear();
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
                    let layout = Arc::new(Layout::new(names)?);
                    if self.shapes.len() == 32 {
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
            layout: &self.shapes[index],
            values,
        })
    }

    pub(in crate::handoff) fn next(&mut self) -> io::Result<Option<Frame<'_>>> {
        if self.input.0.is_empty() {
            return Ok(None);
        }
        self.row()
            .map(Some)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid handoff frame"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{flat::Cache, handoff::codec, json, value::write_row};

    #[test]
    fn independent_frames_can_be_read_by_different_workers() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<Frames<'_>>();
        send_sync::<Record<'_, &Frame<'_>>>();
        send_sync::<Dictionary>();

        let chunk = |n: i64| {
            let row = Row::from([("n".into(), Value::from(n))]);
            let mut bytes = vec![];
            codec::push(&mut bytes, &row, None).unwrap();
            codec::push(&mut bytes, &row, Some(&row)).unwrap();
            bytes
        };
        let read = |bytes: &[u8]| {
            let mut frames = Frames::new(bytes);
            let mut output = vec![];
            while let Some(frame) = frames.next().unwrap() {
                output.push(frame.record().get("n").unwrap());
            }
            output
        };
        let a = chunk(3);
        let b = chunk(7);
        std::thread::scope(|scope| {
            let second = scope.spawn(|| read(&b));
            assert_eq!(read(&a), [Value::from(3), Value::from(3)]);
            assert_eq!(second.join().unwrap(), [Value::from(7), Value::from(7)]);
        });
    }

    #[test]
    fn borrowed_dictionary_matches_owned_writes_and_replay() {
        let mut cache = Cache::default();
        let mut input = Vec::new();
        let mut first = Dictionary::default();
        let mut expected = vec![];
        for i in 0..108 {
            let tag = ["a", "z", "a"][(i / 12) % 3];
            // Exercise typed slot reuse in both the direct field and a
            // nested array. Only unescaped strings can travel as slices.
            let v = ["true", "null", "32", r#""s""#, r#""s\n""#, "-3.25"][i % 6];
            let src = format!(
                r#"{{"x":"str{i}","{tag}":{v},"n":{i}.1234567890123456789,"r":[{v},{{"u":"🦉\t","a":{i}}}]}}"#
            );
            let bytes = src.as_bytes();
            let row = json::decode(bytes, false).unwrap();
            let mut original = vec![];
            write_row(&mut original, &row).unwrap();
            cache.parse(bytes, false);
            let current = cache.parse(bytes, false).unwrap();
            let width = record(&mut input, &mut first, &current, None).unwrap();
            assert_eq!(width, original.len() + 1);
            expected.push(json::decode(&original, false).unwrap());
        }
        let mut second = Dictionary::default();
        let mut sent = vec![];
        let mut public = vec![];
        let mut frames = Frames::new(&input);
        for (i, expected_row) in expected.iter().enumerate() {
            let frame = frames.next().unwrap().unwrap();
            let mut row = expected_row.clone();
            let change = [
                None,
                Some("x"),
                Some("n"),
                None,
                Some("b"),
                Some("b"),
                Some("z"),
                Some("z"),
                Some("a"),
                Some("a"),
            ][i % 10];
            let value: Value = (i as i64).into();
            if let Some(name) = change {
                row.insert(name.to_owned(), value.clone());
            }
            let start = public.len();
            write_row(&mut public, &row).unwrap();
            public.push(10);
            let current = frame.record();
            let width = record(
                &mut sent,
                &mut second,
                &current,
                change.map(|s| (s, &value)),
            )
            .unwrap();
            assert_eq!(width, public.len() - start);
            assert_eq!(frame.into_row(), *expected_row);
        }
        assert!(frames.next().unwrap().is_none());
        let mut replay = vec![];
        for row in codec::Rows::<true>::new(&sent) {
            write_row(&mut replay, &row.unwrap()).unwrap();
            replay.push(10);
        }
        assert_eq!(replay, public);
        let mut frames = Frames::new(&sent);
        for bytes in public.strip_suffix(b"\n").unwrap().split(|b| *b == 10) {
            let row = frames.next().unwrap().unwrap();
            assert_eq!(row.into_row(), json::decode(bytes, false).unwrap());
        }
        assert!(frames.next().unwrap().is_none());
    }

    #[test]
    fn decoded_keys_are_escaped_and_included_in_width() {
        let row = json::decode(
            br#"{"a\u0000":1,"b\t":[{"\n":"\u001c"}],"quo\"te":"x","\\slash":"\\","":0}"#,
            false,
        )
        .unwrap();
        let mut source = vec![];
        let mut out = vec![];
        let mut dictionary = Dictionary::default();
        for i in 0..8 {
            codec::push(&mut source, &row, (i != 0).then_some(&row)).unwrap();
        }
        let mut frames = Frames::new(&source);
        let mut public = vec![];
        for i in 0..8 {
            let frame = frames.next().unwrap().unwrap();
            let view = frame.record();
            let mut expected = row.clone();
            let text = Value::from("🍋\u{0}\n");
            let change = match i / 2 {
                0 | 3 => None,
                1 => Some(("quo\"te", &text)),
                _ => Some(("new\tkey", &text)),
            };
            if let Some((key, value)) = change {
                expected.insert(key.into(), value.clone());
            }
            let start = public.len();
            write_row(&mut public, &expected).unwrap();
            public.push(10);
            let mut bytes = vec![];
            view.write(&mut bytes, change).unwrap();
            assert_eq!(bytes, &public[start..]);
            assert_eq!(
                record(&mut out, &mut dictionary, &view, change),
                Some(bytes.len())
            );
        }
        assert!(frames.next().unwrap().is_none());
        let mut replay = vec![];
        for row in codec::Rows::<true>::new(&out) {
            write_row(&mut replay, &row.unwrap()).unwrap();
            replay.push(10);
        }
        assert_eq!(public, replay);
    }

    #[test]
    fn borrowed_subtrees_have_the_same_depth_limit_as_owned_objects() {
        let mut bytes = vec![0, 1, 0, 0, 0, 1, 0, 0, 0, b'x'];
        for _ in 0..63 {
            bytes.extend_from_slice(&[6, 1, 0, 0, 0]);
        }
        let last = bytes.len();
        bytes.extend_from_slice(&[7, 0, 0, 0, 0]);
        assert!(Frames::new(&bytes)
            .next()
            .unwrap()
            .unwrap()
            .into_row()
            .contains_key("x"));
        bytes.truncate(last);
        bytes.extend_from_slice(&[6, 1, 0, 0, 0, 7, 0, 0, 0, 0]);
        assert!(Frames::new(&bytes).next().is_err());
    }

    #[test]
    fn frame_validation_and_dictionary_reset() {
        for bytes in [
            &[1][..],
            &[0, 1, 0, 0],
            &[0, 1, 0, 0, 0, 1, 0, 0, 0, b'x', 3, 2, 0, 0, 0, b'!'],
            &[0, 255, 255, 255, 255],
            &[0, 1, 0, 0, 0, 1, 0, 0, 0, b'x', 6, 1, 0, 0, 0],
        ] {
            assert!(Frames::new(bytes).next().is_err());
        }
        let data = b"{\"x\":123,\"n\":[true,false,null,{\"a\":\"b\"}]}";
        let row = json::decode(data, false).unwrap();
        let mut bytes = vec![];
        codec::push(&mut bytes, &row, None).unwrap();
        for end in 1..bytes.len() {
            assert!(Frames::new(&bytes[..end]).next().is_err());
        }
        let mut input = Frames::new(&bytes);
        assert_eq!(input.next().unwrap().unwrap().into_row(), row);
        assert!(input.next().unwrap().is_none());
    }
}
