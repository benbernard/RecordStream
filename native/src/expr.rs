//! Compile the common Perl subset or the explicit fast language before input.
//! A record's shape or scalar type never changes the selected interpreter.
pub use crate::value::Row;
use crate::value::{Number, Value, PURE};
use regex::{Regex, RegexBuilder};
use std::cmp::Ordering;
use std::sync::LazyLock;

// In older Perl the first non-integral operation changes the constant's
// scalar flags. Later additions can then use an integral NV above 2**53.
static WIDE_ADD: LazyLock<bool> =
    LazyLock::new(|| std::env::var("RECS_PERL_NV_ADD").as_deref() == Ok("wide"));

pub fn key(s: &str) -> bool {
    !s.is_empty() && s.chars().all(key_char)
}
fn key_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || c == '_'
        || (!c.is_ascii() && !c.is_control() && !c.is_whitespace())
}
#[derive(Debug)]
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
    resolved: std::sync::OnceLock<Vec<(String, String)>>,
    root: Atom,
    pub fast: bool,
    // Perl caches floating context on the other operand of a binary
    // operation. Once a constant has acquired it, a subsequent integral NV
    // retains its decimal flag when the source record is serialized.
    float_context: std::sync::atomic::AtomicBool,
}
struct Parser<'a> {
    s: &'a str,
    fast: bool,
    line: bool,
}
fn valid_path(path: &str) -> bool {
    let mut parts = path.split('/');
    key(parts.next().unwrap_or(""))
        && parts.clone().count() < 64
        && parts.all(|p| {
            key(p)
                || p.strip_prefix('#').is_some_and(|n| {
                    n.bytes().all(|c| c.is_ascii_digit())
                        && n.parse::<u32>().is_ok_and(|i| i <= 1_000_000)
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
        if self.line && self.take("$line") {
            return Some(Atom::Field("$line".into(), false));
        }
        if self.take("{{") {
            let name = self.until("}}")?;
            return valid_path(name).then(|| Atom::Field(name.into(), true));
        }
        if self.take("$r->{") {
            let name = self.until("}")?;
            return key(name).then(|| Atom::Field(name.into(), false));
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
            let raw = &orig[..orig.len() - self.s.len()];
            if let Some(n) = raw.parse().ok().and_then(Number::integer) {
                return Some(Atom::Literal(n.into()));
            }
            return Some(Atom::Literal(raw.parse::<f64>().ok()?.into()));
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
                Regex::new(&p).ok()?,
                false,
            ));
        }
        Some(Atom::Function(name.into(), args))
    }
    fn expression(&mut self, min: u8, depth: usize) -> Option<Atom> {
        let mut left = self.atom(depth)?;
        for _ in 0..48 {
            self.trim();
            let Some((op, prec)) = [
                ("||", 1),
                ("&&", 2),
                ("==", 3),
                ("!=", 3),
                ("eq", 3),
                ("ne", 3),
                (">=", 4),
                ("<=", 4),
                (">", 4),
                ("<", 4),
                ("ge", 4),
                ("le", 4),
                ("gt", 4),
                ("lt", 4),
                ("+", 5),
                ("-", 5),
                (".", 5),
                ("*", 6),
                ("/", 6),
                ("%", 6),
                ("=~", 7),
                ("!~", 7),
            ]
            .into_iter()
            .find(|(op, _)| self.s.starts_with(op)) else {
                break;
            };
            if prec < min {
                break;
            }
            self.s = &self.s[op.len()..];
            if matches!(op, "=~" | "!~") {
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
                    && (p.contains("(?")
                        || p.contains("++")
                        || p.contains("*+")
                        || p.contains(r"\<")
                        || p.contains(r"\>")
                        || p.contains("&&")
                        || p.contains("--")
                        || p.contains('@')
                        || p.trim_end_matches('$').contains('$'))
                {
                    return None;
                }
                let mut b = RegexBuilder::new(p);
                while let Some(flag @ ('i' | 's' | 'm')) = self.s.chars().next() {
                    self.s = &self.s[1..];
                    match flag {
                        'i' => b.case_insensitive(true),
                        's' => b.dot_matches_new_line(true),
                        _ => b.multi_line(true),
                    };
                }
                left = Atom::Regex(Box::new(left), b.build().ok()?, op == "!~");
            } else {
                let right = self.expression(prec + 1, depth + 1)?;
                left = Atom::Binary(Box::new(left), op.into(), Box::new(right));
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
pub fn path_mut<'a>(row: &'a mut Row, k: &str) -> Option<&'a mut Value> {
    let mut parts = components(k);
    let mut v = row.entry(parts.next()?.into_owned()).or_default();
    for part in parts {
        if let Some(i) = part.strip_prefix('#') {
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
fn path<'a>(row: &'a Row, k: &str) -> Option<&'a Value> {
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
fn numeric(v: &Value) -> Number {
    let n = v.num();
    if matches!(v, Value::Number(_)) {
        if let Some(i) = n.integral() {
            return Number::Int(i);
        }
    }
    n
}
impl Atom {
    fn eval(
        &self,
        read: &mut impl FnMut(&str, bool, bool) -> Option<Value>,
        numeric_context: bool,
    ) -> Option<Value> {
        match self {
            Self::Literal(v) => Some(v.clone()),
            Self::Field(k, create) => read(k, *create, numeric_context),
            Self::Not(a) => Some(flag(!truth(&a.eval(read, false)?))),
            Self::Regex(a, re, invert) => {
                Some(flag(re.is_match(&a.eval(read, false)?.text()) != *invert))
            }
            Self::Function(name, args) => {
                let v = args[0].eval(read, matches!(name.as_str(), "abs" | "int"))?;
                let second = |arg: &Self, get: &mut _| arg.eval(get, false);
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
                    "abs" => {
                        if v.num().float() < 0. {
                            Number::Int(0).math(numeric(&v), "-")?.into()
                        } else {
                            v.num().into()
                        }
                    }
                    "int" => Number::integer(v.num().float() as i128)
                        .unwrap_or(v.num())
                        .into(),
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
                        let mut start = second(&args[1], read)?.num().float() as i64;
                        if start < 0 {
                            start += len;
                        }
                        let end = if let Some(n) = args.get(2) {
                            let n = n.eval(read, false)?.num().float() as i64;
                            if n < 0 {
                                len + n
                            } else {
                                start.saturating_add(n)
                            }
                        } else {
                            len
                        };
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
                let x = a.eval(read, num)?;
                if op == "&&" || op == "||" {
                    return if truth(&x) == (op == "||") {
                        Some(x)
                    } else {
                        b.eval(read, false)
                    };
                }
                let y = b.eval(read, num)?;
                if op == "." {
                    return Some((x.text() + &y.text()).into());
                }
                if matches!(op.as_str(), "+" | "-" | "*" | "/" | "%") {
                    return Some(numeric(&x).math(numeric(&y), op)?.into());
                }
                let same_reference = matches!((&**a,&**b),(Self::Field(k,_),Self::Field(j,_)) if k==j)
                    && matches!(x, Value::Array(_) | Value::Object(_));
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
    fn comparison(&self) -> bool {
        matches!(self, Self::Regex(..) | Self::Not(_))
            || matches!(self,Self::Binary(_,op,_) if matches!(op.as_str(),"eq"|"ne"|"lt"|"gt"|"le"|"ge"|"=="|"!="|"<"|">"|"<="|">="))
    }
}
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
            let Atom::Field(name, fuzzy) = root else {
                return None;
            };
            if name == "$line" {
                return None;
            }
            fuzzy_dest = fuzzy;
            dest = Some(name);
            root = p.expression(0, 0)?;
        }
        if !p.s.trim().is_empty() {
            return None;
        }
        Some(Self {
            dest,
            root,
            fast,
            fuzzy_dest,
            resolved: Default::default(),
            float_context: Default::default(),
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
    fn stored(&self, v: &Value) -> Value {
        if self.root.comparison() && !self.fast {
            if *PURE {
                v.text().into()
            } else {
                truth(v).into()
            }
        } else {
            v.clone()
        }
    }
    // Like the Perl KeySpec registry, bind abbreviations to the first
    // record. Resolve before entering parallel processing.
    pub fn bind(&self, row: &Row) {
        self.resolved.get_or_init(|| {
            let mut mappings = Vec::new();
            if self.fast {
                return mappings;
            }
            let mut resolve = |k: &str| {
                let resolved = fuzzy(row, k);
                if resolved != k {
                    mappings.push((k.to_owned(), resolved))
                }
            };
            fn visit(a: &Atom, resolve: &mut impl FnMut(&str)) {
                match a {
                    Atom::Field(k, true) => resolve(k),
                    Atom::Function(_, args) => {
                        for arg in args {
                            visit(arg, resolve)
                        }
                    }
                    Atom::Regex(arg, ..) | Atom::Not(arg) => visit(arg, resolve),
                    Atom::Binary(x, _, y) => {
                        visit(x, resolve);
                        visit(y, resolve)
                    }
                    _ => {}
                }
            }
            visit(&self.root, &mut resolve);
            if let Some(k) = self.dest.as_ref().filter(|_| self.fuzzy_dest) {
                resolve(k);
            }
            mappings
        });
    }
    fn resolution<'a>(&'a self, k: &'a str) -> &'a str {
        self.resolved
            .get()
            .and_then(|m| m.iter().find(|(a, _)| a == k))
            .map(|(_, v)| v.as_str())
            .unwrap_or(k)
    }
    pub fn evaluate(&self, get: impl Fn(&str) -> Option<Value>) -> Option<Value> {
        if self.dest().is_some_and(|s| s.contains('/')) {
            return None;
        }
        let v = self.root.eval(
            &mut |k, fuzzy, numeric| {
                let v = get(if fuzzy { self.resolution(k) } else { k })?;
                if numeric && !self.fast && v.as_str().is_some() && !*PURE {
                    return None;
                }
                Some(v)
            },
            false,
        )?;
        if self.dest.is_some() {
            Some(self.stored(&v))
        } else {
            Some(v)
        }
    }
    pub fn run(&self, row: &mut Row) -> Option<Value> {
        self.run_at(row, 0)
    }
    pub fn floating_pending(&self) -> bool {
        !self.fast
            && (!*PURE || *WIDE_ADD)
            && matches!(&self.root,Atom::Binary(a,op,b)
           if matches!((&**a,&**b),(Atom::Field(..),Atom::Literal(Value::Number(Number::Int(_))))) &&
           matches!(op.as_str(), "+"|"-"|"*"|">"|"<"|">="|"<="|"=="|"!="))
            && !self
                .float_context
                .load(std::sync::atomic::Ordering::Relaxed)
    }
    pub fn run_at(&self, row: &mut Row, line: u64) -> Option<Value> {
        self.bind(row);
        let pending = self.floating_pending();
        let v = self.root.eval(
            &mut |k, create, num| {
                let k = if create { self.resolution(k) } else { k };
                if k == "$line" {
                    return Some(line.into());
                }
                if self.fast {
                    return Some(path(row, k).cloned().unwrap_or_default());
                }
                if !create && !num {
                    return Some(path(row, k).cloned().unwrap_or_default());
                }
                if !create && path(row, k).is_none() {
                    return Some(Value::Null);
                }
                let v = path_mut(row, k)?;
                if num && (!*PURE || *WIDE_ADD) {
                    if pending
                        && matches!(v.num(), Number::Float(_))
                        && (v.num().integral().is_none() || !matches!(v, Value::Number(_)))
                    {
                        self.float_context
                            .store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    if !pending && *WIDE_ADD && !self.fast
                        && matches!(&self.root,Atom::Binary(_,op,rhs) if matches!(op.as_str(),"+"|"-") && matches!(**rhs,Atom::Literal(Value::Number(Number::Int(_)))))
                    {
                        if let Value::Number(Number::Float(x))=v {
                            if x.abs()>9_007_199_254_740_992. && (-4_611_686_018_427_387_904.0..4_611_686_018_427_387_904.0).contains(&*x) {
                                return Some(Value::Number(Number::Int(*x as i128)));
                            }
                        }
                    }
                    if *PURE {return Some(v.clone());}
                    match v {
                        Value::String(s) => {
                            let n = Number::coerce(s);
                            if n.float().is_finite() && n.to_string() == *s {
                                *v = n.into()
                            }
                        }
                        // Multiplication checks the high half of a 64-bit
                        // integer before its fast multiply. Division always
                        // inspects the integer representation. XS prints an
                        // exponent beyond the 15-digit decimal threshold.
                        Value::Number(n @ Number::Float(_)) if n.float().abs()<1e15 && (pending||
                           matches!(&self.root,Atom::Binary(_,op,_) if op=="/" || (op=="*" && n.float().abs()>=2147483648.))) => {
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
                Some(v.clone())
            },
            false,
        )?;
        if !self.fast
            && (!*PURE || *crate::value::JSON_XS)
            && matches!(v, Value::Number(Number::Float(_)))
        {
            if let Atom::Binary(a, op, b) = &self.root {
                if matches!(op.as_str(), "+" | "-" | "*")
                    && matches!(&**b, Atom::Literal(Value::Number(Number::Int(_))))
                {
                    if let Atom::Field(k, create) = &**a {
                        let name = if *create { self.resolution(k) } else { k };
                        if let Some(Value::Number(Number::Int(i))) = path(row, name) {
                            let n = *i as f64;
                            self.float_context
                                .store(true, std::sync::atomic::Ordering::Relaxed);
                            *path_mut(row, name)? = n.into();
                        }
                    }
                }
            }
        }
        if let Some(name) = self.dest() {
            *path_mut(row, name)? = self.stored(&v);
        }
        Some(v)
    }
}
pub fn truth(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.float() != 0.,
        Value::String(s) => !s.is_empty() && s != "0",
        _ => true,
    }
}
pub fn scalar(v: &Value) -> Option<String> {
    Some(v.text())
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
    assert_eq!(row["x"], Value::Null);
    row.insert("x".into(), 4.into());
    assert_eq!(
        Expr::parse(".a=.x*2", true).unwrap().run(&mut row),
        Some(8.into())
    );
    assert_eq!(row["a"], 8.into());
}

pub fn fuzzy(row: &Row, k: &str) -> String {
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
            if !map.get(part).is_some_and(|v| !v.is_null()) {
                let lower = part.to_lowercase();
                let matching = map
                    .keys()
                    .rev()
                    .find(|k| k.to_lowercase().starts_with(&lower))
                    .or_else(|| map.keys().rev().find(|k| k.to_lowercase().contains(&lower)));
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

pub fn lookup<'a>(row: &'a Row, k: &str) -> Option<&'a Value> {
    if let Some(s) = k.strip_prefix('@') {
        return path(row, &fuzzy(row, s));
    }
    path(row, k)
}
