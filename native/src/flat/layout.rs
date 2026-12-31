//! The names live with the decoder. The slots borrow one line or frame.
//! Operators must own everything they retain before the next input arrives.
use crate::{expr::Expr, value::Value};

pub(super) fn tag(bytes: &[u8]) -> usize {
    let head = bytes.first().copied().unwrap_or_default() as u32;
    let tail = bytes.last().copied().unwrap_or_default() as u32;
    // Mix the length and both ends before selecting six high bits.
    // Repeated prefixes and numbered suffixes are common in wide rows.
    let hash = (head << 16) ^ (tail << 8) ^ bytes.len() as u32;
    (hash.wrapping_mul(2_654_435_761) >> 26) as usize
}

pub struct Layout {
    names: Vec<Box<str>>,
    order: Vec<usize>,
    escaped: bool,
    // 1-based candidate index. A collision can only cause a second
    // lookup, since we compare the entire name before using a slot.
    names_by_tag: [u16; 64],
}

impl Layout {
    pub fn new(names: Vec<Box<str>>) -> Option<Self> {
        let mut order: Vec<_> = (0..names.len()).collect();
        order.sort_unstable_by_key(|&i| &names[i]);
        if order.windows(2).any(|w| names[w[0]] == names[w[1]]) {
            return None;
        }
        // Frame dictionaries can contain decoded names requiring JSON
        // escapes. Names from learned JSON layouts never require this.
        let escaped = names
            .iter()
            .any(|k| k.bytes().any(|b| matches!(b, 0..=31 | b'"' | b'\\')));
        // Both public templates and frame dictionaries are bounded.
        // Leave a larger layout to the owned decoder.
        u16::try_from(names.len()).ok()?;
        let mut names_by_tag = [0; 64];
        for (i, name) in names.iter().enumerate().rev() {
            names_by_tag[tag(name.as_bytes())] = (i + 1) as u16;
        }
        Some(Self {
            names_by_tag,
            names,
            order,
            escaped,
        })
    }

    pub fn index(&self, key: &str) -> Option<usize> {
        let id = self.names_by_tag[tag(key.as_bytes())] as usize;
        if id == 0 {
            return None;
        }
        if self.names[id - 1].as_ref() == key {
            return Some(id - 1);
        }
        self.find(key)
    }

    #[cold]
    fn find(&self, key: &str) -> Option<usize> {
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
    fn canonical(&self) -> Option<&[u8]> {
        None
    }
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

    pub fn eval(&self, expr: &Expr) -> Option<crate::expr::Evaluation> {
        expr.evaluate(|name| self.get(name))
    }

    /// Edits have distinct names in ascending order. Unchanged slots
    /// still borrow the input, including their original number tokens.
    pub fn write_edits<K: AsRef<str>>(
        &self,
        out: &mut Vec<u8>,
        edits: &[(K, Value)],
    ) -> Option<()> {
        if edits.len() <= 1 {
            return self.write(out, edits.first().map(|(k, v)| (k.as_ref(), v)));
        }
        out.push(b'{');
        let start = out.len();
        let mut edits = edits.iter().map(|(k, v)| (k.as_ref(), v)).peekable();
        let emit = |out: &mut Vec<u8>, name: &str| -> Option<()> {
            if out.len() != start {
                out.push(b',');
            }
            if self.layout.escaped {
                serde_json::to_writer(&mut *out, name).ok()?;
                out.push(b':');
            } else {
                write_key(out, name);
            }
            Some(())
        };
        for (i, name) in self.layout.sorted() {
            while let Some((key, v)) = edits.next_if(|(k, _)| *k < name) {
                emit(out, key)?;
                v.write(out).ok()?;
            }
            emit(out, name)?;
            if let Some((_, v)) = edits.next_if(|(k, _)| *k == name) {
                v.write(out).ok()?;
            } else {
                self.slots.write(i, out)?;
            }
        }
        for (key, v) in edits {
            emit(out, key)?;
            v.write(out).ok()?;
        }
        out.extend_from_slice(b"}\n");
        Some(())
    }

    pub fn write(&self, out: &mut Vec<u8>, mut change: Option<(&str, &Value)>) -> Option<()> {
        if change.is_none() {
            if let Some(line) = self.slots.canonical() {
                out.extend_from_slice(line);
                out.push(b'\n');
                return Some(());
            }
        }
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
            if self.layout.escaped {
                serde_json::to_writer(&mut *out, name).ok()?;
                out.push(b':');
            } else {
                write_key(out, name);
            }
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

// These names have been checked for controls, quote and backslash.
pub(super) fn write_key(out: &mut Vec<u8>, key: &str) {
    out.push(b'"');
    out.extend_from_slice(key.as_bytes());
    out.extend_from_slice(b"\":");
}
