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
    io::{self, BufRead, Read, Write},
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

    fn push(&mut self, row: Row) -> io::Result<()> {
        self.connect();
        self.emitted = true;
        if let Some(writer) = &mut self.writer {
            return writer.push(row, self.out);
        }
        write_row(self.out, &row)?;
        self.out.write_all(b"\n")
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
        let filter = matches!(action, Action::Grep(..));
        let apply = |row: &mut Row| -> Option<bool> {
            match action {
                Action::Grep(expr, invert) => Some(truth(&expr.run(row)?) != *invert),
                Action::Xform(expr) => {
                    expr.run(row)?;
                    Some(true)
                }
                Action::Input { .. } => Some(true),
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
        let mut lines = 0;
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
                    .run_buffered(args, dest.out, reader, ready, progress)
                    .map(Some);
            }
            if reader.buffer().is_empty() {
                consumed = 0;
                let block = reader.fill_buf()?;
                if block.is_empty() {
                    break;
                }
                end = memchr::memchr(b'\n', block);
            }
            // The serial reader presents all complete lines together
            // and each line spanning a refill as a separate block.
            let block_start = consumed == 0 || end.is_none();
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
            let mut row = if let Action::Input {
                csv,
                fields,
                delimiter,
                order,
            } = action
            {
                lines += 1;
                if let Some(writer) = &mut dest.writer {
                    if let Some(values) =
                        super::simple_fields(bytes, fields, order, *delimiter, *csv)
                    {
                        if writer.push_fields(fields, order, &values, dest.out)? {
                            dest.emitted = true;
                            continue;
                        }
                    }
                }
                let Some(row) = super::input(bytes, fields, *delimiter, *csv) else {
                    if let Some(writer) = &mut dest.writer {
                        writer.resume_json(dest.out, "stdout=json reason=delimited-input")?;
                    }
                    let opts = &args[..args.len() - usize::from(self.file.is_some())];
                    let op = crate::ordered::parse(opts)
                        .ok_or_else(|| io::Error::other("invalid delimited input"))?;
                    // The current line is either still in the buffer or
                    // spans refills and needs prepending in its entirety.
                    if consumed != 0 {
                        extra.clear();
                    }
                    let status = crate::ordered::resume_from(
                        op,
                        opts,
                        dest.out,
                        io::Cursor::new(extra).chain(reader),
                        "NONE",
                        lines - 1,
                        block_start,
                    )?;
                    dest.flush()?;
                    return Ok(Some(status));
                };
                row
            } else {
                if let Some(record) = cache.parse(bytes, false) {
                    if dest.project(&record, action)? {
                        continue;
                    }
                }
                let Some(row) = json::decode(bytes, false) else {
                    dest.flush()?;
                    return Ok(Some(json::invalid(bytes, false)));
                };
                row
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
