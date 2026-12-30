//! Borrow field tokens directly from a compact JSON object. Check *all*
//! fields, including those after a predicate match. Anything outside this
//! grammar is parsed by the general decoder, never silently discarded.
#[path = "flat/layout.rs"]
pub(crate) mod layout;
#[path = "flat/scalar.rs"]
mod scalar;
#[path = "flat/scan.rs"]
mod scan;
#[path = "flat/shape.rs"]
pub(crate) mod shape;
pub(crate) use shape::Cache;

use crate::expr::Expr;
use crate::value::Value;
use scalar::{scalar, Kind};

#[derive(Clone, Copy, Default)]
struct Field {
    name: u32,
    value: u32,
    end: u32,
    name_len: u16,
    // Containers are only accepted when already canonical.
    kind: Option<Kind>,
}

impl Field {
    fn name(self, line: &[u8]) -> &[u8] {
        &line[self.name as usize..self.name as usize + self.name_len as usize]
    }
    fn raw(self, line: &[u8]) -> &[u8] {
        &line[self.value as usize..self.end as usize]
    }
}

/// The delimited writer accepts a validated string interior with its
/// JSON escapes, or an unquoted number, 0, 1 or the empty field.
pub enum FieldText<'a> {
    JsonString(&'a [u8]),
    Unquoted(std::borrow::Cow<'a, [u8]>),
}

const INLINE: usize = 16;
const MAX_FIELDS: usize = 512;
const BUCKETS: usize = 2 * MAX_FIELDS;
const MAX_PROBES: usize = 24;

fn bucket(key: &[u8]) -> usize {
    // Mix the last byte too. Adjacent numeric suffixes would otherwise
    // cluster in the low bits and cause early fallback on wide rows.
    let hash = key
        .iter()
        .fold(0u32, |h, &b| h.wrapping_mul(16_777_619) ^ u32::from(b));
    (hash.wrapping_mul(2_654_435_761) >> (32 - BUCKETS.ilog2())) as usize
}

// A standalone record owns this scratch. A stream worker reuses it for
// every fallback, including the bounded allocation for changing wide rows.
// These are offsets, never pointers into a previous input buffer.
#[derive(Default)]
pub struct Storage {
    fields: [Field; INLINE],
    wide: Vec<Field>,
}

pub struct Flat<'a, S = Storage> {
    line: &'a [u8],
    storage: S,
    len: usize,
    fast: bool,
}

// Plain keys already have their canonical spelling. Expressions and
// key paths decide independently which names can be projected.
#[inline]
fn name(input: &[u8]) -> Option<&[u8]> {
    let end = scan::plain(input)?;
    Some(&input[1..end - 1])
}

#[inline]
fn token(value: &[u8], depth: u8) -> Option<usize> {
    match value.first()? {
        b'"' => scan::plain(value),
        b'f' if value.starts_with(b"false") => Some(5),
        b't' if value.starts_with(b"true") => Some(4),
        b'n' if value.starts_with(b"null") => Some(4),
        b'-' | b'0'..=b'9' => scan::plain_integer(value),
        b'[' | b'{' if depth < 64 => container(value, depth + 1),
        _ => None,
    }
}

// A variable-length array can change the layout on every line. Keep
// the validated token only if it can be copied verbatim. Nested objects
// must already be in canonical order with strictly increasing keys.
fn container(value: &[u8], depth: u8) -> Option<usize> {
    let object = value[0] == b'{';
    let end = if object { b'}' } else { b']' };
    let mut rest = &value[1..];
    if rest.first() == Some(&end) {
        return Some(2);
    }
    let mut last = &[][..];
    loop {
        if object {
            let key = name(rest)?;
            if key <= last {
                return None;
            }
            last = key;
            rest = rest[key.len() + 2..].strip_prefix(b":")?;
        }
        rest = &rest[token(rest, depth)?..];
        if rest.first() == Some(&end) {
            return Some(value.len() - rest.len() + 1);
        }
        rest = rest.strip_prefix(b",")?;
    }
}

