//! Borrow unescaped scalars directly from a compact JSON object. Check *all*
//! fields, including those after a predicate match. Anything outside this
//! grammar is parsed by the general decoder, never silently discarded.
use crate::expr::{key, Expr};
use crate::value::Value;

#[derive(Clone, Copy, Default)]
struct Field<'a> {
    name: &'a str,
    raw: &'a [u8],
}

pub struct Flat<'a> {
    fields: [Field<'a>; 16],
    len: usize,
}

fn quoted(s: &[u8]) -> Option<(&[u8], &[u8])> {
    let rest = s.strip_prefix(b"\"")?;
    let end = memchr::memchr2(b'"', b'\\', rest)?;
    if rest[end] != b'"' {
        return None;
    }
    let value = &rest[..end];
    if (!value.is_ascii() && simdutf8::basic::from_utf8(value).is_err())
        || value.iter().copied().min().is_some_and(|b| b < 32)
    {
        return None;
    }
    Some((value, &rest[end + 1..]))
}

impl<'a> Flat<'a> {
    pub fn parse(line: &'a [u8]) -> Option<Self> {
        let mut rest = line.strip_prefix(b"{")?.strip_suffix(b"}")?;
        let mut flat = Self {
            fields: [Field::default(); 16],
            len: 0,
        };
        while !rest.is_empty() {
            let (name, tail) = quoted(rest)?;
            let name = std::str::from_utf8(name).ok()?;
            if !key(name) || flat.fields[..flat.len].iter().any(|f| f.name == name) {
                return None;
            }
            let value = tail.strip_prefix(b":")?;
            let raw = if value.first() == Some(&b'"') {
                let (_, tail) = quoted(value)?;
                &value[..value.len() - tail.len()]
            } else {
                let scalar = &value[..memchr::memchr(b',', value).unwrap_or(value.len())];
                if !matches!(scalar, b"null" | b"false" | b"true") {
                    let digits = scalar.strip_prefix(b"-").unwrap_or(scalar);
                    if digits.is_empty()
                        || digits.len() > 15
                        || !digits.iter().all(u8::is_ascii_digit)
                        || (digits[0] == b'0' && scalar.len() != 1)
                    {
                        return None;
                    }
                }
                scalar
            };
            *flat.fields.get_mut(flat.len)? = Field { name, raw };
            flat.len += 1;
            rest = &value[raw.len()..];
            if !rest.is_empty() {
                rest = rest.strip_prefix(b",")?;
                if rest.is_empty() {
                    return None;
                }
            }
        }
        Some(flat)
    }

    pub fn get(&self, k: &str) -> Option<Value> {
        let f = self.fields[..self.len].iter().find(|f| f.name == k)?;
        Some(match f.raw {
            b"null" => Value::Null,
            b"true" => true.into(),
            b"false" => false.into(),
            s if s.starts_with(b"\"") => std::str::from_utf8(&s[1..s.len() - 1]).ok()?.into(),
            n => std::str::from_utf8(n).ok()?.parse::<i64>().ok()?.into(),
        })
    }

    pub fn eval(&self, expr: &Expr) -> Option<Value> {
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
            fields.sort_unstable_by_key(|f| f.name);
        }
        let mut change = change;
        out.push(b'{');
        let mut first = true;
        let mut write = |key: &str, old: &[u8], new: Option<&Value>| {
            if !first {
                out.push(b',');
            }
            first = false;
            out.push(b'"');
            out.extend_from_slice(key.as_bytes());
            out.extend_from_slice(b"\":");
            if let Some(v) = new {
                v.write(out).unwrap();
            } else {
                out.extend_from_slice(old);
            }
        };
        for f in fields {
            if let Some((key, value)) = change {
                if key <= f.name {
                    write(key, &[], Some(value));
                    change = None;
                    if key == f.name {
                        continue;
                    }
                }
            }
            write(f.name, f.raw, None);
        }
        if let Some((k, v)) = change {
            write(k, &[], Some(v));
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
