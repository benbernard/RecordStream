//! A table with inferred headings can grow columns until EOF. Index
//! literal names as we see them, without ever reparsing them as KeySpecs.
//! The spool bounds memory independently of the number of input rows.
use super::{cell, decode, Flow, Operation};
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, BufWriter, Seek, Write},
};
use tempfile::{spooled_tempfile, SpooledTempFile};
use unicode_width::UnicodeWidthStr;

pub(crate) struct InferredTable {
    header: bool,
    clear: bool,
    separator: Option<String>,
    columns: HashMap<String, usize>,
    widths: Vec<usize>,
    spool: BufWriter<SpooledTempFile>,
}

impl InferredTable {
    pub(crate) fn parse(opts: &[String]) -> Option<Self> {
        let (mut header, mut clear, mut spreadsheet, mut delim) = (true, false, false, "\t");
        let mut args = opts.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-n" | "--no-header" => header = false,
                "-s" | "--spreadsheet" => spreadsheet = true,
                "-d" | "--delim" => delim = args.next()?,
                "--clear" => clear = true,
                // Tables with explicit key and group expressions use the
                // standard native table parser and key selection logic.
                _ => return None,
            }
        }
        Some(Self {
            header,
            clear,
            separator: spreadsheet.then(|| delim.into()),
            columns: HashMap::new(),
            widths: vec![],
            spool: BufWriter::new(spooled_tempfile(8 * 1024 * 1024)),
        })
    }

    pub(crate) fn push(&mut self, line: Option<&[u8]>) -> Option<Flow> {
        if let Some(line) = line {
            let row = decode(line, true)?;
            let mut cells = vec![String::new(); self.columns.len()];
            for (key, value) in row {
                let i = *self.columns.entry(key).or_insert_with(|| {
                    self.widths.push(0);
                    cells.push(String::new());
                    self.widths.len() - 1
                });
                let text = cell(&value)?;
                self.widths[i] = self.widths[i].max(text.width());
                cells[i] = text;
            }
            if let Err(err) = serde_json::to_writer(&mut self.spool, &cells)
                .map_err(io::Error::from)
                .and_then(|_| self.spool.write_all(b"\n"))
            {
                eprintln!("Cannot cache table row: {err}");
                return Some(Flow::Exit(2));
            }
        }
        Some(Flow::Next)
    }

    pub(crate) fn finish(mut self, out: &mut impl Write) -> io::Result<()> {
        let delim = self.separator.as_deref().unwrap_or("   ");
        let padded = self.separator.is_none();
        if self.header {
            let mut names = vec![""; self.columns.len()];
            for (k, &i) in &self.columns {
                names[i] = k;
                if padded {
                    self.widths[i] = self.widths[i].max(k.width());
                }
            }
            for underline in [false, true].into_iter().take(1 + usize::from(padded)) {
                for (i, name) in names.iter().enumerate() {
                    if i > 0 {
                        out.write_all(delim.as_bytes())?;
                    }
                    let width = self.widths[i];
                    if underline {
                        write!(out, "{:-<width$}", "")?;
                    } else if padded {
                        write!(out, "{name}{:pad$}", "", pad = width - name.width())?;
                    } else {
                        out.write_all(name.as_bytes())?;
                    }
                }
                writeln!(out)?;
            }
        }
        let mut spool = self.spool.into_inner().map_err(|e| e.into_error())?;
        spool.rewind()?;
        let mut last = vec![String::new(); self.widths.len()];
        let mut input = BufReader::new(spool);
        let mut line = Vec::new();
        while input.read_until(b'\n', &mut line)? > 0 {
            let row: Vec<String> = serde_json::from_slice(&line)?;
            for (i, &width) in self.widths.iter().enumerate() {
                if i > 0 {
                    out.write_all(delim.as_bytes())?;
                }
                let mut text = row.get(i).map_or("", String::as_str);
                if self.clear {
                    if text == last[i] {
                        text = "";
                    } else {
                        text.clone_into(&mut last[i]);
                        last[i + 1..].iter_mut().for_each(String::clear);
                    }
                }
                out.write_all(text.as_bytes())?;
                if padded {
                    write!(out, "{:pad$}", "", pad = width.saturating_sub(text.width()))?;
                }
            }
            writeln!(out)?;
            line.clear();
        }
        Ok(())
    }

    // Group and chain sinks receive a buffer for each output batch. A
    // standalone Explorer invocation streams directly to its output file.
    pub(super) fn operation(self) -> Operation {
        let mut table = Some(self);
        Box::new(move |line, out| {
            if line.is_some() {
                table.as_mut()?.push(line)
            } else {
                match table.take()?.finish(out) {
                    Ok(()) => Some(Flow::Next),
                    Err(e) => {
                        eprintln!("Cannot render table: {e}");
                        Some(Flow::Exit(2))
                    }
                }
            }
        })
    }
}
