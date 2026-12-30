//! The names live with the decoder. The slots borrow one line or frame.
//! Operators must own everything they retain before the next input arrives.
use crate::{
    expr::Expr,
    value::{Number, Value},
};

pub struct Layout {
    names: Vec<Box<str>>,
    order: Vec<usize>,
}

impl Layout {
    pub fn new(names: Vec<Box<str>>) -> Option<Self> {
        let mut order: Vec<_> = (0..names.len()).collect();
        order.sort_unstable_by_key(|&i| &names[i]);
        if order.windows(2).any(|w| names[w[0]] == names[w[1]]) {
            return None;
        }
        Some(Self { names, order })
    }

    pub fn index(&self, key: &str) -> Option<usize> {
        if self.names.len() <= 12 {
            self.names.iter().position(|name| **name == *key)
        } else {
            let pos = self
                .order
                .binary_search_by(|&i| self.names[i].as_ref().cmp(key))
                .ok()?;
            Some(self.order[pos])
        }
    }

    pub fn sorted(&self) -> impl Iterator<Item = (usize, &str)> {
        self.order.iter().map(|&i| (i, self.names[i].as_ref()))
    }
}

// A missing key and a value which needs the full interpreter both cause a
// restart. Neither is a JSON null. No operator runs before input validation.
pub trait Slots {
    fn scalar(&self, index: usize) -> Option<Value>;
    fn write(&self, index: usize, out: &mut Vec<u8>) -> Option<()>;
}

pub struct Record<'a, S> {
    pub layout: &'a Layout,
    pub slots: S,
}

impl<S: Slots> Record<'_, S> {
    #[inline]
    pub fn get(&self, key: &str) -> Option<Value> {
        self.slots.scalar(self.layout.index(key)?)
    }

    pub fn eval(&self, expr: &Expr) -> Option<Value> {
        expr.evaluate(|name| {
            if name.contains('/') {
                return None;
            }
            let v = self.get(name)?;
            // A whole floating operand or a wide IV may acquire a new
            // representation. Leave observable conversions to run_in.
            match v {
                Value::Number(Number::Int(i)) if i.unsigned_abs() < 1_000_000_000_000_000 => (),
                Value::Number(Number::Float(x)) if x.is_finite() && x.fract() != 0. => (),
                Value::Number(_) | Value::Literal(_) => return None,
                _ => (),
            }
            Some(v)
        })
    }

    pub fn write(&self, out: &mut Vec<u8>, mut change: Option<(&str, &Value)>) -> Option<()> {
        out.push(b'{');
        let start = out.len();
        for (i, name) in self.layout.sorted() {
            if let Some((key, value)) = change {
                if key <= name {
                    if out.len() != start {
                        out.push(b',');
                    }
                    serde_json::to_writer(&mut *out, key).ok()?;
                    out.push(b':');
                    value.write(out).ok()?;
                    change = None;
                    if key == name {
                        continue;
                    }
                }
            }
            if out.len() != start {
                out.push(b',');
            }
            write_key(out, name);
            self.slots.write(i, out)?;
        }
        if let Some((key, value)) = change {
            if out.len() != start {
                out.push(b',');
            }
            serde_json::to_writer(&mut *out, key).ok()?;
            out.push(b':');
            value.write(out).ok()?;
        }
        out.extend_from_slice(b"}\n");
        Some(())
    }
}

// Layout names have been checked for controls, quote and backslash.
pub(super) fn write_key(out: &mut Vec<u8>, key: &str) {
    out.push(b'"');
    out.extend_from_slice(key.as_bytes());
    out.extend_from_slice(b"\":");
}
