//! Each parent bucket owns one independent seen set. An empty SQLite
//! filename selects a private temporary on-disk database deleted on close.
use crate::{
    expr::path,
    value::{Row, Value},
};
use rusqlite::Connection;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    io,
};

pub struct Spec {
    key: String,
    window: bool,
    limit: usize,
}

impl Spec {
    pub fn parse(args: &[&str]) -> Option<Self> {
        let (key, value) = match args {
            [key] => (*key, "memory=100000"),
            [key, value] => (*key, *value),
            _ => return None,
        };
        if key.is_empty() || key.starts_with(['@', '!']) {
            return None;
        }
        let exact = value.strip_prefix("memory=");
        let n = exact.unwrap_or(value);
        if !n.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some(Self {
            key: key.into(),
            window: exact.is_none(),
            limit: n.parse::<u32>().ok().filter(|n| *n <= i32::MAX as u32)? as usize,
        })
    }

    fn key(&self, row: &Row) -> io::Result<Vec<u8>> {
        let mut key = Vec::new();
        match path(row, &self.key) {
            None => (),
            Some(v) if v.is_container() || matches!(v, Value::PerlRef(_)) => {
                return Err(io::Error::other("dedup requires a scalar key"))
            }
            Some(v) => {
                if let Some(n) = v.as_number() {
                    key.push(b'#');
                    key.extend(n.sort_key().to_be_bytes());
                } else {
                    v.write(&mut key)?;
                }
            }
        }
        Ok(key)
    }
}

#[derive(Default)]
pub struct Seen {
    memory: HashSet<Vec<u8>>,
    disk: Option<Connection>,
    queue: VecDeque<Vec<u8>>,
    counts: HashMap<Vec<u8>, usize>,
}

impl Seen {
    pub fn first(&mut self, spec: &Spec, row: &Row) -> io::Result<bool> {
        let key = spec.key(row)?;
        if spec.window {
            let count = self.counts.entry(key.clone()).or_default();
            *count += 1;
            let first = *count == 1;
            self.queue.push_back(key);
            if self.queue.len() > spec.limit {
                let old = self.queue.pop_front().unwrap();
                let count = self.counts.get_mut(&old).unwrap();
                *count -= 1;
                if *count == 0 {
                    self.counts.remove(&old);
                }
            }
            return Ok(first);
        }
        if self.disk.is_none() {
            if self.memory.len() < spec.limit {
                return Ok(self.memory.insert(key));
            }
            if self.memory.contains(&key) {
                return Ok(false);
            }
            let db = Connection::open("").map_err(io::Error::other)?;
            db.execute_batch("CREATE TABLE seen(k BLOB PRIMARY KEY) WITHOUT ROWID; BEGIN")
                .map_err(io::Error::other)?;
            {
                let mut insert = db
                    .prepare("INSERT INTO seen VALUES (?)")
                    .map_err(io::Error::other)?;
                for value in std::mem::take(&mut self.memory) {
                    insert.execute([value]).map_err(io::Error::other)?;
                }
            }
            self.disk = Some(db);
        }
        self.disk
            .as_ref()
            .unwrap()
            .prepare_cached("INSERT OR IGNORE INTO seen VALUES (?)")
            .and_then(|mut stmt| stmt.execute([key]))
            .map(|n| n == 1)
            .map_err(io::Error::other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_keys_ignore_arithmetic_tags() {
        let spec = Spec::parse(&["t"]).unwrap();
        let mut row = Row::default();
        let t = 1_700_000_000_123_456;
        row.insert("t".into(), Value::Number(crate::value::Number::Int(t)));
        let expected = spec.key(&row).unwrap();
        for value in [Value::Compared(t), Value::ExactKey(t)] {
            row.insert("t".into(), value);
            assert_eq!(spec.key(&row).unwrap(), expected);
        }
    }

    #[test]
    fn comparison_keys_are_typed_booleans() {
        let spec = Spec::parse(&["x"]).unwrap();
        let mut row = Row::default();
        for (flag, text) in [(true, "1"), (false, "")] {
            row.insert("x".to_owned(), Value::Comparison(flag));
            let key = spec.key(&row).unwrap();
            row.insert("x".to_owned(), Value::Bool(flag));
            assert_eq!(spec.key(&row).unwrap(), key);
            row.insert("x".to_owned(), Value::from(text));
            assert_ne!(spec.key(&row).unwrap(), key);
        }
    }
}
