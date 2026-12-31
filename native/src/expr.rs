//! Compile the common Perl subset or the explicit fast language before input.
//! A record's shape or scalar type never changes the selected interpreter.
pub use crate::value::Row;
use crate::value::{Number, Value, PURE};
use pcre2::bytes::{Regex, RegexBuilder};
use std::cmp::Ordering;
pub fn key(s: &str) -> bool {
    !s.is_empty() && s.chars().all(key_char)
}
fn key_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || c == '_'
        || (!c.is_ascii() && !c.is_control() && !c.is_whitespace())
}
#[derive(Clone, Debug)]
enum Atom {
    Field(String, bool),
    Literal(Value),
    Function(String, Vec<Atom>),
    Regex(Box<Atom>, Regex, bool),
    Binary(Box<Atom>, String, Box<Atom>),
    Not(Box<Atom>),
}
#[derive(Debug)]
pub struct Expr {
    dest: Option<String>,
    fuzzy_dest: bool,
    resolved: Vec<(String, std::sync::OnceLock<String>)>,
    root: Atom,
    pub fast: bool,
}
struct Parser<'a> {
    s: &'a str,
    fast: bool,
    line: bool,
}
fn literal_key(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| key_char(c) || matches!(c, '-' | '.' | ' '))
}
fn pattern() -> RegexBuilder {
    let mut b = RegexBuilder::new();
    b.utf(true).ucp(true);
    b
}
fn valid_path(path: &str) -> bool {
    let mut parts = path.split('/');
    literal_key(parts.next().unwrap_or(""))
        && parts.clone().count() < 64
        && parts.all(|p| {
            literal_key(p)
                || p.strip_prefix('#').is_some_and(|n| {
                    if n.bytes().all(|c| c.is_ascii_digit()) {
                        n.parse::<u32>().is_ok_and(|i| i <= 1_000_000)
                    } else {
                        key(n.strip_prefix('-').unwrap_or(n))
                    }
                })
        })
}
impl<'a> Parser<'a> {
    fn trim(&mut self) {
        self.s = self.s.trim_start();
    }
    fn take(&mut self, s: &str) -> bool {
        self.trim();
        if let Some(rest) = self.s.strip_prefix(s) {
            self.s = rest;
            true
        } else {
            false
        }
    }
    fn until(&mut self, delim: &str) -> Option<&'a str> {
        let (s, rest) = self.s.split_once(delim)?;
        self.s = rest;
        Some(s)
    }
    fn ident(&mut self) -> Option<&'a str> {
        let n = self
            .s
            .chars()
            .take_while(|&c| key_char(c))
            .map(char::len_utf8)
            .sum::<usize>();
        let (name, rest) = self.s.split_at(n);
        self.s = rest;
        (n > 0).then_some(name)
    }
    fn atom(&mut self, depth: usize) -> Option<Atom> {
        if depth > 48 {
            return None;
        }
        self.trim();
        if self.take("(") {
            let a = self.expression(0, depth + 1)?;
            return self.take(")").then_some(a);
        }
        if self.take("!") {
            return Some(Atom::Not(Box::new(self.atom(depth + 1)?)));
        }
        if !self.fast && self.s.starts_with("not") && !self.s[3..].starts_with(key_char) {
            self.s = &self.s[3..];
            self.trim();
            if self.s.starts_with('(') {
                return Some(Atom::Not(Box::new(self.atom(depth + 1)?)));
            }
            return Some(Atom::Not(Box::new(self.expression(2, depth + 1)?)));
        }
        if self.line && self.take("$line") {
            return Some(Atom::Field("$line".into(), false));
        }
        if self.take("{{") {
            let name = self.until("}}")?.trim_end_matches('/');
            return valid_path(name).then(|| Atom::Field(name.into(), true));
        }
        if self.take("$r->{") {
            let name = self.until("}")?;
            let name = if let Some(q @ ('\'' | '"')) = name.chars().next() {
                name.strip_prefix(q)?
                    .strip_suffix(q)
                    .filter(|s| literal_key(s))?
            } else {
                key(name).then_some(name)?
            };
            return Some(Atom::Field(name.into(), false));
        }
        if self.fast
            && self.s.starts_with('.')
            && !self.s.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
        {
            self.s = &self.s[1..];
            let mut name = self.ident()?.to_owned();
            loop {
                if self.s.starts_with('.') {
                    self.s = &self.s[1..];
                    name.push('/');
                    name.push_str(self.ident()?);
                } else if self.s.starts_with('[') {
                    self.s = &self.s[1..];
                    name.push_str("/#");
                    name.push_str(self.until("]")?);
                } else {
                    break;
                }
            }
            return valid_path(&name).then_some(Atom::Field(name, false));
        }
        let first = self.s.chars().next()?;
        if matches!(first, '"' | '\'') {
            let raw = self.s;
            self.s = &self.s[1..];
            let mut escaped = false;
            for (i, c) in self.s.char_indices() {
                if escaped {
                    escaped = false;
                    continue;
                }
                if c == '\\' {
                    if !self.fast {
                        return None;
                    }
                    escaped = true;
                    continue;
                }
                if !self.fast && first == '"' && matches!(c, '$' | '@') {
                    return None;
                }
                if c == first {
                    let s = if self.fast && first == '"' {
                        serde_json::from_str::<String>(&raw[..i + 2]).ok()?
                    } else {
                        self.s[..i].into()
                    };
                    self.s = &self.s[i + 1..];
                    if !self.fast && s.contains("{{") {
                        // RecordStream expands key specs before the Perl
                        // compiler parses double-quoted strings.
                        if first != '"' {
                            return None;
                        }
                        let mut rest = s.as_str();
                        let mut result = Atom::Literal("".into());
                        for _ in 0..48 {
                            let Some((prefix, suffix)) = rest.split_once("{{") else {
                                return Some(Atom::Binary(
                                    Box::new(result),
                                    ".".into(),
                                    Box::new(Atom::Literal(rest.into())),
                                ));
                            };
                            let (key, tail) = suffix.split_once("}}")?;
                            if !valid_path(key) {
                                return None;
                            }
                            if !prefix.is_empty() {
                                result = Atom::Binary(
                                    Box::new(result),
                                    ".".into(),
                                    Box::new(Atom::Literal(prefix.into())),
                                );
                            }
                            result = Atom::Binary(
                                Box::new(result),
                                ".".into(),
                                Box::new(Atom::Field(key.into(), true)),
                            );
                            rest = tail;
                        }
                        return None;
                    }
                    return Some(Atom::Literal(s.into()));
                }
            }
            return None;
        }
        if first.is_ascii_digit() || first == '-' || first == '.' {
            let orig = self.s;
            if first == '-' {
                self.s = &self.s[1..];
            }
            let int = self.s.bytes().take_while(u8::is_ascii_digit).count();
            if !self.fast && int > 1 && self.s.starts_with('0') {
                return None;
            }
            self.s = &self.s[int..];
            if self.s.starts_with('.') {
                self.s = &self.s[1..];
                self.s = self.s.trim_start_matches(|c: char| c.is_ascii_digit());
            }
            if self.s.starts_with(['e', 'E']) {
                self.s = &self.s[1..];
                if self.s.starts_with(['+', '-']) {
                    self.s = &self.s[1..];
                }
                self.s = self.s.trim_start_matches(|c: char| c.is_ascii_digit());
            }
            if !self.fast && self.s.starts_with('.') {
                // A version literal (1.2.3) or range (1..3) requires Perl.
                return None;
            }
            let raw = &orig[..orig.len() - self.s.len()];
            if let Some(n) = raw.parse().ok().and_then(Number::integer) {
                return Some(Atom::Literal(n.into()));
            }
            return Some(Atom::Literal(Value::arithmetic_result(
                Number::decimal(raw)?,
                !self.fast,
            )));
        }
        let name = self.ident()?;
        match name {
            "true" | "false" if self.fast => return Some(Atom::Literal((name == "true").into())),
            "null" if self.fast => return Some(Atom::Literal(Value::Null)),
            "undef" if !self.fast => return Some(Atom::Literal(Value::Null)),
            "length" | "lc" | "uc" | "defined" | "abs" | "int" | "index" | "substr" => {}
            "lower" | "upper" | "trim" | "starts_with" | "ends_with" | "contains" | "replace"
            | "match" | "coalesce"
                if self.fast => {}
            _ => return None,
        }
        if !self.take("(") {
            if !self.fast && matches!(name, "length" | "lc" | "uc" | "defined" | "int" | "abs") {
                return Some(Atom::Function(
                    name.into(),
                    vec![self.expression(6, depth + 1)?],
                ));
            }
            return None;
        }
        let mut args = vec![self.expression(0, depth + 1)?];
        while self.take(",") {
            args.push(self.expression(0, depth + 1)?);
        }
        if !self.take(")") {
            return None;
        }
        let arity = match name {
            "substr" if args.len() == 3 => 3,
            "index" | "substr" | "starts_with" | "ends_with" | "contains" | "match"
            | "coalesce" => 2,
            "replace" => 3,
            _ => 1,
        };
        if args.len() != arity {
            return None;
        }
        if name == "match" {
            let Atom::Literal(Value::String(p)) = args.pop()? else {
                return None;
            };
            return Some(Atom::Regex(
                Box::new(args.pop()?),
                pattern().build(&p).ok()?,
                false,
            ));
        }
        Some(Atom::Function(name.into(), args))
    }
    fn expression(&mut self, min: u8, depth: usize) -> Option<Atom> {
        let mut left = self.atom(depth)?;
        let mut previous = None;
        for _ in 0..48 {
            self.trim();
            let Some((op, prec)) = [
                ("or", 0),
                ("and", 1),
                ("||", 2),
                ("&&", 3),
                ("==", 4),
                ("!=", 4),
                ("eq", 4),
                ("ne", 4),
                (">=", 5),
                ("<=", 5),
                (">", 5),
                ("<", 5),
                ("ge", 5),
                ("le", 5),
                ("gt", 5),
                ("lt", 5),
                ("+", 6),
                ("-", 6),
                (".", 6),
                ("*", 7),
                ("/", 7),
                ("%", 7),
                ("=~", 8),
                ("!~", 8),
            ]
            .into_iter()
            .find(|(op, _)| self.s.starts_with(op)) else {
                break;
            };
            if matches!(op, "and" | "or") && (self.fast || self.s[op.len()..].starts_with(key_char))
            {
                return None;
            }
            if prec < min {
                break;
            }
            self.s = &self.s[op.len()..];
            let op = match op {
                "and" => "&&",
                "or" => "||",
                other => other,
            };
            if matches!(op, "=~" | "!~") {
                self.take("m");
                if !self.take("/") {
                    return None;
                }
                let mut escaped = false;
                let end = self.s.char_indices().find_map(|(i, c)| {
                    if escaped {
                        escaped = false;
                        None
                    } else if c == '\\' {
                        escaped = true;
                        None
                    } else {
                        (c == '/').then_some(i)
                    }
                })?;
                let p = &self.s[..end];
                self.s = &self.s[end + 1..];
                if !self.fast
                    && (p.contains("{{")
                        || p.contains('@')
                        || p.trim_end_matches('$').contains('$'))
                {
                    return None;
                }
                let mut b = pattern();
                while let Some(flag @ ('i' | 's' | 'm' | 'x')) = self.s.chars().next() {
                    self.s = &self.s[1..];
                    match flag {
                        'i' => b.caseless(true),
                        's' => b.dotall(true),
                        'x' => b.extended(true),
                        _ => b.multi_line(true),
                    };
                }
                left = Atom::Regex(Box::new(left), b.build(p).ok()?, op == "!~");
            } else {
                let right = self.expression(prec + 1, depth + 1)?;
                // Perl chains like a < b <= c compare adjacent pairs. Each
                // expression here is pure, so re-reading the middle is safe.
                let chained = previous.take().filter(|(p, _)| *p == prec);
                if matches!(prec, 4 | 5) && !self.fast {
                    previous = Some((prec, right.clone()));
                }
                left = if let Some((_, middle)) = chained {
                    let pair = Atom::Binary(Box::new(middle), op.into(), Box::new(right));
                    Atom::Binary(Box::new(left), "&&".into(), Box::new(pair))
                } else {
                    Atom::Binary(Box::new(left), op.into(), Box::new(right))
                };
            }
        }
        Some(left)
    }
}
// Borrow unescaped components on the hot path. A quoted slash is part
// of the field name, including when it occurs inside an array path.
pub fn components(mut k: &str) -> impl Iterator<Item = std::borrow::Cow<'_, str>> {
    let mut done = false;
    std::iter::from_fn(move || {
        if done {
            return None;
        }
        let mut start = 0;
        while let Some(i) = k[start..].find('/') {
            let at = start + i;
            if at > 0 && k.as_bytes()[at - 1] == b'\\' {
                start = at + 1;
                continue;
            }
            let token = &k[..at];
            k = &k[at + 1..];
            return Some(if start == 0 {
                token.into()
            } else {
                token.replace("\\/", "/").into()
            });
        }
        done = true;
        Some(if start == 0 {
            k.into()
        } else {
            k.replace("\\/", "/").into()
        })
    })
}
pub fn absent_parent<'a>(row: &Row, key: &'a str) -> Option<&'a str> {
    key.match_indices('/')
        .map(|(i, _)| &key[..i])
        .find(|prefix| !prefix.ends_with('\\') && lookup(row, prefix).is_none_or(Value::is_null))
}
pub fn path_mut<'a>(row: &'a mut Row, k: &str) -> Option<&'a mut Value> {
    let mut parts = components(k);
    let mut v = row.entry(parts.next()?.into_owned()).or_default();
    for part in parts {
        if let Some(i) = part.strip_prefix('#') {
            if !i.bytes().all(|c| c.is_ascii_digit()) && v.as_object().is_some() {
                v = v.as_object_mut()?.entry(part.into_owned()).or_default();
                continue;
            }
            let i = i.parse::<usize>().ok().filter(|i| *i <= 1_000_000)?;
            if v.is_null() {
                *v = Value::Array(vec![])
            }
            let a = v.as_array_mut()?;
            if i >= a.len() {
                a.resize(i + 1, Value::Null);
            }
            v = &mut a[i];
        } else {
            if v.is_null() {
                *v = Value::Object(Row::new())
            }
            v = v.as_object_mut()?.entry(part.into_owned()).or_default();
        }
    }
    Some(v)
}
/// The value a command reads at a key: null where the record has no such
/// field. None where the path cannot exist, as for `path_mut`. A read
/// never adds the field to the record. Perl 4.0.25 read through a
/// reference to the hash element, which created it and its parents.
pub fn read<'a>(row: &'a Row, k: &str) -> Option<&'a Value> {
    static NULL: Value = Value::Null;
    let mut parts = components(k);
    let Some(mut v) = row.get(parts.next()?.as_ref()) else {
        return Some(&NULL);
    };
    // Once a part is missing the rest is checked against null, so that a
    // path no record could hold is refused whether or not this one has it.
    for part in parts {
        let next = if let Some(i) = part.strip_prefix('#') {
            if !i.bytes().all(|c| c.is_ascii_digit()) && v.as_object().is_some() {
                v.as_object()?.get(part.as_ref())
            } else {
                let i = i.parse::<usize>().ok().filter(|i| *i <= 1_000_000)?;
                if v.is_null() {
                    None
                } else {
                    v.as_array()?.get(i)
                }
            }
        } else if v.is_null() {
            None
        } else {
            v.as_object()?.get(part.as_ref())
        };
        v = next.unwrap_or(&NULL);
    }
    Some(v)
}
pub(crate) fn path<'a>(row: &'a Row, k: &str) -> Option<&'a Value> {
    let mut parts = components(k);
    let mut v = row.get(parts.next()?.as_ref())?;
    for part in parts {
        v = if let Some(i) = part.strip_prefix('#') {
            v.as_array()?.get(i.parse::<usize>().ok()?)?
        } else {
            v.as_object()?.get(part.as_ref())?
        };
    }
    Some(v)
}
fn flag(v: bool) -> Value {
    if v {
        1.into()
    } else {
        "".into()
    }
}
pub fn numeric(v: &Value) -> Number {
    let n = v.num();
    if matches!(
        v,
        Value::Number(_) | Value::Compared(_) | Value::ExactKey(_) | Value::Literal(_)
    ) {
        if let Some(i) = n.integral() {
            return Number::Int(i);
        }
    }
    n
}
#[derive(Clone, Copy, PartialEq)]
enum Context {
    Scalar,
    Text,
    Numeric(Operand),
    Arithmetic(Operand),
}

