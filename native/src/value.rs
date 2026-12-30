//! Perl numeric context is distinct from a JSON string's original spelling.
//! Integer operations use the union of the signed and unsigned 64-bit ranges.
#[path = "value/short.rs"]
pub(crate) mod short;
use std::{
    cmp::Ordering,
    collections::BTreeMap,
    fmt,
    io::{self, Write},
    sync::{LazyLock, OnceLock},
};
pub type Row = BTreeMap<String, Value>;

// The standalone parser benchmark has no interpreter. Only a running
// chain can supply a resolver for its private references.
type Resolver = fn(&str, &Value, &Value) -> io::Result<Value>;
pub(crate) static RESOLVE: OnceLock<Resolver> = OnceLock::new();
fn operand(op: &str, a: &Value, b: &Value) -> io::Result<Value> {
    RESOLVE
        .get()
        .ok_or_else(|| io::Error::other("missing Perl evaluator"))?(op, a, b)
}

// Set once at dispatch, before any workers bind a pattern to the first row.
pub static TYPESCRIPT: OnceLock<bool> = OnceLock::new();

pub static PURE: LazyLock<bool> = LazyLock::new(|| {
    matches!(
        std::env::var("RECS_JSON_BACKEND").as_deref(),
        Ok("PP" | "JSONXS")
    )
});
pub static LEGACY_XS: LazyLock<bool> =
    LazyLock::new(|| std::env::var("RECS_JSON_BACKEND").as_deref() == Ok("XS37"));
/// JSON::XS uses different flags and signed integer bounds from Cpanel::JSON::XS.
pub static JSON_XS: LazyLock<bool> =
    LazyLock::new(|| std::env::var("RECS_JSON_BACKEND").as_deref() == Ok("JSONXS"));
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Number {
    Int(i128),
    Float(f64),
    NegativeZero,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    // Perl comparisons have string values "" and "1" even on an XS
    // profile which writes them as JSON false and true.
    Comparison(bool),
    Number(Number),
    // XS keeps the floating JSON representation after an integer
    // comparison, but the scalar now has exact integer text for keys.
    Compared(i128),
    // An IV with an NV cache that cannot round-trip through %.15g.
    // Its grouping behavior is the same as Compared, but JSON must
    // preserve the original digits.
    ExactKey(i128),
    // Only validated number tokens enter here. Their JSON spelling and their
    // arithmetic value live independently so even a nested copy round-trips.
    /// A number with the token it is written as. The third part is the
    /// token the input used, kept where printing the number would not
    /// give it back, so that a value no command changes is printed as it
    /// came in. With an empty second part the value is otherwise a plain
    /// number, and with the same token twice it is an integer too long
    /// for the machine, which Perl reads as a string of its digits.
    Literal(Box<(Number, String, Option<Box<str>>)>),
    String(String),
    Array(Vec<Value>),
    Object(Row),
    // A Perl Record is also a hash, but a later valuation may call
    // methods on it. The class never appears in user JSON.
    Record(Row),
    // The value lives in the Perl interpreter for this chain segment.
    // Only a private frame can carry its handle across native operators.
    PerlRef(u64),
    // A shallow copy can outlive the original row. Keep its identity
    // independently of the allocation backing the copied JSON data.
    Shared(u64, Box<Value>),
}

impl From<Number> for Value {
    fn from(v: Number) -> Self {
        Self::Number(v)
    }
}
impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Self::Number(Number::Float(v))
    }
}
impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}
impl From<String> for Value {
    fn from(v: String) -> Self {
        Self::String(v)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Self::String(v.to_owned())
    }
}
impl From<Row> for Value {
    fn from(v: Row) -> Self {
        Self::Object(v)
    }
}
impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(v: Option<T>) -> Self {
        v.map(Into::into).unwrap_or_default()
    }
}
macro_rules! numbers {
    ($($t:ty),*) => {$(impl From<$t> for Value {fn from(v:$t)->Self{Self::Number(Number::Int(v as i128))}})*};
}
numbers!(u8, i32, i64, u32, u64, usize);
impl Value {
    /// The value without the spelling its input gave it, for arithmetic.
    pub fn unspelled(self) -> Self {
        match self {
            Self::Literal(pair) if pair.2.is_some() => {
                if pair.1.is_empty() {
                    Self::Number(pair.0)
                } else if pair.2.as_deref() == Some(pair.1.as_str()) {
                    Self::String(pair.1)
                } else {
                    Self::Literal(Box::new((pair.0, pair.1, None)))
                }
            }
            other => other,
        }
    }