#[inline]
fn space(mut s: &[u8]) -> &[u8] {
    while matches!(s.first(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
        s = &s[1..];
    }
    s
}

// Keep the offsets relative to the braces' interior even with CRLF
// or JSON whitespace around the record.
#[cold]
fn padded(line: &[u8]) -> Option<&[u8]> {
    let mut line = space(line);
    while matches!(line.last(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
        line = &line[..line.len() - 1];
    }
    line.strip_prefix(b"{")?.strip_suffix(b"}")
}

// The usual separators need only a byte comparison. Check for
// whitespace on either side when that compact spelling doesn't match.
#[cold]
fn colon(rest: &[u8]) -> Option<&[u8]> {
    Some(space(space(rest).strip_prefix(b":")?))
}

#[cold]
fn comma(rest: &[u8]) -> Option<&[u8]> {
    let rest = space(rest);
    if rest.is_empty() {
        return Some(rest);
    }
    let next = space(rest.strip_prefix(b",")?);
    (!next.is_empty()).then_some(next)
}

#[inline]
fn field(len: usize, rest: &[u8]) -> Option<(&[u8], Field, &[u8])> {
    let key = name(rest)?;
    let next = &rest[key.len() + 2..];
    // JSON tokens always start with a printable ASCII byte.
    let value = match next {
        [b':', b'!'..=b'~', ..] => &next[1..],
        _ => colon(next)?,
    };
    let (n, kind) = match value.first()? {
        b'[' | b'{' => (container(value, 2)?, None),
        // Commit to a small integer only at a field boundary. A dot
        // or exponent still needs the full numeric grammar.
        b'0'..=b'9' => {
            if let Some(n) =
                scan::plain_integer(value).filter(|&n| matches!(value.get(n), Some(b',') | None))
            {
                (n, Some(Kind::Integer))
            } else {
                let (n, kind) = scalar(value)?;
                (n, Some(kind))
            }
        }
        _ => {
            let (n, kind) = scalar(value)?;
            (n, Some(kind))
        }
    };
    let offset = len - value.len();
    let field = Field {
        name: (len - rest.len() + 1) as u32,
        value: offset as u32,
        end: (offset + n) as u32,
        name_len: key.len().try_into().ok()?,
        kind,
    };
    let tail = &value[n..];
    let tail = if tail.starts_with(b",\"") {
        &tail[1..]
    } else if tail.is_empty() {
        tail
    } else {
        comma(tail)?
    };
    Some((key, field, tail))
}

impl<'a> Flat<'a> {
    #[inline]
    pub fn parse(line: &'a [u8]) -> Option<Self> {
        Self::parse_with(line, false)
    }

    #[inline]
    pub fn parse_with(line: &'a [u8], fast: bool) -> Option<Self> {
        Self::read(line, fast, Storage::default())
    }
}

impl<'a, S: std::borrow::BorrowMut<Storage>> Flat<'a, S> {
    #[inline]
    fn read(line: &'a [u8], fast: bool, mut storage: S) -> Option<Self> {
        if crate::json::is_internal()
            || crate::value::is_intermediate()
            || line.len() > u32::MAX as usize
        {
            return None;
        }
        let line = match line {
            [b'{', body @ .., b'}'] => body,
            _ => padded(line)?,
        };
        let mut rest = space(line);
        let fields = &mut storage.borrow_mut().fields;
        let mut len = 0;
        let mut seen = 0u64;
        while !rest.is_empty() {
            if len == INLINE {
                len = extend(line, rest, storage.borrow_mut())?;
                break;
            }
            let (key, slot, next) = field(line.len(), rest)?;
            // A bit can prove absence. On a collision compare full names.
            let bit = 1 << layout::tag(key);
            if seen & bit != 0 && fields[..len].iter().any(|f| f.name(line) == key) {
                return None;
            }
            seen |= bit;
            fields[len] = slot;
            len += 1;
            rest = next;
        }
        Some(Self {
            line,
            storage,
            len,
            fast,
        })
    }

    #[inline]
    fn find(&self, k: &str) -> Option<Field> {
        let storage = self.storage.borrow();
        let fields = if self.len <= INLINE {
            &storage.fields[..self.len]
        } else {
            &storage.wide
        };
        fields
            .iter()
            .copied()
            .find(|f| f.name(self.line) == k.as_bytes())
    }

    pub fn text(&self, k: &str) -> Option<FieldText<'_>> {
        let Some(f) = self.find(k) else {
            return Some(FieldText::Unquoted(std::borrow::Cow::Borrowed(&[])));
        };
        f.kind?.text(f.raw(self.line), self.fast)
    }

    #[inline]
    pub fn get(&self, k: &str) -> Option<Value> {
        let f = self.find(k)?;
        f.kind?.read(f.raw(self.line), self.fast)
    }

    pub fn eval(&self, expr: &Expr) -> Option<crate::expr::Evaluation> {
        expr.evaluate(|k| self.get(k))
    }

    pub fn write(self, out: &mut Vec<u8>, change: Option<(&str, &Value)>) -> Option<()> {
        self.encode::<true>(out, change)
    }

    pub fn encode<const CANONICAL: bool>(
        mut self,
        out: &mut Vec<u8>,
        change: Option<(&str, &Value)>,
    ) -> Option<()> {
        let storage = self.storage.borrow_mut();
        let fields = if self.len <= INLINE {
            &mut storage.fields[..self.len]
        } else {
            &mut storage.wide
        };
        if CANONICAL {
            fields.sort_unstable_by_key(|f| f.name(self.line));
        }
        let mut change = change;
        out.push(b'{');
        let mut first = true;
        let mut write_key = |out: &mut Vec<u8>, key: &[u8]| {
            if !first {
                out.push(b',');
            }
            first = false;
            out.push(b'"');
            out.extend_from_slice(key);
            out.extend_from_slice(b"\":");
        };
        for f in fields {
            if let Some((key, value)) = change {
                if key.as_bytes() <= f.name(self.line) {
                    write_key(out, key.as_bytes());
                    value.write(out).ok()?;
                    change = None;
                    if key.as_bytes() == f.name(self.line) {
                        continue;
                    }
                }
            }
            write_key(out, f.name(self.line));
            if let Some(kind) = f.kind {
                kind.write(f.raw(self.line), self.fast, out)?;
            } else {
                out.extend_from_slice(f.raw(self.line));
            }
        }
        if let Some((k, v)) = change {
            write_key(out, k.as_bytes());
            v.write(out).ok()?;
        }
        out.extend_from_slice(b"}\n");
        Some(())
    }
}

// Wide rows whose names keep changing cannot amortize a learned
// layout. Use a bounded index of 1-based field numbers. The hash
// only selects the first probe. Every collision checks the actual
// key, and either limit hands the whole row back to the decoder.
#[cold]
fn extend(line: &[u8], mut rest: &[u8], storage: &mut Storage) -> Option<usize> {
    let fields = &mut storage.wide;
    fields.clear();
    fields.reserve(128);
    let mut indices = [0u16; BUCKETS];
    let mut insert = |key: &[u8], slot: Field| -> Option<()> {
        if fields.len() == MAX_FIELDS {
            return None;
        }
        let mut pos = bucket(key);
        for _ in 0..MAX_PROBES {
            let seen = indices[pos] as usize;
            if seen == 0 {
                fields.push(slot);
                indices[pos] = fields.len() as u16;
                return Some(());
            }
            if fields[seen - 1].name(line) == key {
                return None;
            }
            pos = (pos + 1) % BUCKETS;
        }
        None
    };
    for f in storage.fields {
        insert(f.name(line), f)?;
    }
    while !rest.is_empty() {
        let (key, slot, next) = field(line.len(), rest)?;
        insert(key, slot)?;
        rest = next;
    }
    Some(fields.len())
}

#[test]
fn validate_entire_object() {
    for line in [
        r#"{"x":2,"z":01}"#,
        r#"{"x":2,}"#,
        r#"{"x":2,"x":3}"#,
        r#"{"x":"a\qb"}"#,
        r#"{"x":2,"y":trueX}"#,
        r#"{"x":2,"z":[1,]}"#,
        r#"{"x":2}garbage"#,
    ] {
        assert!(Flat::parse(line.as_bytes()).is_none(), "{line}");
    }
    let mut out = vec![];
    Flat::parse(br#"{"z":false,"a":"abc","b":2}"#)
        .unwrap()
        .write(&mut out, Some(("c", &3.into())))
        .unwrap();
    assert_eq!(out, b"{\"a\":\"abc\",\"b\":2,\"c\":3,\"z\":false}\n");
}

#[cfg(test)]
#[path = "flat/tests.rs"]
mod tests;
