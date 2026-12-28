//! A deliberately small expression language. Unrecognised Perl is never
//! rewritten. Even a recognised expression may require Perl scalar semantics
//! for a particular input, signalled by None.
use serde_json::{Map, Value};

pub type Row = Map<String, Value>;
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
    Length(String),
    Field(String),
    Literal(Value),
}

fn field(s: &str, fast: bool) -> Option<&str> {
    let name = if fast && s.starts_with('.') {
        &s[1..]
    } else if let Some(k) = s.strip_prefix("{{") {
        let name = k.strip_suffix("}}")?;
        if !fast && name.contains('/') {
            if name.split('/').count() > 64 {
                return None;
            }
            let mut fields = name.split('/');
            if key(fields.next()?)
                && fields.all(|part| {
                    key(part)
                        || part.strip_prefix('#').is_some_and(|index| {
                            index.parse::<usize>().is_ok()
                                && index.bytes().all(|b| b.is_ascii_digit())
                        })
                })
            {
                return Some(name);
            }
            return None;
        }
        name
    } else {
        s.strip_prefix("$r->{")?.strip_suffix('}')?
    };
    key(name).then_some(name)
}

impl Atom {
    fn parse(s: &str, fast: bool) -> Option<Self> {
        if !fast && s == "$line" {
            return Some(Self::Field(s.into()));
        }
        if let Some(arg) = s.strip_prefix("length(").and_then(|s| s.strip_suffix(')')) {
            return Some(Self::Length(field(arg.trim(), fast)?.into()));
        }
        if let Some(name) = field(s, fast) {
            return Some(Self::Field(name.into()));
        }
        if let Ok(n) = s.parse::<i64>() {
            // Perl treats 010 as octal.
            if n.to_string() == s {
                return Some(Self::Literal(n.into()));
            }
        }
        let quote = s.chars().next()?;
        if matches!(quote, '\'' | '"') {
            let inner = s.strip_prefix(quote)?.strip_suffix(quote)?;
            if !inner.contains([quote, '\\', '$', '@']) {
                return Some(Self::Literal(inner.into()));
            }
        }
        None
    }

    fn read(&self, get: &impl Fn(&str) -> Option<Value>, fast: bool) -> Option<Value> {
        match self {
            Self::Literal(v) => Some(v.clone()),
            Self::Length(k) => Some(get(k)?.as_str()?.chars().count().into()),
            Self::Field(k) => get(k).or_else(|| fast.then_some(Value::Null)),
        }
    }
}

#[derive(Debug)]
pub struct Expr {
    dest: Option<String>,
    left: Atom,
    binary: Option<(String, Atom)>,
    pub fast: bool,
}

fn split_atom(s: &str, fast: bool) -> Option<(Atom, &str)> {
    let end = if let Some(q @ ('\'' | '"')) = s.chars().next() {
        s[1..].find(q)? + 2
    } else if s.starts_with("$line") {
        5
    } else if s.starts_with("length(") {
        s.find(')')? + 1
    } else if s.starts_with("{{") {
        s.find("}}")? + 2
    } else if s.starts_with("$r->{") {
        s.find('}')? + 1
    } else {
        let skip = usize::from(s.starts_with(['-', '.']));
        skip + s[skip..]
            .chars()
            .take_while(|&c| key_char(c))
            .map(char::len_utf8)
            .sum::<usize>()
    };
    Some((Atom::parse(&s[..end], fast)?, s[end..].trim_start()))
}

impl Expr {
    pub fn parse(s: &str, fast: bool) -> Option<Self> {
        Self::parse_mode(s, fast, false)
    }

    pub fn ordered(s: &str) -> Option<Self> {
        Self::parse_mode(s, false, true)
    }

    fn parse_mode(s: &str, fast: bool, line: bool) -> Option<Self> {
        if !line && (s.contains("$line") || (s.contains("{{") && s.contains('/'))) {
            return None;
        }
        let s = s.trim();
        let s = s.strip_suffix(';').unwrap_or(s).trim_end();
        let (mut left, mut rest) = split_atom(s, fast)?;
        let mut dest = None;
        if rest.starts_with('=') && !rest.starts_with("==") {
            let Atom::Field(name) = left else { return None };
            if name == "$line" {
                return None;
            }
            dest = Some(name);
            (left, rest) = split_atom(rest[1..].trim_start(), fast)?;
        }
        let binary = if rest.is_empty() {
            None
        } else {
            let op = [
                "==", "!=", ">=", "<=", "eq", "ne", ">", "<", "+", "-", "*", "%",
            ]
            .into_iter()
            .find(|op| rest.starts_with(op))?;
            if op == "%" && fast {
                return None;
            }
            let right = Atom::parse(rest[op.len()..].trim_start(), fast)?;
            // A false comparison is a dual-valued scalar in Perl.
            if dest.is_some() && !fast && !matches!(op, "+" | "-" | "*") {
                return None;
            }
            Some((op.to_owned(), right))
        };
        Some(Self {
            dest,
            left,
            binary,
            fast,
        })
    }