    /// The digits of an input integer that no machine integer holds.
    pub fn long_integer(&self) -> Option<&str> {
        match self {
            Self::Literal(pair) if pair.2.as_deref() == Some(pair.1.as_str()) => Some(&pair.1),
            _ => None,
        }
    }

    pub fn wide_decimal(&self) -> bool {
        matches!(self, Self::Literal(pair) if matches!(pair.0, Number::Int(_))
            && pair.1.contains(['.', 'e', 'E']))
    }

    /// XS stores an additional NV after a floating operation on an IV.
    /// Keep the original integer for future keys and arithmetic. Only use
    /// the NV for public JSON when its 15 digits recover the same integer.
    pub fn cache_float(&mut self) -> bool {
        if let Self::Number(Number::Int(i)) = *self {
            if i.unsigned_abs() >= 1_000_000_000_000_000 {
                *self = if Number::decimal(&decimal(i as f64, true)).and_then(Number::integral)
                    == Some(i)
                {
                    Self::Compared(i)
                } else {
                    Self::ExactKey(i)
                };
                return true;
            }
        }
        false
    }

    /// Keep the Perl floating-point spelling of an exact whole result when
    /// the same decimal digits can be recovered on a subsequent JSON read.
    /// A result such as 1e18 + 1 must still be encoded as an integer.
    pub fn arithmetic_result(n: Number, decimal_operand: bool) -> Self {
        if decimal_operand && matches!(n, Number::Int(_)) {
            // Subtraction and exact division can bring a wide floating
            // operand back into the range of exactly representable NVs.
            if n.float().abs() < 9_007_199_254_740_992. {
                return n.float().into();
            }
            let token = decimal(n.float(), true);
            if Number::decimal(&token) == Some(n) {
                return Self::Literal(Box::new((n, token, None)));
            }
        }
        n.into()
    }

