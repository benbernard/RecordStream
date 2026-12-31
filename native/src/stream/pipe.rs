//! Direct record input for a negotiated shell pipeline. The normal reader
//! remains responsible for all unnegotiated streams and CSV recovery.
use super::{Action, Plan};
use crate::{
    expr::truth,
    handoff::{self, Reader, Writer},
    json,
    value::{write_row, Row},
};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    os::fd::AsFd,
};

struct Output<'a, W> {
    out: &'a mut W,
    writer: Option<Writer>,
    attempted: bool,
    emitted: bool,
}
impl<W: Write> Output<'_, W> {
    fn push(&mut self, row: Row) -> io::Result<()> {
        if !self.attempted {
            self.attempted = true;
            self.writer = Writer::open();
        }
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
        if !handoff::enabled() || self.fast || self.typescript {
            return Ok(None);
        }
        #[cfg(feature = "handoff-bench")]
        if let Ok(config) = std::env::var("RECS_BENCH_RING") {
            if config == "auto" {
                return super::collapse::run(args, out);
            }
            return self.shared_bench(&config, out);
        }
        if !matches!(args[0].as_str(), "grep" | "xform" | "fromcsv" | "fromsplit") {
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
                let handoff::Event::Rows(rows) = event else {
                    dest.flush()?;
                    continue;
                };
                for row in rows {
                    let mut row = row?;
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
            drop(source);
            dest.flush()?;
        }
        let source = if let Some(path) = &self.file {
            File::open(path)?
        } else {
            File::from(io::stdin().as_fd().try_clone_to_owned()?)
        };
        let mut lines = 0;
        let mut reader = BufReader::with_capacity(128 * 1024, source);
        if reader.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
            reader.consume(3);
        }
        let mut line = Vec::new();
        loop {
            line.clear();
            if !reader.buffer().ends_with(b"\n") && memchr::memchr(10, reader.buffer()).is_none() {
                dest.flush()?;
            }
            if reader.read_until(10, &mut line)? == 0 {
                break;
            }
            lines += 1;
            let bytes = line.strip_suffix(b"\n").unwrap_or(&line);
            let mut row = if let Action::Input {
                csv,
                fields,
                delimiter,
                order,
            } = action
            {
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
                    dest.flush()?;
                    drop(dest.writer);
                    let opts = &args[..args.len() - usize::from(self.file.is_some())];
                    let op = crate::ordered::parse(opts)
                        .ok_or_else(|| io::Error::other("invalid delimited input"))?;
                    return crate::ordered::resume_from(
                        op,
                        opts,
                        out,
                        io::Cursor::new(line).chain(reader),
                        "NONE",
                        lines - 1,
                    )
                    .map(Some);
                };
                row
            } else {
                let Some(row) = json::decode(bytes.strip_suffix(b"\r").unwrap_or(bytes), false)
                else {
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
