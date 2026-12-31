//! Validate an entire record, preserving the distinction between an integer,
//! a decimal lexeme and a quoted number. UTF-8 is checked once at entry.
use crate::value::{Number, Row, Value, PURE};

thread_local! {
    static INTERNAL_INPUT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn is_internal() -> bool {
    INTERNAL_INPUT.get()
}

// Only consume type tags in frames emitted by our own record encoders.
pub(crate) fn internal_input<T>(enabled: bool, run: impl FnOnce() -> T) -> T {
    let outer = INTERNAL_INPUT.replace(enabled);
    let result = run();
    INTERNAL_INPUT.set(outer);
    result
}

static REPEATED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

thread_local! {
    /// Set while this thread decodes a piece of input for the pool.
    static IN_PIECE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The first repeated key of that piece, if no report was made yet.
    static FIRST_REPEATED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

/// Run the pool's work on one piece of input. A piece may be decoded
/// before an earlier one, so it does not report a repeated key itself:
/// the key comes back, and the coordinator passes it to `report_repeated`
/// when the piece's turn comes. The report is then the same for every
/// thread count.
pub fn piece<T>(work: impl FnOnce() -> T) -> (T, Option<String>) {
    let outer = IN_PIECE.replace(true);
    let result = work();
    IN_PIECE.set(outer);
    (result, FIRST_REPEATED.take())
}

/// Report the first repeated key of the input, once per process.
pub fn report_repeated(name: &str) {
    if !REPEATED.swap(true, std::sync::atomic::Ordering::AcqRel) {
        eprintln!(
            "recs: a record has the key {name:?} more than once. The last value is kept, in this and in any later record"
        );
    }
}

/// Whether a number token is a decimal that every encoder prints as it
/// stands: digits on both sides of the point, the last of them not 0, at
/// most 15 significant ones, and no smaller than 0.0001. Those are the
/// numbers that fifteen digits hold exactly and that are not written
/// with an exponent. It saves printing each number to compare it with
/// its token.
fn plain_decimal(token: &[u8]) -> bool {
    let digits = token.strip_prefix(b"-").unwrap_or(token);
    let Some(point) = digits.iter().position(|c| *c == b'.') else {
        return false;
    };
    let (whole, fraction) = (&digits[..point], &digits[point + 1..]);
    if fraction.last().is_none_or(|c| *c == b'0') || !fraction.iter().all(u8::is_ascii_digit) {
        return false;
    }
    if whole == b"0" {
        let zeros = fraction.iter().take_while(|c| **c == b'0').count();
        zeros <= 3 && fraction.len() - zeros <= 15
    } else {
        whole.len() + fraction.len() <= 15
    }
}

#[test]
fn plain_decimals_print_as_written() {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut plain = 0;
    for _ in 0..200_000 {
        let whole = next() % 10_u64.pow((next() % 17) as u32);
        let places = (next() % 19) as usize;
        let fraction = next() % 10_u64.pow(places.min(18) as u32);
        let sign = if next() % 4 == 0 { "-" } else { "" };
        let token = format!("{sign}{whole}.{fraction:0places$}");
        if places == 0 || !plain_decimal(token.as_bytes()) {
            continue;
        }
        plain += 1;
        let number = Number::decimal(&token).unwrap();
        assert!(matches!(number, Number::Float(_)), "{token}");
        assert_eq!(number.to_string(), token);
        assert!(crate::value::prints_plain(number.float()), "{token}");
    }
    assert!(plain > 20_000);
    for token in ["1.50", "0.00001", "1234567890.123456", "1e3", "7", "-0.0", "1.", "0.0", "12.0"] {
        assert!(!plain_decimal(token.as_bytes()), "{token}");
    }
    for token in ["1.5", "-0.0001", "123456789.123456", "0.123456789012345"] {
        assert!(plain_decimal(token.as_bytes()), "{token}");
    }
}

fn repeated_name(name: &str) {
    if REPEATED.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    if IN_PIECE.get() {
        FIRST_REPEATED.with_borrow_mut(|first| {
            first.get_or_insert_with(|| name.to_owned());
        });
    } else {
        report_repeated(name);
    }
}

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
    /// A number, with the token it was written as where printing the
    /// number would not give that token back: 1.50, 1E3, -0 and an
    /// integer beyond 64 bits. A value no command changes is printed as
    /// it came in. Perl 4.0.25 respelled each of these, or made the long
    /// integer a string.
    fn number(&mut self) -> Option<Value> {
        let start = self.rest;
        let value = self.number_value()?;
        let raw = &start[..start.len() - self.rest.len()];
        // A number that a stage or a snippet computed carries a tag: it
        // has no spelling of its own to keep.
        if self.fast
            || raw.ends_with('\t')
            || crate::value::TYPESCRIPT.get().copied().unwrap_or_default()
        {
            return Some(value);
        }
        let integer = raw.bytes().all(|c| c.is_ascii_digit() || c == b'-');
        let spelled = |number, token: String| {
            Some(Value::Literal(Box::new((number, token, Some(raw.into())))))
        };
        match value {
            Value::Number(Number::Int(_)) if integer && raw != "-0" => Some(value),
            // The usual decimal, such as 12.5, is printed as written.
            Value::Number(Number::Float(_)) if plain_decimal(raw.as_bytes()) => Some(value),
            // Any other is given its token to print. Seldom is that the
            // token it would have anyway, as for 1e-05.
            Value::Number(n @ Number::Float(_)) => spelled(n, String::new()),
            Value::Number(n) => {
                let mut printed = [0u8; 48];
                let mut out = std::io::Cursor::new(&mut printed[..]);
                let same = n.write(&mut out).is_ok() && {
                    let end = out.position() as usize;
                    &printed[..end] == raw.as_bytes()
                };
                if same {
                    Some(value)
                } else {
                    spelled(n, String::new())
                }
            }
            Value::Literal(pair) if pair.1 != raw => spelled(pair.0, pair.1),
            // Perl's XS decoders make a string of an integer they cannot hold.
            Value::String(digits) => spelled(Number::Float(raw.parse().ok()?), digits),
            other => Some(other),
        }
    }
    fn number_value(&mut self) -> Option<Value> {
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
        // Private frames distinguish a computed Perl NV from decimal
        // source digits. Converting its shortest spelling to an integer
        // would corrupt both the low bits and string context.
        if INTERNAL_INPUT.get() && self.take("\t") {
            return Some(if float {
                Value::Number(Number::Float(raw.parse().ok()?))
            } else if self.take("\t") {
                Value::ExactKey(raw.parse().ok()?)
            } else {
                Value::Compared(raw.parse().ok()?)
            });
        }
        // The new fast language promises lexical round trips for untouched
        // numeric tokens, including -0 and bare integers beyond the UV limit.
        // In-range integer tokens other than -0 already print identically.
        if self.fast && (float || raw == "-0") {
            return Some(Value::Literal(Box::new((
                Number::decimal(raw)?,
                raw.to_owned(),
                None,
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
                    None,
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
                return Some(Value::Literal(Box::new((n, token, None))));
            }
            n => return Some(n.into()),
        };
        if float && *PURE && !*crate::value::JSON_XS && value.fract() == 0. {
            if let Some(n) = Number::integer(value as i128) {
                // PP prints a whole decimal using integer digits, but its
                // original NV flag survives string context. A bare IV may
                // instead become quoted after a string comparison.
                return Some(if raw.contains('.') {
                    Value::Literal(Box::new((n, n.to_string(), None)))
                } else {
                    n.into()
                });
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
                // A name written twice keeps its last value, as JSON::PP,
                // JavaScript and Python read it. Say so once, because the
                // record that comes out has lost the earlier value.
                match map.entry(name) {
                    std::collections::btree_map::Entry::Occupied(mut slot) => {
                        repeated_name(slot.key());
                        slot.insert(value);
                    }
                    std::collections::btree_map::Entry::Vacant(slot) => {
                        slot.insert(value);
                    }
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
    fn container(&mut self, v: Value) -> Option<Value> {
        if !INTERNAL_INPUT.get() || !self.take("\t \t") {
            return Some(v);
        }
        let mut id = 0u64;
        let mut bit = 0;
        while matches!(self.rest.as_bytes().first(), Some(b' ' | b'\t')) {
            if bit >= 64 {
                return None;
            }
            if self.rest.starts_with('\t') {
                id |= 1 << bit;
            }
            self.rest = &self.rest[1..];
            bit += 1;
        }
        Some(Value::Shared(id, Box::new(v)))
    }
    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > 512 {
            return None;
        }
        self.space();
        match self.rest.as_bytes().first()? {
            b'"' => {
                let s = self.string()?;
                Some(if INTERNAL_INPUT.get() && self.take("\t") {
                    Value::PerlRef(s.parse().ok()?)
                } else {
                    s.into()
                })
            }
            b'{' => {
                let row = self.object(depth + 1)?;
                let value =
                    if INTERNAL_INPUT.get() && !self.rest.starts_with("\t \t") && self.take("\t") {
                        Value::Record(row)
                    } else {
                        Value::Object(row)
                    };
                self.container(value)
            }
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
                self.container(Value::Array(list))
            }
            b'n' if self.take("null") => Some(if INTERNAL_INPUT.get() && self.take("\t") {
                Value::Number(Number::Float(f64::NAN))
            } else {
                Value::Null
            }),
            // JSON::PP emits bare NaN in replies from the private Perl
            // worker. External JSON must still reject that token.
            b'N' if INTERNAL_INPUT.get() && self.take("NaN") => {
                Some(Value::Number(Number::Float(f64::NAN)))
            }
            b'f' | b't' => {
                let value = self.take("true");
                if !value && !self.take("false") {
                    return None;
                }
                if INTERNAL_INPUT.get() && self.take("\t") {
                    Some(Value::Comparison(value))
                } else {
                    Some(Value::Bool(value))
                }
            }
            _ => self.number(),
        }
    }
}
// A worker can emit the same record twice. Only private frames
// carry a whitespace suffix after the top-level closing brace.
// The high bit is private metadata for a single unblessed xform
// return. Ordinary consumers receive only the underlying reference ID.
pub(crate) const UNBLESSED: u64 = 1 << 63;
pub(crate) fn unblessed(line: &[u8]) -> bool {
    frame_id(line).is_some_and(|id| id & UNBLESSED != 0)
}
pub(crate) fn row_id(line: &[u8]) -> Option<u64> {
    frame_id(line).map(|id| id & !UNBLESSED)
}
pub(crate) fn frame_id(line: &[u8]) -> Option<u64> {
    if !INTERNAL_INPUT.get() || line.last() != Some(&b'\t') {
        return None;
    }
    let tag = &line[memchr::memrchr(b'}', line)? + 1..];
    let bits = tag.strip_prefix(b"\t \t")?;
    if bits.len() > 64 {
        return None;
    }
    Some(
        bits.iter()
            .enumerate()
            .fold(0, |id, (i, c)| id | (u64::from(*c == b'\t') << i)),
    )
}
/// A validated public numeric slot may still need backend-specific
/// treatment of decimal precision, signed zero and integer overflow.
pub(crate) fn number_token(raw: &[u8], fast: bool) -> Option<Value> {
    let mut p = Parser {
        rest: std::str::from_utf8(raw).ok()?,
        fast,
    };
    let value = p.number()?;
    p.rest.is_empty().then_some(value)
}
#[cfg(target_os = "linux")]
pub(crate) fn public_number(token: &[u8]) -> Option<Value> {
    if token == b"null" {
        return Some(Value::Null);
    }
    let mut parser = Parser {
        rest: std::str::from_utf8(token).ok()?,
        fast: false,
    };
    let value = parser.number()?;
    parser.rest.is_empty().then_some(value)
}

pub fn decode(line: &[u8], fast: bool) -> Option<Row> {
    // Cpanel::JSON::XS accepts a BOM at the start of each independently
    // decoded record. PP and JSON::XS reject one after the first line.
    let line = if !fast && !*PURE {
        line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line)
    } else {
        line
    };
    record(line, fast, false)
}

/// Array items have already passed the JSON decoder's top-level container
/// check. Record->new treats any non-hash item as a lone hash key.
pub fn array_item(line: &[u8]) -> Option<Row> {
    record(line, false, true)
}

fn record(line: &[u8], fast: bool, item: bool) -> Option<Row> {
    let mut p = Parser {
        rest: simdutf8::basic::from_utf8(line).ok()?,
        fast,
    };
    p.space();
    if p.rest.starts_with('{') {
        let row = p.object(1)?;
        p.space();
        return p.rest.is_empty().then_some(row);
    }
    if fast {
        return None;
    }
    // A reference passed to Record->new is interpreted as a single
    // hash-list argument. JSON::XS also accepts bare scalar values, and
    // JSON::PP exposes its blessed booleans even in object/array mode.
    let v = p.value(0)?;
    p.space();
    if !p.rest.is_empty()
        || !(item
            || matches!(v, Value::Array(_))
            || *crate::value::JSON_XS
            || (*PURE && matches!(v, Value::Bool(_))))
    {
        return None;
    }
    if v.is_null() {
        eprintln!("Use of uninitialized value in anonymous hash");
    }
    eprintln!("Odd number of elements in anonymous hash");
    Some(Row::from([(v.text(), Value::Null)]))
}
pub fn driver(line: &[u8]) -> Option<Row> {
    decode(line, false)
}
thread_local! {
    // Parallel readers transfer this diagnostic with the failing record.
    static OPERAND_ERROR:std::cell::Cell<Option<&'static str>>=const{std::cell::Cell::new(None)};
}
pub fn operand_error(message: &'static str) {
    OPERAND_ERROR.set(Some(message))
}
pub fn take_operand_error() -> Option<&'static str> {
    OPERAND_ERROR.take()
}
thread_local! {
    static NAMED_INPUT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Perl opens named inputs through a handle whose terminal check leaves
/// ENOTTY in $!. Fatal record errors use that status for a file argument
/// even when redirecting the same file on stdin would give 255.
pub(crate) struct InputScope(bool);
impl Drop for InputScope {
    fn drop(&mut self) {
        NAMED_INPUT.set(self.0);
    }
}
pub(crate) fn named_input(named: bool) -> InputScope {
    InputScope(NAMED_INPUT.replace(named))
}
pub(crate) fn record_error() -> i32 {
    if NAMED_INPUT.get() && !crate::value::TYPESCRIPT.get().copied().unwrap_or_default() {
        25
    } else {
        255
    }
}
pub fn invalid(line: &[u8], fast: bool) -> i32 {
    invalid_at(line, fast, 0)
}
pub fn invalid_at(line: &[u8], fast: bool, line_number: u64) -> i32 {
    if let Some(message) = OPERAND_ERROR.take() {
        eprintln!("{message}");
        return if fast { 2 } else { record_error() };
    }
    if simdutf8::basic::from_utf8(line).is_err() {
        eprintln!("recs: input is not valid UTF-8");
        return 2;
    }
    if fast {
        eprintln!("recs: invalid record or expression operand");
        return 2;
    }
    // Distinguish grammar errors from invalid values and duplicate names.
    // Only parse the failing record for diagnostics. serde_json supplies
    // the location, including for a truncated string or nested array.
    let pp = *PURE && !*crate::value::JSON_XS;
    let text = std::str::from_utf8(line).unwrap().trim_end();
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(serde_json::Value::Object(_)) => eprintln!("invalid field path in record"),
        Ok(_) => eprintln!("JSON text must be an object or array"),
        Err(error) => {
            let reason = error.to_string();
            let format = if reason.starts_with("key must be a string") {
                pp
            } else if reason.starts_with("trailing comma") {
                pp || text.as_bytes().get(error.column().saturating_sub(1)) == Some(&b']')
            } else if reason.starts_with("EOF while parsing a value") {
                text.is_empty() || (!pp && text.ends_with([':', ',', '[']))
            } else {
                [
                    "expected value",
                    "invalid number",
                    "trailing characters",
                    "EOF while parsing a string",
                    "control character",
                    "recursion limit",
                ]
                .iter()
                .any(|prefix| reason.starts_with(prefix))
            };
            // The decoder sees one record, so its own line number is
            // relative to that record, not the position in the file.
            let location = if line_number > 0 {
                reason.replace(
                    " at line 1 column ",
                    &format!(" at line {line_number} column "),
                )
            } else {
                reason
            };
            if format {
                eprintln!("malformed JSON record: {location}");
            } else if location.starts_with("unexpected end of hex escape") {
                eprintln!("invalid surrogate pair at column {}", error.column());
            } else {
                eprintln!("invalid record: {location}");
            }
        }
    }
    record_error()
}
#[test]
fn check_json() {
    for bad in [
        &br#"{"a":"\uD800"}"#[..],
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
    assert_eq!(decode(br#"{"a":1,"a":3}"#, true).unwrap()["a"], 3_i64.into());
    assert_eq!(
        decode(br#"{"a":{"x":1,"\u0078":2}}"#, false).unwrap()["a"],
        Value::Object(Row::from([("x".into(), 2_i64.into())]))
    );
    assert_eq!(
        decode(br#"{"a":-9223372036854775808}"#, false).unwrap()["a"],
        if *crate::value::JSON_XS {
            Value::String(i64::MIN.to_string())
        } else {
            i64::MIN.into()
        }
    );
    assert_eq!(
        decode(br#"{"a":-9223372036854775808}"#, true).unwrap()["a"],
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