#[derive(Clone, Copy, PartialEq)]
enum Operand {
    Whole,
    Float,
    Fractional,
    FloatingLeft,
}

pub struct Evaluation {
    pub value: Value,
    edit: Option<(String, Value)>,
}

impl Evaluation {
    pub fn change<'a>(&'a self, expr: &'a Expr) -> Option<(&'a str, &'a Value)> {
        expr.dest()
            .map(|key| (key, &self.value))
            .or_else(|| self.edit.as_ref().map(|(key, value)| (key.as_str(), value)))
    }
}

impl Atom {
    fn eval(
        &self,
        read: &mut impl FnMut(&str, bool, Context) -> Option<Value>,
        context: Context,
    ) -> Option<Value> {
        match self {
            Self::Literal(v) => Some(v.clone()),
            Self::Field(k, create) => read(k, *create, context),
            Self::Not(a) => Some(flag(!truth(&a.eval(read, Context::Scalar)?))),
            Self::Regex(a, re, invert) => Some(flag(
                re.is_match(a.eval(read, Context::Text)?.text().as_bytes())
                    .ok()?
                    != *invert,
            )),
            Self::Function(name, args) => {
                let context = match name.as_str() {
                    "abs" | "int" => Context::Arithmetic(Operand::Whole),
                    "defined" => Context::Scalar,
                    _ => Context::Text,
                };
                let v = args[0].eval(read, context)?;
                let second = |arg: &Self, get: &mut _| arg.eval(get, Context::Text);
                let s = v.text();
                Some(match name.as_str() {
                    "length" => {
                        if v.is_null() {
                            Value::Null
                        } else {
                            s.chars().count().into()
                        }
                    }
                    "defined" => flag(!v.is_null()),
                    "uc" | "upper" => s.to_uppercase().into(),
                    "lc" | "lower" => s.to_lowercase().into(),
                    "trim" => s.trim().into(),
                    "abs" if v.is_null() => 0.into(),
                    "abs" => {
                        let magnitude = if v.num().float() < 0. {
                            Number::Int(0).math(numeric(&v), "-")?
                        } else {
                            v.num()
                        };
                        Value::arithmetic_result(magnitude, v.wide_decimal())
                    }
                    "int" => match numeric(&v) {
                        n @ Number::Int(_) => n.into(),
                        // An IV at the signed lower bound remains an IV. An
                        // NV rounded there from below stays floating in Perl.
                        n if !n.float().is_finite() || n.float() <= i64::MIN as f64 => n.into(),
                        n => Number::integer(n.float() as i128).unwrap_or(n).into(),
                    },
                    "contains" | "starts_with" | "ends_with" | "index" => {
                        let t = second(&args[1], read)?.text();
                        match name.as_str() {
                            "contains" => flag(s.contains(&t)),
                            "starts_with" => flag(s.starts_with(&t)),
                            "ends_with" => flag(s.ends_with(&t)),
                            _ => s
                                .find(&t)
                                .map(|i| s[..i].chars().count() as i64)
                                .unwrap_or(-1)
                                .into(),
                        }
                    }
                    "coalesce" => {
                        if v.is_null() {
                            second(&args[1], read)?
                        } else {
                            v
                        }
                    }
                    "replace" => s
                        .replace(
                            &second(&args[1], read)?.text(),
                            &second(&args[2], read)?.text(),
                        )
                        .into(),
                    "substr" => {
                        let len = s.chars().count() as i64;
                        let mut start = args[1]
                            .eval(read, Context::Numeric(Operand::Whole))?
                            .num()
                            .float() as i64;
                        if start < 0 {
                            start += len;
                        }
                        let end = if let Some(n) = args.get(2) {
                            let n = n
                                .eval(read, Context::Numeric(Operand::Whole))?
                                .num()
                                .float() as i64;
                            if n < 0 {
                                len + n
                            } else {
                                start.saturating_add(n)
                            }
                        } else {
                            len
                        };
                        if start > len || end < 0 {
                            return Some(Value::Null);
                        }
                        s.chars()
                            .skip(start.max(0) as usize)
                            .take((end - start.max(0)).max(0) as usize)
                            .collect::<String>()
                            .into()
                    }
                    _ => return None,
                })
            }
            Self::Binary(a, op, b) => {
                let num = matches!(
                    op.as_str(),
                    "+" | "-" | "*" | "/" | "%" | ">" | "<" | ">=" | "<=" | "==" | "!="
                );
                let arithmetic = matches!(op.as_str(), "+" | "-" | "*" | "/" | "%");
                let numeric_context = |kind| {
                    if arithmetic {
                        Context::Arithmetic(kind)
                    } else {
                        Context::Numeric(kind)
                    }
                };
                let context = if num {
                    numeric_context(Operand::Whole)
                } else if matches!(op.as_str(), "&&" | "||") {
                    Context::Scalar
                } else {
                    Context::Text
                };
                // XS decides whether to cache an IV or NV using both
                // operands. Read the left field before its counterpart,
                // but defer changes to its JSON type until both are known.
                let operand = |v: &Value, left: bool| {
                    if !num || op == "%" || (op == "/" && left) {
                        return context;
                    }
                    let floating = v.wide_decimal()
                        || match v {
                            // Whole NVs below 2^53 can acquire an IV without
                            // changing the integer on the other side.
                            Value::Number(Number::Float(f)) => {
                                f.fract() != 0. || f.abs() >= 9_007_199_254_740_992.
                            }
                            Value::String(s) => matches!(Number::coerce(s), Number::Float(_)),
                            Value::Number(Number::Int(i)) => {
                                op == "*" && i.unsigned_abs() >= 1 << 53
                            }
                            _ => false,
                        };
                    if floating {
                        if left {
                            numeric_context(Operand::FloatingLeft)
                        } else {
                            numeric_context(Operand::Fractional)
                        }
                    } else if matches!(v, Value::Number(Number::Float(_)))
                        && !matches!(op.as_str(), "*" | "/")
                    {
                        numeric_context(Operand::Float)
                    } else {
                        context
                    }
                };
                let defer = num
                    && (!*PURE || *crate::value::JSON_XS)
                    && matches!(a.as_ref(), Self::Field(..))
                    && !matches!(b.as_ref(), Self::Literal(_));
                let mut x = a.eval(
                    read,
                    match b.as_ref() {
                        Self::Literal(v) => operand(v, false),
                        _ if defer => Context::Scalar,
                        _ => context,
                    },
                )?;
                if op == "&&" || op == "||" {
                    return if truth(&x) == (op == "||") {
                        Some(x)
                    } else {
                        b.eval(read, Context::Scalar)
                    };
                }
                let y = b.eval(read, operand(&x, true))?;
                if defer
                    && (matches!(x, Value::String(_) | Value::Number(Number::Float(_)))
                        || matches!(x, Value::Number(Number::Int(i)) if i.unsigned_abs() >= 1_000_000_000_000_000))
                {
                    x = a.eval(read, operand(&y, false))?;
                }
                if op == "." {
                    return Some((x.text() + &y.text()).into());
                }
                if arithmetic {
                    let rhs = numeric(&y);
                    // Division is floating point for zero. Integer
                    // normalization would erase the sign of -0.0.
                    let lhs = if op == "/" && x.num().float() == 0. {
                        x.num()
                    } else {
                        numeric(&x)
                    };
                    let result = lhs.math(rhs, op);
                    // Division can use an exact integer shortcut. An
                    // overflowing product, like inexact division, adds
                    // an NV to both source integers.
                    if matches!(op.as_str(), "/" | "*") && matches!(result, Some(Number::Float(_)))
                    {
                        for (atom, value) in [(a.as_ref(), &x), (b.as_ref(), &y)] {
                            if let (Self::Field(k, create), Value::Number(Number::Int(i))) =
                                (atom, value)
                            {
                                if i.unsigned_abs() >= 1_000_000_000_000_000 {
                                    read(k, *create, numeric_context(Operand::FloatingLeft))?;
                                }
                            }
                        }
                    }
                    if result.is_none() {
                        match op.as_str() {
                            "/" => crate::json::operand_error("Illegal division by zero"),
                            "%" => crate::json::operand_error("Illegal modulus zero"),
                            _ => {}
                        }
                    }
                    return Some(Value::arithmetic_result(
                        result?,
                        op != "%" && (x.wide_decimal() || y.wide_decimal()),
                    ));
                }
                // Cpanel::JSON::XS overloads eq/ne for booleans. An
                // empty string or "false" can compare equal to false.
                if !*PURE && matches!(op.as_str(), "eq" | "ne") {
                    if let Value::Bool(b) = x {
                        let s = y.text();
                        let eq = if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) {
                            s.trim_start_matches('0') == if b { "1" } else { "" }
                        } else if b {
                            s == "true"
                        } else {
                            s.is_empty() || s == "false"
                        };
                        return Some(flag(eq == (op == "eq")));
                    }
                    if let Value::Bool(b) = y {
                        return Some(flag((truth(&x) == b) == (op == "eq")));
                    }
                }
                let same_reference = matches!((&**a,&**b),(Self::Field(k,_),Self::Field(j,_)) if k==j)
                    && x.is_container();
                let cmp = if same_reference {
                    Some(Ordering::Equal)
                } else if num {
                    x.num().cmp_numeric(y.num())
                } else {
                    Some(x.text().cmp(&y.text()))
                };
                Some(flag(match op.as_str() {
                    "eq" | "==" => cmp == Some(Ordering::Equal),
                    "ne" | "!=" => cmp != Some(Ordering::Equal),
                    "gt" | ">" => cmp == Some(Ordering::Greater),
                    "lt" | "<" => cmp == Some(Ordering::Less),
                    "ge" | ">=" => cmp.is_some_and(Ordering::is_ge),
                    "le" | "<=" => cmp.is_some_and(Ordering::is_le),
                    _ => return None,
                }))
            }
        }
    }
    fn assigned(
        &self,
        read: &mut impl FnMut(&str, bool, Context) -> Option<Value>,
    ) -> Option<Value> {
        if let Self::Binary(a, op, b) = self {
            if op == "&&" || op == "||" {
                let left = a.assigned(read)?;
                return if truth(&left) == (op == "||") {
                    Some(left)
                } else {
                    b.assigned(read)
                };
            }
        }
        let result = self.eval(read, Context::Scalar)?;
        if self.comparison() {
            // New Cpanel::JSON::XS emits JSON booleans. The older XS
            // encoder uses Perl's 1 and "" dual values. Explicit input
            // booleans never pass through this comparison conversion.
            return Some(if *PURE {
                result.text().into()
            } else if *crate::value::LEGACY_XS {
                flag(truth(&result))
            } else {
                Value::Comparison(truth(&result))
            });
        }
        Some(result)
    }
    fn comparison(&self) -> bool {
        matches!(self, Self::Regex(..) | Self::Not(_))
            || matches!(self, Self::Function(n,_) if n=="defined")
            || matches!(self,Self::Binary(_,op,_) if matches!(op.as_str(),"eq"|"ne"|"lt"|"gt"|"le"|"ge"|"=="|"!="|"<"|">"|"<="|">="))
    }
}
type MissingLeaf = fn(&Row, &str) -> bool;

