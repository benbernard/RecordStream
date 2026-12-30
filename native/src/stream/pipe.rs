//! Direct record input for a negotiated shell pipeline. The normal reader
//! remains responsible for all unnegotiated streams and CSV recovery.
use super::{Action, Plan, Progress};
use crate::{
    expr::truth,
    handoff::{self, Reader, Writer},
    json,
    value::{write_row, Row},
};
use std::{
    fs::File,
    io::{self, BufRead, Write},
    os::fd::AsFd,
};

struct Output<'a, W> {
    out: &'a mut W,
    writer: Option<Writer>,
    attempted: bool,
    emitted: bool,
    scratch: Vec<u8>,
}
impl<W: Write> Output<'_, W> {
    fn connect(&mut self) {
        if !self.attempted {
            self.attempted = true;
            self.writer = Writer::open();
        }
    }

    fn project<S: handoff::Wire>(
        &mut self,
        row: &crate::flat::layout::Record<'_, S>,
        action: &Action,
    ) -> io::Result<bool> {
        let (Action::Grep(expr, _) | Action::Xform(expr)) = action else {
            return Ok(false);
        };
        let Some(result) = row.eval(expr) else {
            return Ok(false);
        };
        if matches!(action, Action::Grep(_, invert) if truth(&result.value) == *invert) {
            return Ok(true);
        }
        self.connect();
        if let Some(writer) = &mut self.writer {
            if writer.push_record(row, result.change(expr), self.out)? {
                self.emitted = true;
                return Ok(true);
            }
        } else {
            // Last stage or no downstream peer. Use the same canonical
            // emitter as the public JSON reader, including escaped keys.
            self.scratch.clear();
            if row.write(&mut self.scratch, result.change(expr)).is_some() {
                self.out.write_all(&self.scratch)?;
                self.emitted = true;
                return Ok(true);
            }
        }
        Ok(false)
    }

    // Return the byte count of the complete lines sent. A quoted
    // field and everything following it stay with the normal importer.
    fn delimited_prefix(
        &mut self,
        block: &[u8],
        fields: &[String],
        order: &[usize],
        delimiter: u8,
        csv: bool,
    ) -> io::Result<usize> {
        // If a later line needs the stateful scanner, it retries
        // the block and strips a leading BOM. Leave that decision
        // to the ordinary reader before committing any of it.
        if block.starts_with(b"\xef\xbb\xbf") {
            return Ok(0);
        }
        let Some(writer) = &mut self.writer else {
            return Ok(0);
        };
        let mut start = 0;
        for end in memchr::memchr_iter(b'\n', block).chain(std::iter::once(block.len())) {
            if start == block.len() {
                break;
            }
            let bytes = &block[start..end];
            let next = (end + 1).min(block.len());
            if let Some(values) = super::simple_fields(bytes, fields, order, delimiter, csv) {
                if writer.push_fields(fields, order, &values, self.out)? {
                    start = next;
                    continue;
                }
            }
            let Some(row) = super::input(bytes, fields, delimiter, csv) else {
                break;
            };
            writer.push(row, self.out)?;
            start = next;
        }
        Ok(start)
    }

    fn push(&mut self, row: Row) -> io::Result<()> {
        self.connect();
        self.emitted = true;
        if let Some(writer) = &mut self.writer {
            return writer.push(row, self.out);
        }
        write_row(self.out, &row)?;
        self.out.write_all(b"\n")
    }
}

// The delimited reader takes over on an unusual field. A multiline CSV
// field can pause before it produces any bytes. Keep the socket until
// the first public write so a flush during that pause reaches the peer.
// If a row is ready immediately, it shares a write with the prefix.
impl<W: Write> Write for Output<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        if let Some(writer) = &mut self.writer {
            writer.resume_json(self.out, "stdout=json reason=delimited-input")?;
            if writer.can_retire() {
                self.writer = None;
            }
        }
        self.out.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(writer) = &mut self.writer {
            writer.flush(self.out)?;
        }
        self.out.flush()
    }
}