    pub fn dest(&self) -> Option<&str> {
        self.dest.as_deref()
    }

    pub fn evaluate(&self, get: impl Fn(&str) -> Option<Value>) -> Option<Value> {
        let mut v = self.left.read(&get, self.fast)?;
        if let Some((op, right)) = &self.binary {
            let r = right.read(&get, self.fast)?;
            let flag = |test: bool| {
                if test {
                    Value::from(1)
                } else {
                    Value::from("")
                }
            };
            v = match op.as_str() {
                "eq" | "ne" => flag((v.as_str()? == r.as_str()?) == (op == "eq")),
                op => {
                    let (x, y) = (v.as_i64()?, r.as_i64()?);
                    match op {
                        "+" => x.checked_add(y)?.into(),
                        "-" => x.checked_sub(y)?.into(),
                        "*" => x.checked_mul(y)?.into(),
                        "%" if y > 0 => x.checked_rem_euclid(y)?.into(),
                        "==" => flag(x == y),
                        "!=" => flag(x != y),
                        "<" => flag(x < y),
                        ">" => flag(x > y),
                        "<=" => flag(x <= y),
                        ">=" => flag(x >= y),
                        _ => return None,
                    }
                }
            };
        }
        Some(v)
    }

    pub fn run(&self, row: &mut Row) -> Option<Value> {
        self.run_at(row, 0)
    }

    pub fn run_at(&self, row: &mut Row, line: u64) -> Option<Value> {
        let v = self.evaluate(|k| {
            if k == "$line" && line > 0 {
                Some(line.into())
            } else {
                let mut path = k.split('/');
                let mut value = row.get(path.next()?)?;
                for part in path {
                    value = if let Some(index) = part.strip_prefix('#') {
                        value.as_array()?.get(index.parse::<usize>().ok()?)?
                    } else {
                        value.as_object()?.get(part)?
                    };
                }
                Some(value.clone())
            }
        })?;
        if let Some(name) = &self.dest {
            let mut path = name.split('/');
            let mut target = row.entry(path.next()?).or_insert(Value::Null);
            for part in path {
                if let Some(index) = part.strip_prefix('#') {
                    if target.is_null() {
                        *target = Value::Array(vec![]);
                    }
                    let array = target.as_array_mut()?;
                    let position = index.parse::<usize>().ok()?;
                    if position == array.len() {
                        array.push(Value::Null);
                    }
                    target = array.get_mut(position)?;
                } else {
                    if target.is_null() {
                        *target = Value::Object(Row::new());
                    }
                    target = target.as_object_mut()?.entry(part).or_insert(Value::Null);
                }
            }
            *target = v.clone();
        }
        Some(v)
    }
}

pub fn truth(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.),
        Value::String(s) => !s.is_empty() && s != "0",
        _ => true,
    }
}

pub fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Null => Some(String::new()),
        Value::Bool(b) => Some(u8::from(*b).to_string()),
        _ => None,
    }
}

#[test]
fn conservative_parse() {
    for s in [
        "{{a}} =~ /x/",
        "{{a}} == 01",
        "system('id')",
        "{{a}}++",
        "$r->{foo} = 1; print 2",
        "{{x}} = \"$line\"",
        "{{x}}==1 || 3",
        "$r->{foo/bar}",
    ] {
        assert!(Expr::parse(s, false).is_none(), "{s}");
    }
    let mut row = Row::new();
    assert!(Expr::parse("{{x}} > 0", false)
        .unwrap()
        .run(&mut row)
        .is_none());
    row.insert("x".into(), 4.into());
    assert_eq!(
        Expr::parse(".a=.x*2", true).unwrap().run(&mut row),
        Some(8.into())
    );
    assert_eq!(row["a"], 8);
}