impl Expr {
    pub fn parse(s: &str, fast: bool) -> Option<Self> {
        Self::parse_mode(s, fast, false)
    }
    pub fn ordered(s: &str) -> Option<Self> {
        Self::parse_mode(s, false, true)
    }
    fn parse_mode(s: &str, fast: bool, line: bool) -> Option<Self> {
        let s = s.trim();
        let s = s.strip_suffix(';').unwrap_or(s).trim_end();
        let mut p = Parser { s, fast, line };
        let mut root = p.expression(0, 0)?;
        let mut dest = None;
        let mut fuzzy_dest = false;
        if p.take("=") {
            if !fast && s.starts_with('(') {
                // Parenthesized lvalues impose list context on the RHS.
                return None;
            }
            let Atom::Field(name, fuzzy) = root else {
                return None;
            };
            if name == "$line" {
                return None;
            }
            fuzzy_dest = fuzzy;
            dest = Some(name);
            // Word-form and/or bind more loosely than assignment. Leave
            // compound statements to Perl rather than assigning their result.
            root = p.expression(if fast { 0 } else { 2 }, 0)?;
        }
        if !p.s.trim().is_empty() {
            return None;
        }
        fn visit(atom: &Atom, keys: &mut Vec<String>) {
            match atom {
                Atom::Field(key, true) => keys.push(key.clone()),
                Atom::Function(_, args) => {
                    for arg in args {
                        visit(arg, keys);
                    }
                }
                Atom::Regex(arg, ..) | Atom::Not(arg) => visit(arg, keys),
                Atom::Binary(x, _, y) => {
                    visit(x, keys);
                    visit(y, keys);
                }
                _ => {}
            }
        }
        let mut keys = vec![];
        if !fast {
            visit(&root, &mut keys);
            if let Some(key) = dest.as_ref().filter(|_| fuzzy_dest) {
                keys.push(key.clone());
            }
            for key in &keys {
                register_nested_key(key);
            }
            keys.sort_unstable();
            keys.dedup();
        }
        Some(Self {
            dest,
            root,
            fast,
            fuzzy_dest,
            resolved: keys.into_iter().map(|k| (k, Default::default())).collect(),
        })
    }
    pub fn dest(&self) -> Option<&str> {
        self.dest.as_deref().map(|name| {
            if self.fuzzy_dest {
                self.resolution(name)
            } else {
                name
            }
        })
    }
    fn result(&self, read: &mut impl FnMut(&str, bool, Context) -> Option<Value>) -> Option<Value> {
        if self.dest.is_some() && !self.fast {
            self.root.assigned(read)
        } else {
            self.root.eval(read, Context::Scalar)
        }
    }
    #[cfg(target_os = "linux")]
    pub(crate) fn direct_keys(&self) -> bool {
        fn eager(atom: &Atom) -> bool {
            match atom {
                Atom::Binary(a, op, b) => {
                    !matches!(op.as_str(), "&&" | "||") && eager(a) && eager(b)
                }
                Atom::Not(a) | Atom::Regex(a, ..) => eager(a),
                Atom::Function(_, args) => args.iter().all(eager),
                Atom::Field(name, _) => key(name),
                Atom::Literal(_) => true,
            }
        }
        eager(&self.root) && self.dest.as_deref().is_none_or(key)
    }