impl Plan {
    pub(crate) fn pipe(&self, args: &[String], out: &mut impl Write) -> io::Result<Option<i32>> {
        if !handoff::enabled()
            || self.fast
            || self.typescript
            || !matches!(
                args[0].as_str(),
                "grep" | "xform" | "eval" | "fromcsv" | "fromsplit"
            )
        {
            return Ok(None);
        }
        let [action] = self.actions.as_slice() else {
            return Ok(None);
        };
        let _source = json::named_input(self.file.is_some());
        let input = matches!(action, Action::Input { .. });
        let mut receiver = if !input && self.file.is_none() {
            Reader::open()
        } else {
            None
        };
        if let Action::Eval(expr) = action {
            // Eval is a scalar sink. Never negotiate a record writer on
            // stdout, even if another native reader follows it.
            if let Some(mut source) = receiver.take() {
                while let Some(event) = source.next() {
                    let handoff::Event::Rows(mut rows) = event else {
                        out.flush()?;
                        continue;
                    };
                    while let Some(frame) = rows.next()? {
                        let value = match frame.record().eval(expr) {
                            Some(v) => Some(v.value),
                            None => expr.run(&mut frame.into_row()),
                        };
                        let Some(v) = value else {
                            out.flush()?;
                            return Ok(Some(json::invalid(b"{}", false)));
                        };
                        writeln!(out, "{}", v.text())?;
                    }
                }
                // Only Event::Flush ends a public write. A private frame
                // can end immediately before the first row on stdin.
                drop(source);
            }
            // The ordinary plan handles an unnegotiated stdin or the
            // JSON suffix after a record exceeds the frame size.
            return Ok(None);
        }
        let writer = if receiver.is_none() {
            if !handoff::ready(self.file.is_some()) {
                return Ok(None);
            }
            let Some(writer) = Writer::open() else {
                return Ok(None);
            };
            Some(writer)
        } else {
            None
        };
        let mut dest = Output {
            out,
            attempted: writer.is_some(),
            writer,
            emitted: false,
            scratch: vec![],
        };
        if let Action::Input {
            csv,
            fields,
            delimiter,
            order,
        } = action
        {
            let status = self.run_with_input(args, &mut dest, |dest, block| {
                dest.delimited_prefix(block, fields, order, *delimiter, *csv)
            })?;
            dest.flush()?;
            return Ok(Some(status));
        }
        let filter = matches!(action, Action::Grep(..));
        let apply = |row: &mut Row| -> Option<bool> {
            match action {
                Action::Grep(expr, invert) => Some(truth(&expr.run(row)?) != *invert),
                Action::Xform(expr) => {
                    expr.run(row)?;
                    Some(true)
                }
                _ => unreachable!(),
            }
        };
        if let Some(mut source) = receiver.take() {
            while let Some(event) = source.next() {
                let handoff::Event::Rows(mut rows) = event else {
                    dest.flush()?;
                    continue;
                };
                while let Some(frame) = rows.next()? {
                    if dest.project(&frame.record(), action)? {
                        continue;
                    }
                    let mut row = frame.into_row();
                    match apply(&mut row) {
                        Some(true) => dest.push(row)?,
                        Some(false) => (),
                        None => {
                            dest.flush()?;
                            return Ok(Some(json::invalid(b"{}", false)));
                        }
                    }
                }
            }
            // Release the socket before waiting for the writer's fallback.
            // As in eval, the suffix can be part of the same public write.
            drop(source);
        }
        let mut source = if let Some(path) = &self.file {
            File::open(path)?
        } else {
            File::from(io::stdin().as_fd().try_clone_to_owned()?)
        };
        let (checked_bom, ranges) = self.file_ranges(&mut source)?;
        let ready = crate::parallel::readiness(&source);
        let mut reader = super::buffered(source);
        if !checked_bom && reader.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
            reader.consume(3);
        }
        let mut extra = Vec::new();
        let mut consumed = 0;
        let mut cache = crate::flat::Cache::default();
        let mut retiring = false;
        let mut seen = 0;
        loop {
            // A complete input line can stay borrowed until this point,
            // even on paths that continued after a successful projection.
            reader.consume(consumed);
            let mut end = memchr::memchr(b'\n', reader.buffer());
            // Like before_line, flush before the next serial read. Even
            // a regular file can feed a consumer that stops after one row.
            if ranges.is_none() && end.is_none() {
                dest.flush()?;
            }
            // Losing the input layout also means rebuilding a dictionary
            // for most output records. Remember the decision while a
            // previous frame waits for a normal flush. The compact reader
            // takes over with the very same buffer, binding and grep status.
            retiring |= cache.backing_off();
            if retiring && dest.writer.as_ref().is_none_or(Writer::can_retire) {
                if let Some(writer) = dest.writer.take() {
                    writer.retire(dest.out)?;
                }
                let progress = Progress {
                    seen,
                    emitted: dest.emitted,
                    positional: ranges.is_some(),
                    ..Progress::default()
                };
                return self
                    .run_buffered(args, dest.out, reader, ready, progress, |_, _| Ok(0))
                    .map(Some);
            }
            if reader.buffer().is_empty() {
                let block = reader.fill_buf()?;
                if block.is_empty() {
                    break;
                }
                end = memchr::memchr(b'\n', block);
            }
            let bytes = if let Some(end) = end {
                consumed = end + 1;
                seen += consumed as u64;
                &reader.buffer()[..end]
            } else {
                consumed = 0;
                extra.clear();
                if reader.read_until(b'\n', &mut extra)? == 0 {
                    break;
                }
                seen += extra.len() as u64;
                extra.strip_suffix(b"\n").unwrap_or(&extra)
            };
            if let Some(record) = cache.parse(bytes, false) {
                if dest.project(&record, action)? {
                    continue;
                }
            }
            let Some(mut row) = json::decode(bytes, false) else {
                dest.flush()?;
                return Ok(Some(json::invalid(bytes, false)));
            };
            match apply(&mut row) {
                Some(true) => dest.push(row)?,
                Some(false) => (),
                None => {
                    dest.flush()?;
                    return Ok(Some(json::invalid(bytes, false)));
                }
            }
        }
        dest.flush()?;
        Ok(Some(i32::from(filter && !dest.emitted)))
    }
}
