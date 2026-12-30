//! Borrow field tokens directly from a compact JSON object. Check *all*
//! fields, including those after a predicate match. Anything outside this
//! grammar is parsed by the general decoder, never silently discarded.
#[path = "flat/layout.rs"]
pub(crate) mod layout;
#[path = "flat/scan.rs"]
mod scan;
#[path = "flat/shape.rs"]
mod shape;
pub(crate) use shape::Cache;

use crate::expr::{key, Expr};
use crate::value::Value;

#[derive(Clone, Copy, Default)]
struct Field {
    name: u32,
    value: u32,
    end: u32,
}

impl Field {
    fn name(self, line: &[u8]) -> &[u8] {
        &line[self.name as usize..self.value as usize - 2]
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

pub struct Flat<'a> {
    line: &'a [u8],
    fields: [Field; INLINE],
    len: usize,
    // Empty on the common path. On overflow this owns *all* field
    // offsets. Keys and values still borrow the input line.
    wide: Vec<Field>,
}

// The common short ASCII key needs neither a second UTF-8 check nor an
// allocation. Use the same Unicode identifier rules as the expression parser.
#[inline]
fn name(input: &[u8]) -> Option<&[u8]> {
    const IDENTIFIER: [bool; 256] = {
        let mut table = [false; 256];
        let mut i = 0;
        while i < 128 {
            table[i] = (i as u8).is_ascii_alphanumeric() || i == b'_' as usize;
            i += 1;
        }
        table
    };
    let rest = input.strip_prefix(b"\"")?;
    for (n, &b) in rest.iter().enumerate() {
        if IDENTIFIER[b as usize] {
            continue;
        }
        match b {
            b'"' if n > 0 => return Some(&rest[..n]),
            128.. => {
                let end = n + memchr::memchr(b'"', &rest[n..])?;
                let s = std::str::from_utf8(&rest[..end]).ok()?;
                return key(s).then_some(s.as_bytes());
            }
            _ => return None,
        }
    }
    None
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
fn field(len: usize, rest: &[u8]) -> Option<(&[u8], Field, &[u8])> {
    let key = name(rest)?;
    let value = rest[key.len() + 2..].strip_prefix(b":")?;
    let n = token(value, 1)?;
    let offset = len - value.len() - 1;
    let field = Field {
        name: (len - rest.len()) as u32,
        value: offset as u32,
        end: (offset + n) as u32,
    };
    let mut tail = &value[n..];
    if !tail.is_empty() {
        tail = tail.strip_prefix(b",")?;
        if tail.is_empty() {
            return None;
        }
    }
    Some((key, field, tail))
}

impl<'a> Flat<'a> {
    #[inline]
    pub fn parse(line: &'a [u8]) -> Option<Self> {
        if line.len() > u32::MAX as usize {
            return None;
        }
        let mut rest = line.strip_prefix(b"{")?.strip_suffix(b"}")?;
        let mut flat = Self {
            line,
            fields: [Field::default(); INLINE],
            len: 0,
            wide: Vec::new(),
        };
        let mut seen = 0u64;
        while !rest.is_empty() {
            if flat.len == flat.fields.len() {
                return flat.extend(rest);
            }
            let (key, slot, next) = field(line.len(), rest)?;
            // A bit can prove absence. On a collision compare full names.
            let bit = 1 << layout::tag(key);
            if seen & bit != 0 && flat.fields[..flat.len].iter().any(|f| f.name(line) == key) {
                return None;
            }
            seen |= bit;
            flat.fields[flat.len] = slot;
            flat.len += 1;
            rest = next;
        }
        Some(flat)
    }

    // Wide rows whose names keep changing cannot amortize a learned
    // layout. Use a bounded index of 1-based field numbers. The hash
    // only selects the first probe. Every collision checks the actual
    // key, and either limit hands the whole row back to the decoder.
    #[cold]
    fn extend(mut self, mut rest: &'a [u8]) -> Option<Self> {
        let mut fields = Vec::with_capacity(128);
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
                if fields[seen - 1].name(self.line) == key {
                    return None;
                }
                pos = (pos + 1) % BUCKETS;
            }
            None
        };
        for f in self.fields {
            insert(f.name(self.line), f)?;
        }
        while !rest.is_empty() {
            let (key, slot, next) = field(self.line.len(), rest)?;
            insert(key, slot)?;
            rest = next;
        }
        self.wide = fields;
        Some(self)
    }