    // Parallel command groups admit only exact resolutions. If the first
    // use could choose another spelling, evaluation returns to the owner.
    #[cfg(target_os = "linux")]
    pub(crate) fn bind_exact(&self) {
        for (name, slot) in &self.resolved {
            slot.get_or_init(|| name.clone());
        }
    }
    #[cfg(target_os = "linux")]
    pub(crate) fn exact(&self, row: &Row) -> bool {
        self.resolved
            .iter()
            .all(|(k, _)| row.contains_key(k) || fuzzy_name(row, k) == *k)
    }
    // A key binds on its first actual read or write. Earlier operands
    // may create fields, and a short-circuited operand may bind on a
    // later record. Once all slots are filled the plan is read-only.
    pub fn bound(&self) -> bool {
        self.resolved.iter().all(|(_, slot)| slot.get().is_some())
    }
    fn resolve_at<'a>(&'a self, row: &Row, key: &'a str) -> &'a str {
        let Some((_, slot)) = self.resolved.iter().find(|(k, _)| k == key) else {
            return key;
        };
        slot.get_or_init(|| {
            let name = fuzzy(row, key);
            bind_chain_key(key, &name);
            name
        })
    }
    fn resolution<'a>(&'a self, k: &'a str) -> &'a str {
        self.resolved
            .iter()
            .find(|(key, _)| key == k)
            .and_then(|(_, slot)| slot.get())
            .map(String::as_str)
            .unwrap_or(k)
    }
    fn bind_target(&self, row: &Row) {
        if let Some(k) = self.dest.as_ref().filter(|_| self.fuzzy_dest) {
            self.resolve_at(row, k);
        }
    }
    // A borrowed record has room for a single changed field. On a
    // second edit or a reread of an edited operand, restart before
    // emitting anything. Binding and path creation still need a Row.
    pub fn evaluate(&self, get: impl Fn(&str) -> Option<Value>) -> Option<Evaluation> {
        if !self.bound() || self.dest().is_some_and(|s| !key(s)) {
            return None;
        }
        let value = self.result(&mut |k, fuzzy, _| {
            let name = if fuzzy { self.resolution(k) } else { k };
            if name == "$line" {
                return Some(0.into());
            }
            if name.contains('/') {
                return None;
            }
            Some(get(name)?.unspelled())
        })?;
        // Reading a field never changes the record, so the one change
        // there can be is the assignment.
        Some(Evaluation { value, edit: None })
    }
    // Perl annotate reads through a tied hash. FETCH returns a copy, so a
    // numeric read must not change the source field's JSON type or spelling.
    // Only an explicit STORE changes the row and is replayed on cache hits.
    pub fn annotation(&self, row: &mut Row, line: u64) -> Option<Value> {
        let value = self.result(&mut |k, create, _| {
            let k = if create { self.resolve_at(row, k) } else { k };
            if k == "$line" {
                return Some(line.into());
            }
            // A read stores nothing, whether the leaf or a parent is missing.
            Some(path(row, k).cloned().unwrap_or_default().unspelled())
        })?;
        self.bind_target(row);
        Some(value)
    }
    pub fn run(&self, row: &mut Row) -> Option<Value> {
        self.run_at(row, 0)
    }
    pub fn run_at(&self, row: &mut Row, line: u64) -> Option<Value> {
        self.run_in(row, line, false, None)
    }
    pub(crate) fn run_tied(&self, row: &mut Row, line: u64, missing: MissingLeaf) -> Option<Value> {
        self.run_in(row, line, false, Some(missing))
    }

