//! Stable external sort. Sequence numbers break ties across runs, including
//! when -r reverses Perl's final (already stable) sequence.
use crate::expr::{key, scalar, Row};
use rayon::prelude::*;
use std::{
    cmp::Ordering,
    collections::BinaryHeap,
    fs::File,
    io::{self, BufReader, BufWriter, Seek, Write},
};
use tempfile::tempfile;

#[derive(PartialOrd, Ord, PartialEq, Eq)]
enum Key {
    Number(i64),
    Text(String),
}
type Entry = (Key, u64, Vec<u8>);

#[derive(PartialEq, Eq)]
struct Head {
    entry: Entry,
    run: usize,
    reverse: bool,
}
impl Ord for Head {
    fn cmp(&self, other: &Self) -> Ordering {
        let cmp = self.entry.cmp(&other.entry).then(self.run.cmp(&other.run));
        if self.reverse {
            cmp
        } else {
            cmp.reverse()
        }
    }
}
impl PartialOrd for Head {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
const RUN_BYTES: usize = 64 * 1024 * 1024;
const FAN_IN: usize = 32;

pub struct Sort {
    field: String,
    numeric: bool,
    reverse: bool,
    records: Vec<Entry>,
    runs: Vec<File>,
    seq: u64,
    bytes: usize,
    limit: usize,
}

impl Sort {
    pub fn parse(args: &[String]) -> Option<Self> {
        let mut it = args.iter();
        let mut reverse = false;
        let mut spec = None;
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "-r" | "--reverse" => reverse = true,
                "--key" | "-k" if spec.is_none() => spec = Some(it.next()?),
                _ => return None,
            }
        }
        let spec = spec?;
        let (field, kind) = spec.split_once('=').unwrap_or((spec, "lex"));
        if !key(field) {
            return None;
        }
        let numeric = match kind {
            "n" | "num" | "numeric" => true,
            "l" | "lex" | "lexical" => false,
            _ => return None,
        };
        Some(Self {
            field: field.to_owned(),
            numeric,
            reverse,
            records: vec![],
            runs: vec![],
            seq: 0,
            bytes: 0,
            limit: RUN_BYTES,
        })
    }

    pub fn push_line(&mut self, line: &[u8]) -> io::Result<bool> {
        if let Some(flat) = crate::flat::Flat::parse(line) {
            let Some(v) = flat.get(&self.field) else {
                return Ok(false);
            };
            let mut encoded = Vec::with_capacity(line.len() + 1);
            flat.write(&mut encoded, None);
            return self.insert(&v, encoded);
        }
        let Some(row) = crate::json::decode(line, false) else {
            return Ok(false);
        };
        self.push(&row)
    }
    fn push(&mut self, row: &Row) -> io::Result<bool> {
        let Some(v) = row.get(&self.field) else {
            return Ok(false);
        };
        let mut line = sonic_rs::to_vec(row).map_err(io::Error::other)?;
        line.push(10);
        self.insert(v, line)
    }
    fn insert(&mut self, v: &serde_json::Value, line: Vec<u8>) -> io::Result<bool> {
        let k = if self.numeric {
            let Some(n) = v.as_i64() else {
                return Ok(false);
            };
            Key::Number(n)
        } else {
            let Some(s) = scalar(v).filter(|_| !v.is_null()) else {
                return Ok(false);
            };
            self.bytes += s.len();
            Key::Text(s)
        };
        self.bytes += std::mem::size_of::<Entry>() + line.capacity();
        self.records.push((k, self.seq, line));
        self.seq += 1;
        if self.bytes >= self.limit {
            self.spill()?;
        }
        Ok(true)
    }

    fn order(&mut self) {
        let cmp = |a: &Entry, b: &Entry| {
            let ord = a.0.cmp(&b.0).then(a.1.cmp(&b.1));
            if self.reverse {
                ord.reverse()
            } else {
                ord
            }
        };
        if self.records.len() < 16384 {
            self.records.sort_unstable_by(cmp);
        } else {
            self.records.par_sort_unstable_by(cmp);
        }
    }

    fn spill(&mut self) -> io::Result<()> {
        self.order();
        let mut f = BufWriter::with_capacity(128 * 1024, tempfile()?);
        for entry in self.records.drain(..) {
            write_entry(&mut f, &entry)?;
        }
        self.bytes = 0;
        self.runs.push(f.into_inner()?);
        if self.runs.len() == FAN_IN {
            let mut merged = BufWriter::with_capacity(128 * 1024, tempfile()?);
            self.merge(|entry| write_entry(&mut merged, entry))?;
            self.runs.push(merged.into_inner()?);
        }
        Ok(())
    }

    fn merge(&mut self, mut emit: impl FnMut(&Entry) -> io::Result<()>) -> io::Result<()> {
        let mut inputs = vec![];
        let mut heap = BinaryHeap::new();
        // Each run contains distinct (key, sequence) pairs. Comparing the
        // line payload is therefore never necessary.
        let push = |heap: &mut BinaryHeap<_>, entry: Entry, run: usize| {
            heap.push(Head {
                entry,
                run,
                reverse: self.reverse,
            });
        };
        for (i, mut file) in self.runs.drain(..).enumerate() {
            file.rewind()?;
            let mut input = BufReader::with_capacity(128 * 1024, file);
            if let Some(entry) = read_entry(&mut input, self.numeric)? {
                push(&mut heap, entry, i);
            }
            inputs.push(input);
        }
        while let Some(Head { entry, run: i, .. }) = heap.pop() {
            emit(&entry)?;
            if let Some(entry) = read_entry(&mut inputs[i], self.numeric)? {
                push(&mut heap, entry, i);
            }
        }
        Ok(())
    }

    pub fn finish(mut self, out: &mut impl Write) -> io::Result<()> {
        if self.runs.is_empty() {
            self.order();
            for (_, _, line) in self.records {
                out.write_all(&line)?;
            }
            Ok(())
        } else {
            if !self.records.is_empty() {
                self.spill()?;
            }
            self.merge(|e| out.write_all(&e.2))
        }
    }
}