    #[inline]
    fn raw(&self, k: &str) -> Option<&[u8]> {
        let fields = if self.wide.is_empty() {
            &self.fields[..self.len]
        } else {
            &self.wide
        };
        let f = fields.iter().find(|f| f.name(self.line) == k.as_bytes())?;
        Some(f.raw(self.line))
    }

    pub fn text(&self, k: &str) -> Option<FieldText<'_>> {
        let bytes = match self.raw(k).unwrap_or(b"null") {
            b"null" => &[][..],
            b"true" => b"1",
            b"false" => b"0",
            s if s.starts_with(b"\"") => return Some(FieldText::JsonString(&s[1..s.len() - 1])),
            [b'[' | b'{', ..] => return None,
            n => n,
        };
        Some(FieldText::Unquoted(bytes.into()))
    }

    #[inline]
    pub fn get(&self, k: &str) -> Option<Value> {
        Some(match self.raw(k)? {
            b"null" => Value::Null,
            b"true" => true.into(),
            b"false" => false.into(),
            s if s.starts_with(b"\"") => std::str::from_utf8(&s[1..s.len() - 1]).ok()?.into(),
            [b'[' | b'{', ..] => return None,
            n => scan::integer(n).into(),
        })
    }

    pub fn eval(&self, expr: &Expr) -> Option<crate::expr::Evaluation> {
        expr.evaluate(|k| self.get(k))
    }

    pub fn write(self, out: &mut Vec<u8>, change: Option<(&str, &Value)>) {
        self.encode::<true>(out, change)
    }

    pub fn encode<const CANONICAL: bool>(
        mut self,
        out: &mut Vec<u8>,
        change: Option<(&str, &Value)>,
    ) {
        let fields = if self.wide.is_empty() {
            &mut self.fields[..self.len]
        } else {
            &mut self.wide
        };
        if CANONICAL {
            fields.sort_unstable_by_key(|f| f.name(self.line));
        }
        let mut change = change;
        out.push(b'{');
        let mut first = true;
        let mut write = |key: &[u8], old: &[u8], new: Option<&Value>| {
            if !first {
                out.push(b',');
            }
            first = false;
            out.push(b'"');
            out.extend_from_slice(key);
            out.extend_from_slice(b"\":");
            if let Some(v) = new {
                v.write(out).unwrap();
            } else {
                out.extend_from_slice(old);
            }
        };
        for f in fields {
            if let Some((key, value)) = change {
                if key.as_bytes() <= f.name(self.line) {
                    write(key.as_bytes(), &[], Some(value));
                    change = None;
                    if key.as_bytes() == f.name(self.line) {
                        continue;
                    }
                }
            }
            write(f.name(self.line), f.raw(self.line), None);
        }
        if let Some((k, v)) = change {
            write(k.as_bytes(), &[], Some(v));
        }
        out.extend_from_slice(b"}\n");
    }
}

#[test]
fn validate_entire_object() {
    for line in [
        r#"{"x":2,"z":01}"#,
        r#"{"x":2,}"#,
        r#"{"x":2,"x":3}"#,
        r#"{"x":"a\tb"}"#,
        r#"{"x":2,"y":trueX}"#,
        r#"{"x":2,"z":[1,]}"#,
        r#"{"x":2}garbage"#,
    ] {
        assert!(Flat::parse(line.as_bytes()).is_none(), "{line}");
    }
    let mut out = vec![];
    Flat::parse(br#"{"z":false,"a":"abc","b":2}"#)
        .unwrap()
        .write(&mut out, Some(("c", &3.into())));
    assert_eq!(out, b"{\"a\":\"abc\",\"b\":2,\"c\":3,\"z\":false}\n");
}

#[cfg(test)]
#[path = "flat/tests.rs"]
mod tests;