    // Worker IDs are odd. Native IDs distinguish retained lookup
    // tables from references shared only within one input batch.
    pub fn new_id(retained: bool) -> u64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(4);
        NEXT.fetch_add(8, Ordering::Relaxed) + if retained { 0 } else { 2 }
    }
    // Perl retains IDs divisible by four. Reserve every other retained
    // ID for the first (tied) record emitted by each annotation group.
    pub fn annotation_id() -> u64 {
        Self::new_id(true) + 4
    }
    pub fn is_annotation(id: u64) -> bool {
        id != 0 && id.is_multiple_of(8)
    }
    pub(crate) fn detach_annotation(&mut self) {
        if matches!(self.inner(), Self::Object(_) | Self::Array(_)) {
            if let Self::Shared(_, _) = self {
                if let Self::Shared(_, value) = std::mem::take(self) {
                    *self = *value;
                }
            }
            match self {
                Self::Object(m) => m.values_mut().for_each(Self::detach_annotation),
                Self::Array(a) => a.iter_mut().for_each(Self::detach_annotation),
                _ => (),
            }
        }
    }
    pub fn share_fields(row: &mut Row, retained: bool) {
        for v in row.values_mut() {
            v.share_tree(retained);
        }
    }
    pub(crate) fn share_tree(&mut self, retained: bool) {
        match self {
            Self::Array(a) => {
                for v in a {
                    v.share_tree(retained)
                }
            }
            Self::Object(m) | Self::Record(m) => Self::share_fields(m, retained),
            _ => return,
        }
        *self = Self::Shared(Self::new_id(retained), Box::new(std::mem::take(self)));
    }
    pub fn inner(&self) -> &Self {
        if let Self::Shared(_, v) = self {
            v
        } else {
            self
        }
    }
    pub fn inner_mut(&mut self) -> &mut Self {
        if let Self::Shared(_, v) = self {
            v
        } else {
            self
        }
    }
    pub fn is_fresh_container(&self) -> bool {
        !matches!(self, Self::Shared(..)) && self.is_container()
    }
    pub fn as_str(&self) -> Option<&str> {
        if let Self::String(s) = self {
            Some(s)
        } else {
            None
        }
    }
    pub fn as_array(&self) -> Option<&Vec<Value>> {
        if let Self::Array(a) = self.inner() {
            Some(a)
        } else {
            None
        }
    }
    pub(crate) fn into_row(self) -> Option<Row> {
        match self {
            Self::Object(row) | Self::Record(row) => Some(row),
            Self::Shared(_, inner) => inner.into_row(),
            _ => None,
        }
    }
    pub fn as_object(&self) -> Option<&Row> {
        if let Self::Object(a) | Self::Record(a) = self.inner() {
            Some(a)
        } else {
            None
        }
    }
    pub fn as_array_mut(&mut self) -> Option<&mut Vec<Value>> {
        if let Self::Array(a) = self.inner_mut() {
            Some(a)
        } else {
            None
        }
    }
    pub fn as_object_mut(&mut self) -> Option<&mut Row> {
        if let Self::Object(a) | Self::Record(a) = self.inner_mut() {
            Some(a)
        } else {
            None
        }
    }
    pub fn reference_truth(&self) -> bool {
        operand("truth", self, &Self::Null).is_ok_and(|v| v.num().float() != 0.)
    }
    // Each container is a distinct Perl reference. A nested recs record
    // has a class name, but shares the same identity rules as a plain hash.
    pub fn is_container(&self) -> bool {
        matches!(
            self.inner(),
            Self::Array(_) | Self::Object(_) | Self::Record(_)
        )
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }
    // Perl emits a warning for a malformed number in the built-in
    // numeric comparators and aggregators, but still uses its prefix.
    pub fn warn_numeric(&self, operation: &str) -> bool {
        let Self::String(text) = self else {
            return false;
        };
        if !TYPESCRIPT.get().copied().unwrap_or_default()
            && text != "0 but true"
            && text.trim_ascii().parse::<f64>().is_err()
        {
            eprintln!("Argument {text:?} isn't numeric in {operation}");
            return true;
        }
        false
    }

    /// Return a JSON number without coercing strings, booleans or references.
    pub fn as_number(&self) -> Option<Number> {
        match self.inner() {
            n @ (Self::Number(_) | Self::Compared(_) | Self::ExactKey(_) | Self::Literal(_)) => {
                Some(n.num())
            }
            _ => None,
        }
    }

    pub fn num(&self) -> Number {
        match self {
            Self::Number(n) => *n,
            Self::Compared(i) | Self::ExactKey(i) => Number::Int(*i),
            Self::Literal(pair) => pair.0,
            Self::Bool(b) | Self::Comparison(b) => Number::Int(i128::from(*b)),
            Self::Null => Number::Float(0.),
            Self::String(s) => Number::coerce(s),
            Self::PerlRef(_) => operand("number", self, &Self::Null)
                .map(|n| n.num())
                .unwrap_or(Number::Float(0.)),
            Self::Array(_) | Self::Object(_) | Self::Record(_) | Self::Shared(..) => {
                Number::Int(self.identity() as i128)
            }
        }
    }
    // Emulate scalar reference identity without publishing process pointers.
    fn identity(&self) -> u64 {
        use std::hash::{BuildHasher, RandomState};
        static STATE: LazyLock<RandomState> = LazyLock::new(RandomState::new);
        let id = if let Self::Shared(id, _) = self {
            STATE.hash_one(id)
        } else {
            STATE.hash_one(std::ptr::from_ref(self))
        };
        (id & 0x3fff_ffff_fff8) | 0x4000_0000_0000
    }
    // Group keys must survive parser allocation reuse. Each decoded
    // reference belongs to one record, even when its contents are equal.
    pub fn group_label(&self, ordinal: u64) -> String {
        match self {
            Self::Object(_) | Self::Record(_) | Self::Array(_) => {
                let kind = match self {
                    Self::Array(_) => "ARRAY",
                    Self::Record(_) => "App::RecordStream::Record=HASH",
                    _ => "HASH",
                };
                use std::hash::{BuildHasher, RandomState};
                static BASE: LazyLock<u64> =
                    LazyLock::new(|| RandomState::new().hash_one("reference"));
                let tag = (BASE.wrapping_add(ordinal.wrapping_mul(8)) & 0x3fff_ffff_fff8)
                    | 0x4000_0000_0000;
                format!("{kind}(0x{tag:x})")
            }
            _ => self.key_text(),
        }
    }
    /// The text a value has as a group key or a join key. Equal numbers
    /// have one text however they are written: 3e15 and 1e20 are the keys
    /// 3000000000000000 and 100000000000000000000. Perl made a key of
    /// the text of each value, which for a float of sixteen digits or
    /// more is 3e+15, so an integer and a float of the same value fell
    /// into two groups with its XS JSON modules and into one with JSON::PP.
    pub fn key_text(&self) -> String {
        if TYPESCRIPT.get().copied().unwrap_or_default() {
            return self.text();
        }
        match self {
            // 3e18 is held as the integer it is, and printed as a float.
            Self::Number(Number::Int(i)) => i.to_string(),
            Self::Literal(pair) if self.long_integer().is_none() => match pair.0 {
                Number::Int(i) => i.to_string(),
                // A float is the number its double holds, here and in
                // arithmetic: 1e20 is 100000000000000000000 exactly.
                Number::Float(x) if x.fract() == 0. && x.abs() >= 1e15 => format!("{x:.0}"),
                _ => self.text(),
            },
            Self::Number(Number::Float(x)) if x.fract() == 0. && x.abs() >= 1e15 => {
                format!("{x:.0}")
            }
            _ => self.text(),
        }
    }
    pub fn text(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Bool(b) => u8::from(*b).to_string(),
            Self::Comparison(b) => if *b { "1" } else { "" }.into(),
            Self::Number(n) => n.to_string(),
            Self::Compared(i) | Self::ExactKey(i) => i.to_string(),
            // XS decodes decimal and exponent tokens as NVs. Preserve their
            // exact digits for arithmetic and JSON, but stringify them like
            // Perl so a key also matches its computed floating counterpart.
            Self::Literal(pair) if self.wide_decimal() => decimal(pair.0.float(), false),
            // An integer too long for the machine is its own digits.
            Self::Literal(pair) if self.long_integer().is_some() => pair.1.clone(),
            Self::Literal(pair) => pair.0.to_string(),
            Self::String(s) => s.clone(),
            Self::PerlRef(_) => operand("text", self, &Self::Null)
                .map(|s| s.text())
                .unwrap_or_default(),
            Self::Shared(_, _) => {
                let kind = match self.inner() {
                    Self::Array(_) => "ARRAY",
                    Self::Record(_) => "App::RecordStream::Record=HASH",
                    _ => "HASH",
                };
                format!("{kind}(0x{:x})", self.identity())
            }
            Self::Array(_) => format!("ARRAY(0x{:x})", self.identity()),
            Self::Record(_) => format!("App::RecordStream::Record=HASH(0x{:x})", self.identity()),
            Self::Object(_) => format!("HASH(0x{:x})", self.identity()),
        }
    }
    pub fn write_frame(&self, out: &mut impl Write) -> io::Result<()> {
        self.encode::<true>(out)
    }
    pub fn write(&self, out: &mut impl Write) -> io::Result<()> {
        self.encode::<false>(out)
    }
    fn encode<const WIRE: bool>(&self, out: &mut impl Write) -> io::Result<()> {
        match self {
            Self::Shared(id, v) => {
                v.encode::<WIRE>(out)?;
                if WIRE {
                    write_id(out, *id)?;
                }
                Ok(())
            }
            Self::PerlRef(id) if WIRE => write!(out, "\"{id}\"\t"),
            Self::PerlRef(_) => operand("json", self, &Self::Null)?.write(out),
            Self::Null => out.write_all(b"null"),
            // An unescaped tab is whitespace in JSON. Private encoders
            // never emit it elsewhere. Input files never opt into tags.
            Self::Comparison(b) if WIRE => out.write_all(if *b { b"true\t" } else { b"false\t" }),
            Self::Bool(b) | Self::Comparison(b) => {
                out.write_all(if *b { b"true" } else { b"false" })
            }
            // The Perl display precision is too low for operands which
            // will be used again. Round only at the CLI output boundary.
            // Keep non-finite operands distinct until the public encoder.
            // Overflowing exponents are legal JSON. A tagged null is NaN
            // only inside a private frame, never in a user's input.
            Self::Number(Number::Float(x)) if WIRE && x.is_nan() => out.write_all(b"null\t"),
            Self::Number(Number::Float(x)) if WIRE && x.is_infinite() => {
                out.write_all(if *x < 0. { b"-1e999" } else { b"1e999" })
            }
            Self::Number(Number::Float(x)) if WIRE => {
                // JSON::PP otherwise parses some integral exponents as IVs.
                if (9_007_199_254_740_992.0..=18_446_744_073_709_551_616.0).contains(&x.abs()) {
                    return write!(out, "{x:.1}\t");
                }
                serde_json::to_writer(&mut *out, x)?;
                // Match the Perl worker's tag. A computed NV is not a
                // token of the input: the reader neither recovers decimal
                // digits from it nor keeps its spelling.
                out.write_all(b"\t")
            }
            Self::ExactKey(i) if WIRE => write!(out, "{i}\t\t"),
            Self::ExactKey(i) => Number::Int(*i).write(out),
            Self::Compared(i) if WIRE => write!(out, "{i}\t"),
            // A comparison or division in an earlier stage cannot change
            // the integer stored in the original input field.
            Self::Compared(i) => Number::Int(*i).write(out),
            Self::Number(n) => n.write(out),
            // PP decodes public exponent tokens as integers, but a computed
            // expression remains floating until the end of a chain.
            Self::Literal(pair) if WIRE && *PURE && !*JSON_XS && self.wide_decimal() => {
                write!(out, "{}.0\t", pair.0)
            }
            // The Perl worker uses JSON::PP for private messages, even
            // under XS. PP treats integral exponents as integers but
            // decodes the same digits with a decimal point as an NV.
            Self::Literal(pair)
                if WIRE
                    && self.wide_decimal()
                    && pair.1.contains(['e', 'E'])
                    && Some(pair.0.float() as i128) == pair.0.integral() =>
            {
                write!(out, "{}.0", pair.0)
            }
            // Perl is sent what the input said, to read as it would have.
            Self::Literal(pair) => out.write_all(
                match &pair.2 {
                    Some(input) if !WIRE || pair.1.is_empty() => input.as_ref(),
                    _ => pair.1.as_str(),
                }
                .as_bytes(),
            ),
            Self::String(s) => Ok(serde_json::to_writer(out, s)?),
            Self::Record(row) if WIRE => {
                encode_row::<WIRE>(out, row)?;
                out.write_all(b"\t")
            }
            Self::Object(row) | Self::Record(row) => encode_row::<WIRE>(out, row),
            Self::Array(list) => {
                out.write_all(b"[")?;
                for (i, v) in list.iter().enumerate() {
                    if i > 0 {
                        out.write_all(b",")?;
                    }
                    v.encode::<WIRE>(out)?;
                }
                out.write_all(b"]")
            }
        }
    }
}
// A recs-to-recs pipeline carries records in memory. Its private JSON
// frames must not lose precision before the next stage reads the operands.
// External commands and the final stage still see ordinary CLI bytes.
thread_local! {
    static INTERNAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn is_intermediate() -> bool {
    INTERNAL.get()
}

pub fn intermediate<T>(enabled: bool, run: impl FnOnce() -> T) -> T {
    let outer = INTERNAL.replace(enabled);
    let result = run();
    INTERNAL.set(outer);
    result
}

pub(crate) fn write_id(out: &mut impl Write, id: u64) -> io::Result<()> {
    // A JSON whitespace suffix keeps frames consumable
    // by an ordinary decoder while preserving aliases for
    // the next recs stage. Low bit first, no leading zeros.
    let mut tag = [b' '; 67];
    tag[..3].copy_from_slice(b"\t \t");
    let len = 64 - id.leading_zeros() as usize;
    for i in 0..len {
        if id & (1 << i) != 0 {
            tag[3 + i] = b'\t';
        }
    }
    out.write_all(&tag[..3 + len])?;
    Ok(())
}

pub(crate) fn write_tagged(out: &mut impl Write, row: &Row, id: Option<u64>) -> io::Result<()> {
    write_row(out, row)?;
    if let Some(id) = id.filter(|_| is_intermediate()) {
        write_id(out, id)?;
    }
    Ok(())
}

pub fn write_row(out: &mut impl Write, row: &Row) -> io::Result<()> {
    if INTERNAL.get() {
        write_operands(out, row)
    } else {
        encode_row::<false>(out, row)
    }
}

pub fn write_operands(out: &mut impl Write, row: &Row) -> io::Result<()> {
    encode_row::<true>(out, row)
}

fn encode_row<const WIRE: bool>(out: &mut impl Write, row: &Row) -> io::Result<()> {
    out.write_all(b"{")?;
    for (i, (k, v)) in row.iter().enumerate() {
        if i > 0 {
            out.write_all(b",")?;
        }
        serde_json::to_writer(&mut *out, k)?;
        out.write_all(b":")?;
        v.encode::<WIRE>(out)?;
    }
    out.write_all(b"}")
}

impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(x) => write!(f, "{x}"),
            Self::NegativeZero => f.write_str("0"),
            Self::Float(x) if *x == 0. => f.write_str("0"),
            Self::Float(x) => f.write_str(&decimal(*x, false)),
        }
    }
}
// Perl uses 15 significant digits. Rust scientific formatting performs
// round-to-nearest-even before we place the point or pad the exponent.
pub fn decimal(x: f64, json: bool) -> String {
    if let Some(text) = short::encode(x, json, &mut [0; 24]) {
        return text.to_owned();
    }
    decimal_slow(x, json)
}
fn decimal_slow(x: f64, json: bool) -> String {
    if !x.is_finite() {
        return if json && *JSON_XS {
            if x.is_nan() {
                "-nan"
            } else if x < 0. {
                "-inf"
            } else {
                "inf"
            }
        } else if json && !*PURE {
            "null"
        } else if x.is_nan() {
            "NaN"
        } else if x < 0. {
            "-Inf"
        } else {
            "Inf"
        }
        .into();
    }
    let mut s = String::with_capacity(24);
    if x.is_sign_negative() && (x != 0. || (json && (!*PURE || *JSON_XS))) {
        s.push('-');
    }
    // The shortest digits that give the number back are also its first
    // fifteen when there are no more than fifteen of them, and they cost
    // a fraction of rounding to fifteen places.
    let mut short = [0u8; 32];
    let mut rounded = String::new();
    let sci = fifteen(x.abs(), &mut short, &mut rounded, true);
    let (mantissa, exp) = sci.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
    if !(-4..15).contains(&exp) {
        s.push_str(mantissa);
        use fmt::Write;
        write!(s, "e{exp:+03}").unwrap();
    } else {
        let mut digits = [0; 15];
        let mut n = 0;
        for c in mantissa.bytes().filter(|&c| c != b'.') {
            digits[n] = c;
            n += 1;
        }
        let digits = std::str::from_utf8(&digits[..n]).unwrap();
        if exp < 0 {
            s.push_str("0.");
            for _ in 0..(-exp - 1) {
                s.push('0');
            }
            s.push_str(digits);
        } else {
            let split = (exp + 1) as usize;
            if n > split {
                s.push_str(&digits[..split]);
                s.push('.');
                s.push_str(&digits[split..]);
            } else {
                s.push_str(digits);
                for _ in n..split {
                    s.push('0');
                }
                if json && !*PURE && x.fract() == 0. {
                    s.push_str(".0");
                }
            }
        }
    }
    s
}
/// The first fifteen significant digits of a positive float, as 1.5e2.
/// `shortest` takes them from the shortest digits where those suffice.
fn fifteen<'a>(x: f64, short: &'a mut [u8; 32], rounded: &'a mut String, shortest: bool) -> &'a str {
    let length = {
        use std::io::Write;
        let mut rest = &mut short[..];
        write!(rest, "{x:e}").unwrap();
        32 - rest.len()
    };
    let short = std::str::from_utf8(&short[..length]).unwrap();
    // A subnormal number has fewer bits, and its shortest digits can
    // differ from its first fifteen.
    if shortest && x >= f64::MIN_POSITIVE && short.find('e').is_some_and(|end| end <= 16) {
        short
    } else {
        *rounded = format!("{x:.14e}");
        rounded
    }
}
#[test]
fn whole_numbers_have_one_key() {
    assert_eq!(Value::from(1e20).key_text(), "100000000000000000000");
    assert_eq!(Value::from(-9.3e18).key_text(), "-9300000000000000000");
    assert_eq!(Value::from(3e15).key_text(), "3000000000000000");
    assert_eq!(Value::from(2.5).key_text(), "2.5");
}
#[test]
fn shortest_digits_are_the_first_fifteen() {
    // A fixed sequence of bit patterns and of decimals of 1 to 17 digits.
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let trimmed = |text: &str| {
        let (mantissa, exp) = text.split_once('e').unwrap();
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        (mantissa.to_owned(), exp.parse::<i32>().unwrap())
    };
    for round in 0..200_000 {
        let x = if round % 2 == 0 {
            f64::from_bits(next()).abs()
        } else {
            let digits = 1 + next() % 17;
            let whole = next() % 10_u64.pow(digits as u32);
            let scale = (next() % 40) as i32 - 20;
            format!("{whole}e{scale}").parse::<f64>().unwrap()
        };
        if !x.is_finite() || x == 0. {
            continue;
        }
        let (mut a, mut b, mut c, mut d) = ([0u8; 32], String::new(), [0u8; 32], String::new());
        assert_eq!(
            trimmed(fifteen(x, &mut a, &mut b, true)),
            trimmed(fifteen(x, &mut c, &mut d, false)),
            "{x:e}"
        );
    }
}
/// Whether a float is printed as a decimal that is read back as the same
/// float: one with a fraction, of at most fifteen digits, written without
/// an exponent. See `json::plain_decimal` for the token.
pub fn prints_plain(x: f64) -> bool {
    if !(x.is_finite() && x.fract() != 0. && (1e-4..1e15).contains(&x.abs())) {
        return false;
    }
    let mut short = [0u8; 32];
    let mut rest = &mut short[..];
    use std::io::Write;
    write!(rest, "{:e}", x.abs()).unwrap();
    let length = 32 - rest.len();
    short[..length].iter().position(|c| *c == b'e').is_some_and(|end| end <= 16)
}
impl Number {
    pub fn integer(n: i128) -> Option<Self> {
        (i64::MIN as i128..=u64::MAX as i128)
            .contains(&n)
            .then_some(Self::Int(n))
    }
    pub fn float(self) -> f64 {
        match self {
            Self::Int(n) => n as f64,
            Self::Float(x) => x,
            Self::NegativeZero => -0.,
        }
    }
    pub fn integral(self) -> Option<i128> {
        match self {
            Self::Int(n) => Some(n),
            Self::NegativeZero => Some(0),
            Self::Float(x) if x.fract() == 0. && x.abs() < 9_007_199_254_740_992. => {
                Some(x as i128)
            }
            _ => None,
        }
    }
    /// Above the exact-integer range of binary64, recover whole decimal
    /// values from their original digits before rounding to a double.
    pub fn decimal(s: &str) -> Option<Self> {
        let x = s.parse::<f64>().ok()?;
        if (9_007_199_254_740_992.0..=18_446_744_073_709_551_616.0).contains(&x.abs()) {
            if let Some(n) = Self::whole_decimal(s) {
                return Some(n);
            }
        }
        Some(Self::Float(x))
    }
    fn whole_decimal(s: &str) -> Option<Self> {
        let (digits, exponent) = if let Some((d, e)) = s.split_once(['e', 'E']) {
            (d, e.parse::<i32>().ok()?)
        } else {
            (s, 0)
        };
        let sign = if digits.starts_with('-') { -1 } else { 1 };
        let digits = digits.trim_start_matches(['-', '+']);
        let (whole, frac) = digits.split_once('.').unwrap_or((digits, ""));
        let digits = format!("{whole}{frac}");
        let digits = digits.trim_start_matches('0');
        let significant = digits.trim_end_matches('0');
        let zeros = i32::try_from(digits.len() - significant.len()).ok()?;
        let power = exponent
            .checked_sub(i32::try_from(frac.len()).ok()?)?
            .checked_add(zeros)?;
        let factor = 10i128.checked_pow(power.try_into().ok()?)?;
        Self::integer(sign * significant.parse::<i128>().ok()?.checked_mul(factor)?)
    }
    pub fn coerce(s: &str) -> Self {
        // Perl's documented true-but-zero string has integer semantics.
        if s == "0 but true" {
            return Self::Int(0);
        }
        let s = s.trim_matches(|c: char| c.is_ascii_whitespace());
        // A complete decimal with a point always takes the decimal
        // branch below. Skip the integer and numeric-prefix scans here.
        // Prefixes such as "3.14 seconds" still use the general grammar.
        if s.as_bytes().contains(&b'.') {
            if let Some(n) = Self::decimal(s) {
                return n;
            }
        }
        if let Ok(n) = s.parse::<i128>() {
            if let Some(n) = Self::integer(n) {
                return n;
            }
        }
        let bytes = s.as_bytes();
        let mut pos = usize::from(s.starts_with(['-', '+']));
        for word in ["infinity", "inf", "nan", "qnan", "snan"] {
            if s[pos..]
                .get(..word.len())
                .is_some_and(|v| v.eq_ignore_ascii_case(word))
            {
                return Self::Float(if word.ends_with("nan") {
                    f64::NAN
                } else if s.starts_with('-') {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                });
            }
        }
        while bytes.get(pos).is_some_and(u8::is_ascii_digit) {
            pos += 1;
        }
        let dot = bytes.get(pos) == Some(&b'.');
        if dot {
            pos += 1;
            while bytes.get(pos).is_some_and(u8::is_ascii_digit) {
                pos += 1;
            }
        }
        if matches!(bytes.get(pos), Some(b'e' | b'E')) {
            let mut end = pos + 1;
            if matches!(bytes.get(end), Some(b'+' | b'-')) {
                end += 1;
            }
            if bytes.get(end).is_some_and(u8::is_ascii_digit) {
                while bytes.get(end).is_some_and(u8::is_ascii_digit) {
                    end += 1;
                }
                pos = end;
            }
        }
        let x = match Self::decimal(&s[..pos]) {
            Some(Self::Float(x)) => x,
            Some(i) => return i,
            None => 0.,
        };
        if !dot
            && pos == s.len()
            && s.contains(['e', 'E'])
            && x.fract() == 0.
            && x.abs() < 9_007_199_254_740_992.
        {
            return Self::Int(x as i128);
        }
        Self::Float(x)
    }
    pub fn cmp_numeric(self, other: Self) -> Option<Ordering> {
        match (self, other) {
            (Self::Int(x), Self::Int(y)) => Some(x.cmp(&y)),
            (Self::Float(x), _) | (_, Self::Float(x)) if x.is_nan() => None,
            _ => Some(self.sort_key().cmp(&other.sort_key())),
        }
    }
    pub fn math(self, other: Self, op: &str) -> Option<Self> {
        let (a, b) = (self.float(), other.float());
        if let (Self::Int(x), Self::Int(y)) = (self, other) {
            let n = match op {
                "+" => x.checked_add(y),
                "-" => x.checked_sub(y),
                "*" => x.checked_mul(y),
                "/" if y != 0 && x % y == 0 && x.unsigned_abs() >= 1 << 53 => Some(x / y),
                "%" if y != 0 => {
                    let r = x % y;
                    Some(if r != 0 && (r < 0) != (y < 0) {
                        r + y
                    } else {
                        r
                    })
                }
                _ => None,
            };
            if let Some(n) = n.and_then(Self::integer) {
                return Some(n);
            }
        }
        Some(Self::Float(match op {
            "+" => a + b,
            "-" => a - b,
            "*" => a * b,
            "/" if b != 0. => a / b,
            "%" => {
                // Perl examines the divisor first. If only the dividend
                // forces a floating remainder, Perl rounds the divisor
                // instead of truncating it. An exact u64::MAX still fits
                // even though casting it to f64 rounds it up to 2^64.
                let outside = |n: Self| matches!(n, Self::Float(f) if f.is_nan() || f.abs() >= 18446744073709551616.);
                if outside(self) || outside(other) {
                    let b = if outside(other) { b } else { b.round() };
                    if b == 0. {
                        return None;
                    }
                    let r = a % b;
                    return Some(Self::Float(
                        if r != 0. && r.is_sign_negative() != b.is_sign_negative() {
                            r + b
                        } else {
                            r
                        },
                    ));
                }
                let (x, y) = (
                    self.integral().unwrap_or(a as i128),
                    other.integral().unwrap_or(b as i128),
                );
                let r = x.checked_rem(y)?;
                return Self::integer(if r != 0 && (r < 0) != (y < 0) {
                    r + y
                } else {
                    r
                });
            }
            _ => return None,
        }))
    }
    pub(crate) fn write(self, out: &mut impl Write) -> io::Result<()> {
        match self {
            Self::Int(i) => out.write_all(itoa::Buffer::new().format(i).as_bytes()),
            Self::NegativeZero => out.write_all(b"-0"),
            Self::Float(x) => match short::encode(x, true, &mut [0; 24]) {
                Some(text) => out.write_all(text.as_bytes()),
                None => out.write_all(decimal_slow(x, true).as_bytes()),
            },
        }
    }
}
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut buf = Vec::new();
        self.write(&mut buf).map_err(|_| fmt::Error)?;
        f.write_str(std::str::from_utf8(&buf).map_err(|_| fmt::Error)?)
    }
}

impl Number {
    // Encode a normalized significand with space for all 64 integer bits.
    // This keeps adjacent integers above 2^53 distinct in external sort runs.
    pub fn sort_key(self) -> u128 {
        let (neg, significand, exponent) = match self {
            Self::Int(n) => (n < 0, n.unsigned_abs() as u64, 0),
            Self::Float(f) if f.is_nan() => (false, 0, 0),
            Self::Float(f) => {
                let bits = f.to_bits();
                let exp = ((bits >> 52) & 2047) as i32;
                let mantissa = bits & ((1 << 52) - 1);
                (
                    f.is_sign_negative(),
                    mantissa | if exp > 0 { 1 << 52 } else { 0 },
                    exp.max(1) - 1075,
                )
            }
            Self::NegativeZero => (false, 0, 0),
        };
        let zero = 1u128 << 127;
        if significand == 0 {
            return zero;
        }
        let shift = significand.leading_zeros();
        let exp = exponent + 63 - shift as i32 + 1075;
        let magnitude = ((exp as u128) << 64) | ((significand << shift) as u128);
        if neg {
            zero - magnitude
        } else {
            zero + magnitude
        }
    }
}
