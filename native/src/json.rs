//! Validate an entire record, preserving the distinction between an integer,
//! a decimal lexeme and a quoted number. UTF-8 is checked once at entry.
use crate::value::{Number, Row, Value, PURE};

struct Parser<'a> {
    rest: &'a str,
    fast: bool,
}

impl<'a> Parser<'a> {
    fn space(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\n', '\r', '\t']);
    }
    fn take(&mut self, token: &str) -> bool {
        if let Some(rest) = self.rest.strip_prefix(token) {
            self.rest = rest;
            true
        } else {
            false
        }
    }
    fn string(&mut self) -> Option<String> {
        let s = self.rest.strip_prefix('"')?;
        let mut end = memchr::memchr2(b'"', b'\\', s.as_bytes())?;
        let value = if s.as_bytes()[end] == b'"' {
            let text = &s[..end];
            if text.as_bytes().iter().any(|c| *c < 32) {
                return None;
            }
            text.to_string()
        } else {
            while s.as_bytes()[end] == b'\\' {
                let next = end + 2;
                end = next + memchr::memchr2(b'"', b'\\', s.as_bytes().get(next..)?)?;
            }
            sonic_rs::from_slice(&self.rest.as_bytes()[..end + 2]).ok()?
        };
        self.rest = &s[end + 1..];
        Some(value)
    }
    fn number(&mut self) -> Option<Value> {
        let original = self.rest;
        self.take("-");
        if !self.take("0") {
            self.digits()?;
        }
        let mut float = self.take(".");
        if float {
            self.digits()?;
        }
        if self.take("e") || self.take("E") {
            float = true;
            if !self.take("-") {
                self.take("+");
            }
            self.digits()?;
        }
        let raw = &original[..original.len() - self.rest.len()];
        // The new fast language promises lexical round trips for untouched
        // numeric tokens, including -0 and bare integers beyond the UV limit.
        // In-range integer tokens other than -0 already print identically.
        if self.fast && (float || raw == "-0") {
            return Some(Value::Literal(Box::new((
                Number::decimal(raw)?,
                raw.to_owned(),
            ))));
        }
        if !float {
            if !self.fast && *crate::value::JSON_XS && raw == "-9223372036854775808" {
                return Some(raw.into());
            }
            if let Some(i) = raw.parse::<i128>().ok().and_then(Number::integer) {
                return Some(i.into());
            }
            if self.fast {
                return Some(Value::Literal(Box::new((
                    Number::decimal(raw)?,
                    raw.to_owned(),
                ))));
            }
            // XS preserves an out-of-range integer as a string. JSON::PP
            // converts up to 20 characters to a native numeric scalar.
            if !*PURE || *crate::value::JSON_XS || raw.len() > 20 {
                return Some(raw.into());
            }
        }
        let value = match Number::decimal(raw)? {
            Number::Float(x) => x,
            n if float && (!*PURE || *crate::value::JSON_XS) => {
                // Wide integral decimals still belong to the XS float family
                // for JSON output. Use its exponent spelling only if decoding
                // it would produce the same exact integer, even after spilling.
                let canonical = crate::value::decimal(n.float(), true);
                let token = if Number::decimal(&canonical) == Some(n) {
                    canonical
                } else {
                    raw.to_owned()
                };
                return Some(Value::Literal(Box::new((n, token))));
            }
            n => return Some(n.into()),
        };
        if float && *PURE && !*crate::value::JSON_XS && value.fract() == 0. {
            if let Some(n) = Number::integer(value as i128) {
                return Some(n.into());
            }
        }
        Some(value.into())
    }
    fn digits(&mut self) -> Option<()> {
        let len = self.rest.bytes().take_while(u8::is_ascii_digit).count();
        self.rest = &self.rest[len..];
        (len != 0).then_some(())
    }
    fn object(&mut self, depth: usize) -> Option<Row> {
        if depth > 512 || !self.take("{") {
            return None;
        }
        self.space();
        let mut map = Row::new();
        if !self.take("}") {
            loop {
                let name = self.string()?;
                self.space();
                if !self.take(":") {
                    return None;
                }
                let value = self.value(depth)?;
                if map.insert(name, value).is_some() && (self.fast || !*PURE) {
                    return None;
                }
                self.space();
                if self.take("}") {
                    break;
                }
                if !self.take(",") {
                    return None;
                }
                self.space();
            }
        }
        Some(map)
    }
    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > 512 {
            return None;
        }
        self.space();
        match self.rest.as_bytes().first()? {
            b'"' => Some(self.string()?.into()),
            b'{' => self.object(depth + 1).map(Value::Object),
            b'[' => {
                self.rest = &self.rest[1..];
                self.space();
                let mut list = Vec::new();
                if !self.take("]") {
                    loop {
                        list.push(self.value(depth + 1)?);
                        self.space();
                        if self.take("]") {
                            break;
                        }
                        if !self.take(",") {
                            return None;
                        }
                    }
                }
                Some(Value::Array(list))
            }
            b'n' if self.take("null") => Some(Value::Null),
            b'f' if self.take("false") => Some(Value::Bool(false)),
            b't' if self.take("true") => Some(Value::Bool(true)),
            _ => self.number(),
        }
    }
}
pub fn decode(line: &[u8], fast: bool) -> Option<Row> {
    let mut p = Parser {
        rest: simdutf8::basic::from_utf8(line).ok()?,
        fast,
    };
    p.space();
    let row = p.object(1)?;
    p.space();
    p.rest.is_empty().then_some(row)
}
pub fn driver(line: &[u8]) -> Option<Row> {
    decode(line, false)
}
pub fn invalid(line: &[u8], fast: bool) -> i32 {
    if simdutf8::basic::from_utf8(line).is_err() {
        eprintln!("recs: input is not valid UTF-8");
        return 2;
    }
    if fast {
        eprintln!("recs: invalid record or expression operand");
        return 2;
    }
    if (*PURE && !*crate::value::JSON_XS) || line.windows(2).any(|w| w == b":]") || line.is_empty()
    {
        eprintln!("malformed JSON record");
    } else {
        eprintln!("invalid record: expected distinct key names and well-formed values");
    }
    255
}
#[test]
fn check_json() {
    for bad in [
        &br#"{"a":1,"a":3}"#[..],
        br#"{"a":{"x":1,"\u0078":2}}"#,
        br#"{"a":"\uD800"}"#,
        b"{\"a\":\"\xff\"}",
        br#"{"a":1}!"#,
        br#"{"a":0,"b":01}"#,
        br#"{"a":[1,]}"#,
        br#"{"x":.1}"#,
        br#"{"x":1e}"#,
        br#"{"x":NaN}"#,
    ] {
        assert!(decode(bad, true).is_none(), "{bad:?}");
    }
    assert_eq!(
        decode(br#"{"a":"\uD83C\uDF19\u00e9"}"#, false).unwrap()["a"],
        "🌙é".into()
    );
    assert_eq!(
        decode(br#"{"a":-9223372036854775808}"#, false).unwrap()["a"],
        i64::MIN.into()
    );
    assert_eq!(
        decode(br#"{"a":9007199254740995}"#, true).unwrap()["a"],
        9007199254740995_i64.into()
    );
    assert!(decode(
        &[b" {\"a\":".as_slice(), &vec![b'['; 100000]].concat(),
        false
    )
    .is_none());
}