    /// Values emitted as aggregate fields keep the comparison's JSON
    /// type. Filters and eval use its scalar truth or text instead.
    pub fn json_result(&self, row: &mut Row) -> Option<Value> {
        self.run_in(row, 0, true, None)
    }

    fn run_in(
        &self,
        row: &mut Row,
        line: u64,
        json: bool,
        tied: Option<MissingLeaf>,
    ) -> Option<Value> {
        let mut read = |k: &str, create: bool, context: Context| {
            let k = if create { self.resolve_at(row, k) } else { k };
            if k == "$line" {
                return Some(line.into());
            }
            if self.fast {
                return Some(path(row, k).cloned().unwrap_or_default());
            }
            if !create && context == Context::Scalar {
                return Some(path(row, k).cloned().unwrap_or_default());
            }
            // Reading a field never changes the record: a field that is
            // not there stays absent, and one that is there keeps its
            // type and spelling. Only an assignment writes. Perl 4.0.25
            // created the field it read and respelled the one it used.
            // A path through a scalar is an error, which Perl reports.
            let found = if create { read(row, k)? } else { path(row, k).unwrap_or(&Value::Null) };
            let mut operand = found.clone().unspelled();
            if tied.is_some() {
                return Some(operand);
            }
            // What follows shapes the operand alone, so that the result
            // of the expression is spelled as Perl spells it.
            let v = &mut operand;
            let context = match context {
                Context::Arithmetic(_) | Context::Numeric(_) if matches!(v, Value::String(_)) => {
                    return Some(v.clone())
                }
                Context::Arithmetic(kind) | Context::Numeric(kind) => kind,
                _ => return Some(v.clone()),
            };
            if context == Operand::Whole {
                if let Value::Number(n @ Number::Float(_)) = v {
                    // These whole NVs still fit into binary64, but %.15g
                    // can conflate distinct microsecond keys. JSON::PP
                    // also uses the integer spelling in JSON itself.
                    if let Some(i) = n.integral().filter(|i| i.abs() >= 1_000_000_000_000_000) {
                        *v = if *PURE && !*crate::value::JSON_XS {
                            Number::Int(i).into()
                        } else {
                            Value::Compared(i)
                        };
                    }
                }
            }
            // A fractional operand adds an NV to a wide IV without
            // changing its exact integer key. Both XS codecs observe it.
            if matches!(context, Operand::Fractional | Operand::FloatingLeft)
                && (!*PURE || *crate::value::JSON_XS)
            {
                v.cache_float();
            }
            if !*PURE {
                match v {
                    Value::String(s) => {
                        let n = Number::coerce(s);
                        let wide_string =
                            matches!(context, Operand::Fractional | Operand::FloatingLeft)
                                && n.float().abs() >= 1e15;
                        if !wide_string && n.float().is_finite() && n.to_string() == *s {
                            *v = if context == Operand::Fractional && n.float().abs() < 1e15 {
                                n.float().into()
                            } else {
                                n.into()
                            }
                        }
                    }
                    // Coercion depends on this operand only. Never let
                    // a previous record change an expression's type.
                    Value::Number(n @ Number::Float(_)) if context == Operand::Whole => {
                        if let Some(i) = n.integral() {
                            *n = if n.float().is_sign_negative() && i == 0 {
                                Number::NegativeZero
                            } else {
                                Number::Int(i)
                            };
                        }
                    }
                    _ => {}
                }
            }
            Some(operand)
        };
        let mut v = if json {
            self.root.assigned(&mut read)?
        } else {
            self.result(&mut read)?
        };
        self.bind_target(row);
        if let Some(name) = self.dest() {
            if !self.fast {
                if let Atom::Field(k, fuzzy) = &self.root {
                    let source = if *fuzzy { self.resolution(k) } else { k };
                    // Perl assignment aliases a reference. Give just the
                    // copied container and its children identities so a
                    // later stage can update either path.
                    if crate::value::is_intermediate() && v.is_container() {
                        v.share_tree(false);
                        *path_mut(row, source)? = v.clone();
                    }
                    if (v.is_container() || (*fuzzy && v.is_null()))
                        && name
                            .strip_prefix(source)
                            .is_some_and(|rest| rest.starts_with('/'))
                    {
                        crate::json::operand_error(
                            "json text or perl structure exceeds maximum nesting level",
                        );
                        return None;
                    }
                }
            }
            *path_mut(row, name)? = v.clone();
        }
        Some(v)
    }
}
pub fn truth(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::PerlRef(_) => v.reference_truth(),
        Value::Bool(b) | Value::Comparison(b) => *b,
        Value::Number(n) => n.float() != 0.,
        Value::Compared(i) | Value::ExactKey(i) => *i != 0,
        Value::Literal(pair) => pair.0.float() != 0.,
        Value::String(s) => !s.is_empty() && s != "0",
        _ => true,
    }
}
pub fn scalar(v: &Value) -> Option<String> {
    Some(v.text())
}

