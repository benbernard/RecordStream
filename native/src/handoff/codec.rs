//! A frame resets the shape table. The immediately preceding key sequence
//! is the only reusable shape. All strings are length-delimited UTF-8.
use crate::value::{Number, Row, Value};
mod slots;
pub(super) use slots::{record, Dictionary, Frames};
pub(crate) use slots::{Frame, Wire};

fn length(out: &mut Vec<u8>, size: usize) -> Option<()> {
    out.extend(u32::try_from(size).ok()?.to_le_bytes());
    Some(())
}
fn text(out: &mut Vec<u8>, s: &str) -> Option<()> {
    length(out, s.len())?;
    out.extend_from_slice(s.as_bytes());
    Some(())
}

fn digits(n: u64) -> usize {
    n.checked_ilog10().unwrap_or(0) as usize + 1
}

// Match the default JSON string escaping without allocating an encoded
// string or copying its bytes. UTF-8 outside the ASCII controls is literal.
fn quoted_len(s: &str) -> usize {
    let mut bytes = s.len() + 2;
    if s.len() >= 16
        && memchr::memchr2(b'"', b'\\', s.as_bytes()).is_none()
        && s.bytes().min().is_some_and(|c| c >= 32)
    {
        return bytes;
    }
    const EXTRA: [u8; 256] = {
        let mut widths = [0; 256];
        let mut b = 0;
        while b < 32 {
            widths[b] = match b {
                8 | 9 | 10 | 12 | 13 => 1,
                _ => 5,
            };
            b += 1;
        }
        widths[b'"' as usize] = 1;
        widths[b'\\' as usize] = 1;
        widths
    };
    for b in s.bytes() {
        bytes += EXTRA[b as usize] as usize;
    }
    bytes
}

// Match value::decimal's point placement. An original whole double
// keeps its trailing ".0", but a fraction rounded to a whole number in
// fixed notation becomes a bare integer. The sub-1e15 range excludes
// wide integral literals, whose exact lexical tokens need the full parser.
fn boundary(x: f64) -> Option<(f64, usize, bool)> {
    let sign = usize::from(x.is_sign_negative());
    if x.fract() == 0. {
        return Some((x, sign + digits(x.abs() as u64) + 2, false));
    }
    // With at most 15 digits and 10^scale up to 10^22 both operands
    // are exactly representable. A single division has the same rounding
    // as decoding that decimal spelling, without building a string.
    if let Some((n, scale)) = crate::value::short::rounded(x).filter(|(_, s)| *s <= 22) {
        const POW10: [f64; 23] = {
            let mut v = [1.; 23];
            let mut i = 1;
            while i < v.len() {
                v[i] = v[i - 1] * 10.;
                i += 1;
            }
            v
        };
        let value = (n as f64 / POW10[scale]).copysign(x);
        let mut digits = n;
        let mut len = 15;
        while digits % 10 == 0 {
            digits /= 10;
            len -= 1;
        }
        let width = match scale {
            19.. => len + 4 + usize::from(len > 1),
            15..=18 => len + scale - 13,
            _ if len <= 15 - scale => return Some((value, sign + 15 - scale, true)),
            _ => len + 1,
        };
        return Some((value, sign + width, false));
    }
    let token = crate::value::decimal(x, true);
    let rounded = token.parse::<f64>().ok()?;
    Some((rounded, token.len(), !token.contains(['.', 'e'])))
}

// Count public bytes while encoding. In particular, a one-digit integer
// occupies one byte on stdout even though its private slot takes nine.
fn encode(out: &mut Vec<u8>, v: &Value, depth: u8) -> Option<usize> {
    Some(match v {
        Value::Null => {
            out.push(0);
            4
        }
        Value::Bool(b) | Value::Comparison(b) => {
            out.push(1 + u8::from(*b));
            if *b {
                4
            } else {
                5
            }
        }
        Value::String(s) => {
            out.push(3);
            text(out, s)?;
            quoted_len(s)
        }
        Value::Number(Number::Int(i)) if *i > i64::MIN as i128 && *i <= i64::MAX as i128 => {
            out.push(4);
            let n = *i as i64;
            out.extend(n.to_le_bytes());
            digits(n.unsigned_abs()) + usize::from(n < 0)
        }
        Value::Number(Number::Float(x)) if !x.is_finite() => return None,
        Value::Number(Number::Float(x)) if !*crate::value::PURE && x.abs() < 1e15 => {
            // Apply the public 15-digit rounding once. Share the resulting
            // binary value and compute the width from the same digits.
            let (rounded, width, integer) = boundary(*x)?;
            if integer {
                out.push(4);
                out.extend((rounded as i64).to_le_bytes());
            } else {
                out.push(8);
                out.extend(rounded.to_le_bytes());
            }
            width
        }
        Value::Number(_) | Value::Literal(_) => {
            // Public shell boundaries round decimals and may change scalar
            // types. Use the existing public spelling even on the socket.
            out.push(5);
            let pos = out.len();
            out.push(0);
            v.write(out).ok()?;
            out[pos] = u8::try_from(out.len() - pos - 1).ok()?;
            out[pos] as usize
        }
        Value::Array(a) => {
            out.push(6);
            length(out, a.len())?;
            let mut size = 2 + a.len().saturating_sub(1);
            for item in a {
                size += encode(out, item, depth.checked_sub(1)?)?;
            }
            size
        }
        Value::Shared(..)
        | Value::PerlRef(_)
        | Value::ExactKey(_)
        | Value::Compared(_)
        | Value::Record(_) => return None,
        Value::Object(map) => {
            out.push(7);
            object(out, map, depth.checked_sub(1)?, false)?
        }
    })
}

