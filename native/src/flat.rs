//! Borrow unescaped scalars directly from a compact JSON object. Check *all*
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

pub struct Flat<'a> {
    line: &'a [u8],
    fields: [Field; 16],
    len: usize,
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

impl<'a> Flat<'a> {
    #[inline]
    pub fn parse(line: &'a [u8]) -> Option<Self> {
        if line.len() > u32::MAX as usize {
            return None;
        }
        let mut rest = line.strip_prefix(b"{")?.strip_suffix(b"}")?;
        let mut flat = Self {
            line,
            fields: [Field::default(); 16],
            len: 0,
        };
        let mut seen = 0u64;
        while !rest.is_empty() {
            let key = name(rest)?;
            // A bit can only prove absence. Resolve collisions with the
            // full names, including unequal keys sharing a length and prefix.
            let bit = 1 << ((usize::from(key[0]) ^ key.len()) & 63);
            if seen & bit != 0 && flat.fields[..flat.len].iter().any(|f| f.name(line) == key) {
                return None;
            }
            seen |= bit;
            let value = rest[key.len() + 2..].strip_prefix(b":")?;
            let n = match value.first()? {
                b'"' => scan::plain(value)?,
                b'f' if value.starts_with(b"false") => 5,
                b't' if value.starts_with(b"true") => 4,
                b'n' if value.starts_with(b"null") => 4,
                b'-' | b'0'..=b'9' => scan::plain_integer(value)?,
                _ => return None,
            };
            let offset = line.len() - value.len() - 1;
            *flat.fields.get_mut(flat.len)? = Field {
                name: (line.len() - rest.len()) as u32,
                value: offset as u32,
                end: (offset + n) as u32,
            };
            flat.len += 1;
            rest = &value[n..];
            if !rest.is_empty() {
                rest = rest.strip_prefix(b",")?;
                if rest.is_empty() {
                    return None;
                }
            }
        }
        Some(flat)
    }

    #[inline]
    fn raw(&self, k: &str) -> Option<&[u8]> {
        let f = self.fields[..self.len]
            .iter()
            .find(|f| f.name(self.line) == k.as_bytes())?;
        Some(f.raw(self.line))
    }

    pub fn text(&self, k: &str) -> Option<FieldText<'_>> {
        let bytes = match self.raw(k).unwrap_or(b"null") {
            b"null" => &[][..],
            b"true" => b"1",
            b"false" => b"0",
            s if s.starts_with(b"\"") => return Some(FieldText::JsonString(&s[1..s.len() - 1])),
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
        let fields = &mut self.fields[..self.len];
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
        r#"{"x":2,"z":[]}"#,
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