/// The keys a table command was given written out, such as a/b in
/// `-k a/b`. Every other column name comes from the records themselves.
static WRITTEN: std::sync::RwLock<Option<std::collections::HashSet<String>>> =
    std::sync::RwLock::new(None);

/// Record the column names the user wrote as keys.
pub fn write_columns<'a>(names: impl Iterator<Item = &'a str>) {
    if let Ok(mut written) = WRITTEN.write() {
        for name in names {
            written.get_or_insert_default().insert(name.to_owned());
        }
    }
}

fn written(name: &str) -> bool {
    WRITTEN
        .read()
        .is_ok_and(|names| names.as_ref().is_some_and(|names| names.contains(name)))
}

/// The field a table column shows.
///
/// A column the command took from the records, as tocsv does without
/// `-k`, is the field with exactly that name, whatever characters the
/// name has: Perl 4.0.25 read a field named a/b as b inside a and left
/// the cell empty, and showed the field crew under the heading @crew.
/// A key the user wrote out is a key spec, as it is everywhere else, so
/// `-k a/b` is b inside a. Only where the record has nothing there is it
/// the field named a/b.
pub fn column<'a>(row: &'a Row, name: &str) -> Option<&'a Value> {
    // A field named #0 is that field, where the command took the name
    // from the records.
    let special = name.contains('/')
        || name.starts_with('@')
        || (name.starts_with('#')
            && !crate::value::TYPESCRIPT.get().copied().unwrap_or_default());
    if !special {
        return lookup(row, name);
    }
    let typed = written(name);
    let Some(exact) = row.get(name) else {
        // A field named @a is not a search for a field that starts with a.
        return (typed || !name.starts_with('@'))
            .then(|| lookup(row, name))
            .flatten();
    };
    if !typed {
        return Some(exact);
    }
    match lookup(row, name) {
        Some(value) if !value.is_null() => Some(value),
        _ => Some(exact),
    }
}