fn object(out: &mut Vec<u8>, map: &Row, depth: u8, reuse: bool) -> Option<usize> {
    if !reuse {
        length(out, map.len())?;
    }
    let mut size = 2 + map.len().saturating_sub(1);
    for (key, v) in map {
        if !reuse {
            text(out, key)?;
        }
        size += quoted_len(key) + 1 + encode(out, v, depth)?;
    }
    Some(size)
}

pub(super) fn push(out: &mut Vec<u8>, row: &Row, previous: Option<&Row>) -> Option<usize> {
    let reuse = previous.is_some_and(|prev| prev.keys().eq(row.keys()));
    out.push(u8::from(reuse));
    Some(object(out, row, 64, reuse)? + 1) // include the public newline
}

// The stream plan has already validated UTF-8, column count, key order
// and absence of escapes. Copy the slots before the input line is reused.
pub(super) fn fields(
    out: &mut Vec<u8>,
    keys: &[String],
    order: &[usize],
    values: &[&[u8]],
    reuse: bool,
) -> Option<usize> {
    out.push(u8::from(reuse));
    if !reuse {
        length(out, order.len())?;
    }
    let mut width = 3 + order.len().saturating_sub(1);
    for &i in order {
        if !reuse {
            text(out, &keys[i])?;
        }
        out.push(3);
        length(out, values[i].len())?;
        out.extend_from_slice(values[i]);
        width += keys[i].len() + 5 + values[i].len();
    }
    Some(width)
}

struct Cursor<'a>(&'a [u8]);
impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        self.0.split_off(..n)
    }
    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn length(&mut self) -> Option<usize> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as usize)
    }
    fn string(&mut self) -> Option<&'a str> {
        let len = self.length()?;
        std::str::from_utf8(self.take(len)?).ok()
    }
    fn text(&mut self) -> Option<String> {
        Some(self.string()?.to_owned())
    }
    fn object<const REPLAY: bool>(&mut self, depth: u8) -> Option<Row> {
        let mut row = Row::new();
        for _ in 0..self.length()? {
            let k = self.text()?;
            if row.insert(k, self.value::<REPLAY>(depth)?).is_some() {
                return None;
            }
        }
        Some(row)
    }
    fn value<const REPLAY: bool>(&mut self, depth: u8) -> Option<Value> {
        Some(match self.byte()? {
            0 => Value::Null,
            1 => Value::Bool(false),
            2 => Value::Bool(true),
            3 => Value::String(self.text()?),
            4 => Value::Number(Number::Int(
                i64::from_le_bytes(self.take(8)?.try_into().ok()?) as i128,
            )),
            5 => {
                let len = self.byte()? as usize;
                let token = self.take(len)?;
                if REPLAY {
                    // The receiving backend might coerce a number to a string
                    // or round it again. Replay the sender's exact token.
                    Value::Literal(Box::new((
                        Number::Int(0),
                        std::str::from_utf8(token).ok()?.into(),
                    )))
                } else {
                    if token == b"null" {
                        Value::Null
                    } else {
                        crate::json::number_token(token, false)?
                    }
                }
            }
            6 => {
                let mut a = vec![];
                for _ in 0..self.length()? {
                    a.push(self.value::<REPLAY>(depth.checked_sub(1)?)?);
                }
                Value::Array(a)
            }
            8 => {
                let x = f64::from_le_bytes(self.take(8)?.try_into().ok()?);
                Value::Number(Number::Float(x))
            }
            7 => Value::Object(self.object::<REPLAY>(depth.checked_sub(1)?)?),
            _ => return None,
        })
    }
}

// Borrow key names directly from the frame. Decode each record just before
// use, so dropping it can immediately recycle its strings and map nodes.
pub struct Rows<'a, const REPLAY: bool> {
    input: Cursor<'a>,
    keys: Vec<&'a str>,
    count: usize,
}