fn write_entry(w: &mut impl Write, (k, seq, line): &Entry) -> io::Result<()> {
    w.write_all(&seq.to_le_bytes())?;
    match k {
        Key::Number(n) => w.write_all(&n.to_le_bytes())?,
        Key::Text(s) => {
            w.write_all(&(s.len() as u64).to_le_bytes())?;
            w.write_all(s.as_bytes())?;
        }
    }
    w.write_all(&(line.len() as u64).to_le_bytes())?;
    w.write_all(line)
}

fn read_entry(r: &mut impl io::BufRead, numeric: bool) -> io::Result<Option<Entry>> {
    if r.fill_buf()?.is_empty() {
        return Ok(None);
    }
    let mut buf = [0; 8];
    r.read_exact(&mut buf)?;
    let seq = u64::from_le_bytes(buf);
    r.read_exact(&mut buf)?;
    let key = if numeric {
        Key::Number(i64::from_le_bytes(buf))
    } else {
        let mut s = vec![0; u64::from_le_bytes(buf) as usize];
        r.read_exact(&mut s)?;
        Key::Text(String::from_utf8(s).map_err(io::Error::other)?)
    };
    r.read_exact(&mut buf)?;
    let mut line = vec![0; u64::from_le_bytes(buf) as usize];
    r.read_exact(&mut line)?;
    Ok(Some((key, seq, line)))
}

#[test]
fn external_matches_memory() {
    for spec in ["x", "x=n"] {
        for reverse in [true, false] {
            let mut args = vec!["-k".into(), spec.into()];
            if reverse {
                args.push("-r".into());
            }
            let run = |limit| {
                let mut sort = Sort::parse(&args).unwrap();
                sort.limit = limit;
                for n in 0..100 {
                    let row = serde_json::json!({"x":n*37%11,"n":n});
                    assert!(sort.push(row.as_object().unwrap()).unwrap());
                }
                let mut bytes = vec![];
                sort.finish(&mut bytes).unwrap();
                bytes
            };
            assert_eq!(run(1), run(RUN_BYTES));
        }
    }
}