/// The text of a table cell. An array or a hash is written as JSON:
/// Perl 4.0.25 printed the address of the reference, HASH(0x55d0c8a3).
pub fn cell(v: &Value) -> Option<String> {
    match v.inner() {
        Value::Object(_) | Value::Record(_) | Value::Array(_) => {
            let mut text = Vec::new();
            v.write(&mut text).ok()?;
            String::from_utf8(text).ok()
        }
        _ => scalar(v),
    }
}

/// The text of a cell that shows a value: a number no command changed
/// is shown as the input wrote it, as it is in JSON. A key or a label
/// is `cell`, where equal numbers must read the same.
pub fn shown(v: &Value) -> Option<String> {
    match v.inner() {
        Value::Literal(pair) if !crate::value::TYPESCRIPT.get().copied().unwrap_or_default() => {
            // The token JSON output has for it.
            match &pair.2 {
                Some(input) => Some(input.to_string()),
                None if !pair.1.is_empty() => Some(pair.1.clone()),
                None => scalar(v),
            }
        }
        _ => cell(v),
    }
}

#[test]
fn conservative_parse() {
    for s in [
        "{{a}} == 01",
        "system('id')",
        "{{a}}++",
        "$r->{foo} = 1; print 2",
        "{{x}} = \"$line\"",
        "$r->{foo/bar}",
    ] {
        assert!(Expr::parse(s, false).is_none(), "{s}");
    }
    let mut row = Row::new();
    assert!(!truth(
        &Expr::parse("{{x}} > 0", false)
            .unwrap()
            .run(&mut row)
            .unwrap()
    ));
    // Reading a field the record does not have leaves the record alone.
    assert!(!row.contains_key("x"));
    row.insert("x".into(), 4.into());
    assert_eq!(
        Expr::parse(".a=.x*2", true).unwrap().run(&mut row),
        Some(8.into())
    );
    assert_eq!(row["a"], 8.into());
}

pub fn fuzzy(row: &Row, k: &str) -> String {
    chain_alias(k).unwrap_or_else(|| group_guess(row, k))
}

// Perl keeps successful fuzzy name guesses separate from compiled path
// readers. A prior literal read can fix a snippet lookup, but a key-group
// probe with an explicit @ still performs its own fuzzy name search.
pub fn group_guess(row: &Row, k: &str) -> String {
    if let Some(name) = CHAIN_KEYS.with_borrow(|c| c.as_ref()?.guesses.get(k).cloned()) {
        return name;
    }
    let name = fuzzy_name(row, k);
    bind_guess(k, &name);
    name
}