impl<'a, const REPLAY: bool> Rows<'a, REPLAY> {
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self {
            input: Cursor(bytes),
            keys: vec![],
            count: 0,
        }
    }

    fn row(&mut self) -> Option<Row> {
        if self.count >= super::MAX_ROWS {
            return None;
        }
        let mut row = Row::new();
        let c = &mut self.input;
        match c.byte()? {
            0 => {
                self.keys.clear();
                for _ in 0..c.length()? {
                    let len = c.length()?;
                    let key = std::str::from_utf8(c.take(len)?).ok()?;
                    self.keys.push(key);
                    row.insert(key.to_owned(), c.value::<REPLAY>(64)?);
                }
            }
            1 if self.count > 0 => {
                for key in &self.keys {
                    row.insert((*key).to_owned(), c.value::<REPLAY>(64)?);
                }
            }
            _ => return None,
        }
        self.count += 1;
        Some(row)
    }
}
impl<const REPLAY: bool> Iterator for Rows<'_, REPLAY> {
    type Item = std::io::Result<Row>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.input.0.is_empty() {
            return None;
        }
        Some(self.row().ok_or_else(|| {
            self.input.0 = &[];
            std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid handoff frame")
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::write_row;

    fn check(rows: &[Row]) {
        let mut bytes = vec![];
        for (i, row) in rows.iter().enumerate() {
            let width = push(&mut bytes, row, i.checked_sub(1).map(|n| &rows[n])).unwrap();
            let mut public = Vec::new();
            write_row(&mut public, row).unwrap();
            assert_eq!(width, public.len() + 1);
        }
        let mut input = Rows::<false>::new(&bytes);
        let mut replay = Rows::<true>::new(&bytes);
        for row in rows {
            let mut original = vec![];
            write_row(&mut original, row).unwrap();
            assert_eq!(
                input.next().unwrap().unwrap(),
                crate::json::decode(&original, false).unwrap()
            );
            let mut public = vec![];
            write_row(&mut public, &replay.next().unwrap().unwrap()).unwrap();
            assert_eq!(public, original);
        }
        assert!(input.next().is_none() && replay.next().is_none());
    }

    #[test]
    fn shapes_and_public_types() {
        let row = Row::from([
            (
                "a".into(),
                Value::Array(vec![
                    Value::Comparison(false),
                    Value::Number(Number::NegativeZero),
                    Value::from("a\0b"),
                ]),
            ),
            (
                "東京".into(),
                Value::Object(Row::from([(
                    "x".into(),
                    Value::Number(Number::Int(u64::MAX as i128)),
                )])),
            ),
        ]);
        check(&[row.clone(), row, Row::new(), Row::new()]);
    }

    #[test]
    fn public_width_includes_reused_keys_and_decimal_digits() {
        let row = Row::from([
            (
                "\n鍵".into(),
                Value::String(String::from("\n\t\0\u{b}\u{c}\u{8}\r\\\"🌙")),
            ),
            (
                "frac".into(),
                Value::Number(Number::Float(0.12345678901234)),
            ),
            ("a".into(), Value::Number(Number::Int(0))),
            ("b".into(), Value::Number(Number::Int(-2))),
            ("c".into(), Value::Number(Number::Int(i64::MAX as i128))),
            (
                "d".into(),
                Value::Array(vec![Value::Bool(false), Value::Null]),
            ),
        ]);
        let mut public = Vec::new();
        write_row(&mut public, &row).unwrap();
        for previous in [None, Some(&row)] {
            assert_eq!(push(&mut vec![], &row, previous), Some(public.len() + 1));
        }
    }

    #[test]
    fn float_boundaries() {
        let mut bits = 17u64;
        for _ in 0..4096 {
            bits = bits.wrapping_mul(6364136223846793005).wrapping_add(1);
            let x = f64::from_bits(bits);
            if x.is_finite() {
                check(&[Row::from([("v".into(), x.into())])]);
            }
        }
        for x in [
            0.,
            -0.,
            1.,
            -1.,
            1e-4,
            1e-5,
            1e14,
            1e15,
            999999999999999.9,
            1.2345678901234567,
        ] {
            check(&[Row::from([("v".into(), x.into())])]);
        }
    }

    #[test]
    fn decimal_width_and_value_follow_the_public_boundary() {
        if *crate::value::PURE {
            return;
        }
        let mut state = 7_u64;
        for n in 0..60_000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let x = (state as i64 as f64 / i64::MAX as f64) * 10_f64.powi(n % 29 - 13);
            if x.abs() >= 1e15 {
                continue;
            }
            let public = crate::value::decimal(x, true);
            let (rounded, width, whole) = boundary(x).unwrap();
            assert_eq!(width, public.len(), "{x}");
            assert_eq!(
                rounded.to_bits(),
                public.parse::<f64>().unwrap().to_bits(),
                "{x}"
            );
            assert_eq!(whole, !public.contains(['.', 'e']), "{x}");
        }
    }

    #[test]
    fn reject_partial_or_unbound_slots() {
        for bytes in [
            &[1][..],
            &[2],
            &[0, 1, 0, 0],
            &[0, 1, 0, 0, 0, 1, 0, 0, 0, b'x', 3, 2, 0, 0, 0, b'!'],
        ] {
            assert!(Rows::<false>::new(bytes).next().unwrap().is_err());
        }
    }
}