pub fn bind_guess(k: &str, name: &str) {
    CHAIN_KEYS.with_borrow_mut(|c| {
        if let Some(c) = c {
            c.guesses
                .entry(k.to_owned())
                .or_insert_with(|| name.to_owned());
        }
    });
}

pub fn fuzzy_name(row: &Row, k: &str) -> String {
    let mut output = String::new();
    let mut object = Some(row);
    let mut node = None;
    for part in components(k) {
        let part = part.as_ref();
        if !output.is_empty() {
            output.push('/');
        }
        let mut chosen = part;
        if let Some(map) = object {
            // A field of exactly this name is the match even when its
            // value is null. Perl 4.0.25 tested defined, so {{n}} = 1 on
            // {"n":null,"name":"x"} wrote name.
            if !map.contains_key(part) {
                let lower = part.to_lowercase();
                let matching = map
                    .keys()
                    .rev()
                    .find(|k| k.to_lowercase().starts_with(&lower))
                    .or_else(|| {
                        // The prefix pass is literal. Only the final,
                        // unanchored search interpolates a Perl pattern.
                        if part
                            .chars()
                            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' '))
                        {
                            return map.keys().rev().find(|k| k.to_lowercase().contains(&lower));
                        }
                        let re = pcre2::bytes::RegexBuilder::new()
                            .utf(true)
                            .ucp(true)
                            .caseless(true)
                            .build(part)
                            .ok()?;
                        map.keys()
                            .rev()
                            .find(|k| re.is_match(k.as_bytes()).unwrap_or(false))
                    });
                if let Some(name) = matching {
                    chosen = name
                }
            }
            node = map.get(chosen);
        } else {
            node = node
                .and_then(Value::as_array)
                .and_then(|a| a.get(part.strip_prefix('#')?.parse::<usize>().ok()?));
        }
        object = node.and_then(Value::as_object);
        if chosen.contains('/') {
            output.push_str(&chosen.replace('/', "\\/"));
        } else {
            output.push_str(chosen);
        }
    }
    output
}

// Perl caches the resolved path by key spec, even when a later
// reader in the same process uses a literal instead of a fuzzy key.
// An exact binding also matters when a later fuzzy read would pick
// another field. Keep only command-specified keys in this cache.
#[derive(Default)]
struct ChainKeys {
    selected: std::collections::HashSet<String>,
    probes: std::collections::HashSet<String>,
    readers: std::collections::HashMap<String, String>,
    nested: std::collections::HashMap<String, Vec<String>>,
    guesses: std::collections::HashMap<String, String>,
}
thread_local! {
    static CHAIN_KEYS: std::cell::RefCell<Option<ChainKeys>> = const { std::cell::RefCell::new(None) };
}

pub fn reset_chain_keys() {
    CHAIN_KEYS.with_borrow_mut(|keys| {
        if let Some(keys) = keys {
            keys.readers.clear();
            keys.probes.clear();
            keys.selected.clear();
            keys.guesses.clear();
        }
    });
}

// Perl indexes compiled lookups by joining path components with
// hyphens. A flattened literal "a-b" and "a/b" can therefore share
// a reader. Index only paths present in the program, never arbitrary
// input keys, so the cache stays bounded on changing schemas.
pub fn register_nested_key(spec: &str) {
    // The fuzzy marker is not part of Perl's compiled path key.
    let spec = spec.strip_prefix('@').unwrap_or(spec);
    if spec.contains('/') && !spec.contains(['@', '$', '\\']) {
        CHAIN_KEYS.with_borrow_mut(|keys| {
            if let Some(keys) = keys {
                let paths = keys.nested.entry(spec.replace('/', "-")).or_default();
                if !paths.iter().any(|path| path == spec) {
                    paths.push(spec.to_owned());
                }
            }
        });
    }
}

pub fn flattened_name(name: String) -> String {
    CHAIN_KEYS.with_borrow_mut(|keys| {
        let Some(keys) = keys else { return name };
        // A flattened child of a nested field still contains its parent's
        // slashes (a/b-c). Perl indexes both a/b-c and a/b/c as a-b-c.
        let key = name.contains('/').then(|| name.replace('/', "-"));
        if let Some(specs) = keys.nested.get(key.as_ref().unwrap_or(&name)) {
            for spec in specs {
                if let Some(bound) = keys.readers.get(spec).cloned() {
                    if bound != name {
                        keys.readers.insert(name, bound.clone());
                    }
                    return bound;
                }
            }
            for spec in specs {
                keys.readers.insert(spec.clone(), name.clone());
            }
        }
        keys.readers.get(&name).cloned().unwrap_or(name)
    })
}

pub fn bind_chain_key(key: &str, name: &str) {
    CHAIN_KEYS.with_borrow_mut(|keys| {
        if let Some(keys) = keys {
            if !keys.readers.contains_key(key) {
                keys.readers.insert(key.to_owned(), name.to_owned());
            }
        }
    });
}

pub fn chain_bindings(previous_size: &mut Option<usize>) -> Option<Row> {
    CHAIN_KEYS.with_borrow(|keys| {
        let keys = keys.as_ref()?;
        let size = keys.guesses.len() + keys.readers.len();
        if *previous_size == Some(size) {
            return None;
        }
        *previous_size = Some(size);
        Some(
            keys.guesses
                .iter()
                .chain(&keys.readers)
                .map(|(k, v)| (k.clone(), v.clone().into()))
                .collect(),
        )
    })
}

// has_key_spec uses a separate cache from an ordinary lookup. Once
// a literal group path has been selected, that compiled probe can
// create missing containers in a record passed to a later stage.
pub(crate) fn selection_cached(key: &str, available: bool) -> bool {
    CHAIN_KEYS.with_borrow_mut(|keys| {
        let Some(keys) = keys else { return false };
        if available {
            keys.selected.insert(key.to_owned());
        }
        keys.selected.contains(key)
    })
}

pub fn chain_alias(k: &str) -> Option<String> {
    CHAIN_KEYS.with_borrow(|keys| keys.as_ref()?.readers.get(k).cloned())
}

pub fn lookup<'a>(row: &'a Row, k: &str) -> Option<&'a Value> {
    if let Some(s) = k.strip_prefix('@') {
        return path(row, &fuzzy(row, s));
    }
    CHAIN_KEYS.with_borrow(|keys| {
        let alias = keys.as_ref().and_then(|keys| keys.readers.get(k));
        path(row, alias.map_or(k, String::as_str))
    })
}
