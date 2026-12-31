//! In-process chain stages share an ordered stream of records. A clumper
//! creates separate operator state for each multiplex key. Its snippet VM is
//! shared, with independent user variables and context windows per clump.
use crate::{
    bulk::Bulk,
    expr::lookup,
    json::decode,
    ordered::{self, Flow, Operation},
    snippets::{ChainPerl, Runner, SharedInput},
    value::{write_row, Row, Value},
};
use std::{
    cell::{Cell, RefCell},
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, Write},
    process::{Command, Stdio},
    rc::Rc,
};
use tempfile::{spooled_tempfile, SpooledTempFile};
const SPOOL: usize = 4 * 1024 * 1024;
fn invalid() -> io::Error {
    io::Error::other("invalid pipeline stage or record")
}
fn normal(args: &[String]) -> Option<Vec<String>> {
    let mut cmd = args.to_vec();
    let name = cmd
        .first()?
        .strip_prefix("recs-")
        .unwrap_or(&cmd[0])
        .to_owned();
    cmd[0] = name;
    // Perl runs the same Getopt parser for standalone commands, each
    // chain stage and each multiplex child. Normalize after removing
    // the recs- prefix, before validating or extracting input files.
    if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
        crate::arguments::normalize(&mut cmd);
    }
    Some(cmd)
}
type Filename = Rc<RefCell<String>>;

enum Source {
    Archive(crate::fromarchive::Source),
    Array(crate::array::Import),
    Database(Box<crate::database::Database>),
    Xml(Box<crate::xml::Xml>),
    Mongo(Box<crate::mongo::Query>),
}
// Renderers and database writers consume a complete input stream.
// The spool uses the same memory limit as other buffered chain stages.
type Sink = Box<dyn FnOnce(BufReader<SpooledTempFile>, &mut SpooledTempFile) -> io::Result<i32>>;
pub enum Stage {
    Sink(Sink, SpooledTempFile, bool),
    Annotated {
        op: Box<Stage>,
        source: Filename,
        key: String,
        stdin_label: &'static str,
    },
    Ordered(Operation),
    AsofJoin(Operation),
    Substream(Operation, ordered::AfterPush),
    Bulk(Box<Bulk>),
    Deferred(Box<Bulk>, SpooledTempFile),
    Script(Box<Runner>),
    Program(Vec<String>, File, Option<(Filename, Vec<String>)>),
}
impl Stage {
    pub(crate) fn parse(args: &[String]) -> Option<Self> {
        Self::try_parse(args, false).ok().flatten()
    }
    fn try_parse(args: &[String], connected: bool) -> io::Result<Option<Self>> {
        if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
            let sink: Option<Sink> = match args[0].as_str() {
                "todb" => crate::database::Database::parse(args, false).map(|mut db| {
                    if connected {
                        db.use_chain_input();
                    }
                    Box::new(move |input, out: &mut SpooledTempFile| db.run_with(false, input, out))
                        as Sink
                }),
                "tognuplot" | "togdgraph" => {
                    crate::graph::Graph::parse(&args[0], &args[1..]).map(|g| {
                        Box::new(move |input, out: &mut SpooledTempFile| g.run_with(input, out))
                            as Sink
                    })
                }
                _ => None,
            };
            if let Some(op) = sink {
                return Ok(Some(Self::Sink(
                    op,
                    spooled_tempfile(SPOOL),
                    connected && args[0] == "todb",
                )));
            }
        }
        crate::arguments::register_group_paths(args);
        if let Some(mut op) = ordered::stage(args) {
            // A Perl xform can replace its record with a bare hash.
            // KeySpec methods require a blessed record, even if all the
            // expected fields happen to be present in that hash.
            let methods = match args[0].as_str() {
                "topn" | "flatten" | "decollate" => args.iter().any(|arg| {
                    matches!(
                        arg.as_str(),
                        "-k" | "--key" | "-f" | "--field" | "-d" | "--deaggregator" | "--deep"
                    ) || arg.starts_with('-') && arg[1..].parse::<u32>().is_ok()
                }),
                "join" | "normalizetime" | "stream2table" | "delta" | "toptable" | "annotate" => {
                    true
                }
                _ => false,
            };
            if connected && methods {
                return Ok(Some(Self::Ordered(Box::new(move |line, out| {
                    if line.is_some_and(crate::json::unblessed) {
                        eprintln!("Can't call method on unblessed reference");
                        return Some(Flow::Exit(255));
                    }
                    op(line, out)
                }))));
            }
            return Ok(Some(if args[0] == "asofjoin" {
                Self::AsofJoin(op)
            } else {
                Self::Ordered(op)
            }));
        }
        if let Some(b) = Bulk::parse(args) {
            return Ok(Some(Self::Bulk(Box::new(b))));
        }
        if matches!(
            args[0].as_str(),
            "xform" | "grep" | "eval" | "annotate" | "assert" | "generate"
        ) {
            return Ok(Runner::for_stage(args)?.map(Box::new).map(Self::Script));
        }
        Ok(None)
    }
    pub(crate) fn feed(&mut self, line: &[u8], out: &mut Vec<u8>) -> io::Result<Flow> {
        match self {
            Self::Annotated {
                op,
                source,
                key,
                stdin_label,
            } => {
                let mut buf = Vec::new();
                let flow = crate::value::intermediate(true, || op.feed(line, &mut buf));
                crate::json::internal_input(true, || {
                    let name = source.borrow();
                    let label = if *name == "-" { *stdin_label } else { &name };
                    crate::files::Output::new(out, Some(key.clone()), label).write_all(&buf)
                })?;
                return flow;
            }
            Self::Ordered(op) | Self::AsofJoin(op) | Self::Substream(op, _) => {
                let failed = || crate::status_error(crate::json::invalid(line, false));
                return match op(Some(line), &mut ordered::Port::bytes(out)).ok_or_else(failed)? {
                    Flow::Exit(n) if n != 0 => Err(crate::status_error(n)),
                    flow => Ok(flow),
                };
            }
            Self::Bulk(b) => b.push(line, out),
            Self::Deferred(_, input) | Self::Sink(_, input, _) => {
                input.write_all(line)?;
                writeln!(input)
            }
            Self::Script(r) => r.push_frame(
                decode(line, false)
                    .ok_or_else(|| crate::status_error(crate::json::invalid(line, false)))?,
                crate::json::frame_id(line),
                out,
            ),
            Self::Program(_, f, _) => {
                f.write_all(line)?;
                writeln!(f)
            }
        }?;
        Ok(Flow::Next)
    }
    pub(crate) fn close(self, out: &mut SpooledTempFile) -> io::Result<i32> {
        let validate_tail = matches!(self, Self::AsofJoin(_));
        let mut status = 0;
        let mut buf = vec![];
        match self {
            Self::Annotated {
                op,
                source,
                key,
                stdin_label,
            } => {
                // A sort or aggregate emits after EOF. Annotate its output
                // with the last successful read, not each row's origin.
                let mut spool = spooled_tempfile(SPOOL);
                let code = crate::value::intermediate(true, || op.close(&mut spool))?;
                spool.rewind()?;
                let name = source.borrow();
                let label = if *name == "-" { stdin_label } else { &name };
                let mut sink = crate::files::Output::new(out, Some(key), label);
                crate::json::internal_input(true, || io::copy(&mut spool, &mut sink))?;
                return Ok(code);
            }
            Self::Ordered(mut op) | Self::AsofJoin(mut op) | Self::Substream(mut op, _) => {
                if let Flow::Exit(code) =
                    op(None, &mut ordered::Port::bytes(&mut buf)).ok_or_else(invalid)?
                {
                    // An unused observation tail is still input. A bad
                    // tail is a data error, unlike grep finding no matches.
                    if validate_tail && code != 0 {
                        return Err(crate::status_error(code));
                    }
                    status = code;
                }
            }
            Self::Bulk(b) => return b.finish(out).map(|()| 0),
            Self::Sink(run, mut input, typed) => {
                input.rewind()?;
                return crate::json::internal_input(typed, || run(BufReader::new(input), out));
            }
            Self::Deferred(mut b, mut input) => {
                input.rewind()?;
                let mut reader = BufReader::new(input);
                let mut line = Vec::new();
                while reader.read_until(b'\n', &mut line)? != 0 {
                    line.pop();
                    crate::json::internal_input(true, || {
                        if crate::snippets::has_revisions() && line.contains(&b'\t') {
                            let mut row = decode(&line, false).ok_or_else(invalid)?;
                            crate::snippets::refresh_row(&mut row, crate::json::row_id(&line));
                            b.push_tagged(&row, crate::json::frame_id(&line), &mut buf)
                        } else {
                            b.push(&line, &mut buf)
                        }
                    })?;
                    line.clear();
                }
                return b.finish(out).map(|()| 0);
            }
            Self::Script(mut r) => {
                r.finish(&mut buf)?;
                status = r.exit_code();
            }
            Self::Program(cmd, mut f, _) => {
                f.rewind()?;
                let result = Command::new(&cmd[0])
                    .args(&cmd[1..])
                    .stdin(f.try_clone()?)
                    .stdout(Stdio::piped())
                    .spawn();
                let mut child = match result {
                    Ok(child) => child,
                    Err(e)
                        if !crate::value::TYPESCRIPT.get().copied().unwrap_or_default()
                            && matches!(
                                e.kind(),
                                io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                            ) =>
                    {
                        // Perl's forked reader went on to pass the
                        // records through. A stage that did not run has
                        // not filtered them, so the chain ends here.
                        eprintln!("recs chain: cannot run {}: {e}", cmd[0]);
                        return Err(crate::status_error(1));
                    }
                    Err(e) => return Err(e),
                };
                io::copy(&mut child.stdout.take().unwrap(), out)?;
                // A shell filter can signal no matches with status 1. Its
                // output is still valid and the remaining stages must close.
                child.wait()?;
            }
        }
        out.write_all(&buf)?;
        Ok(status)
    }
}
pub enum Destination {
    Key(String),
    Template(String),
}
// An automatic group can run a record-producing child directly. Each
// bucket keeps its own parser, sort keys and accumulator state.
pub(crate) enum RowChild {
    Ordered(Operation),
    Sort(crate::sort::Sort, Vec<Row>),
}
impl RowChild {
    fn parse(args: &[String]) -> Option<Self> {
        match args[0].as_str() {
            "sort" => Some(Self::Sort(
                crate::sort::Sort::parse(&args[1..])?,
                Vec::new(),
            )),
            "grep" | "xform" | "topn" | "flatten" | "normalizetime" | "decollate"
            | "stream2table" => Some(Self::Ordered(ordered::parse(args)?)),
            _ => None,
        }
    }
    fn step(&mut self, row: Option<&Row>, rows: &mut Vec<Row>) -> io::Result<()> {
        match self {
            Self::Ordered(op) => {
                let mut bytes = vec![];
                let mut port = ordered::Port {
                    bytes: &mut bytes,
                    input: row.cloned(),
                    rows: Some(rows),
                };
                let flow = op(row.map(|_| &b""[..]), &mut port).ok_or_else(invalid)?;
                if port.input.is_some() || !bytes.is_empty() {
                    return Err(invalid());
                }
                if let Flow::Exit(code) = flow {
                    if code != 0 && row.is_some() {
                        return Err(crate::status_error(code));
                    }
                }
            }
            Self::Sort(sort, items) => {
                if let Some(r) = row {
                    items.push(r.clone());
                } else {
                    sort.order_rows(items)?;
                    rows.append(items);
                }
            }
        }
        Ok(())
    }
}

pub struct Factory {
    bindings: crate::groups::Bindings,
    args: Vec<String>,
    line_key: Option<String>,
    filename: Option<String>,
    record_output: bool,
    destination: Option<Destination>,
    initialized: RefCell<std::collections::HashSet<String>>,
    output: RefCell<linked_hash_map::LinkedHashMap<String, io::BufWriter<File>>>,
    first: RefCell<Option<Stage>>,
    scope: Cell<u64>,
    perl: Option<ChainPerl>,
}
impl Factory {
    pub fn new(
        args: &[String],
        line_key: Option<String>,
        filename: Option<String>,
        destination: Option<Destination>,
    ) -> Option<Self> {
        let args = normal(args)?;
        let stage = Stage::parse(&args)?;
        let record_output = !matches!(
            args[0].as_str(),
            "eval" | "totable" | "tocsv" | "tohtml" | "toprettyprint" | "tojsonarray"
        ) && (args[0] != "toptable"
            || args.iter().any(|s| s == "--records" || s == "--recs"));
        Some(Self {
            bindings: Default::default(),
            args,
            line_key,
            filename,
            record_output,
            destination,
            initialized: Default::default(),
            output: Default::default(),
            first: RefCell::new(Some(stage)),
            scope: Cell::new(0),
            perl: ChainPerl::current(),
        })
    }
    pub(crate) fn row_child(&self) -> Option<RowChild> {
        if self.line_key.is_some() || self.destination.is_some() || !self.record_output {
            return None;
        }
        RowChild::parse(&self.args)
    }
    pub(crate) fn row_step(
        &self,
        state: &mut Option<Box<RowChild>>,
        row: Option<&Row>,
        keys: &Row,
        output: &RefCell<Vec<Row>>,
    ) -> io::Result<()> {
        if state.is_none() {
            *state = Some(Box::new(self.row_child().ok_or_else(invalid)?));
        }
        let mut rows = output.borrow_mut();
        let start = rows.len();
        self.bindings
            .with(|| state.as_mut().unwrap().step(row, &mut rows))?;
        for record in &mut rows[start..] {
            record.extend(keys.clone());
            if let Some(k) = &self.filename {
                *crate::expr::path_mut(record, k).ok_or_else(invalid)? = "-".into();
            }
        }
        Ok(())
    }

    pub fn stage(&self) -> io::Result<Stage> {
        let mut first = self.first.borrow_mut();
        if let Some(Stage::Script(template)) = first.as_ref() {
            let id = self.scope.get() + 1;
            self.scope.set(id);
            return Ok(Stage::Script(Box::new(template.scoped(id)?)));
        }
        let stage = first
            .take()
            .or_else(|| ChainPerl::within(self.perl.clone(), || Stage::parse(&self.args)))
            .ok_or_else(invalid)?;
        Ok(match stage {
            Stage::Bulk(b)
                if self.perl.is_some() && matches!(self.args[0].as_str(), "sort" | "totable") =>
            {
                Stage::Deferred(b, spooled_tempfile(SPOOL))
            }
            other => other,
        })
    }
    fn forward(&self, data: &[u8], keys: &Row, out: &mut impl Write) -> io::Result<()> {
        let target = match &self.destination {
            None => None,
            Some(Destination::Key(key)) => {
                lookup(keys, key).filter(|v| !v.is_null()).map(Value::text)
            }
            Some(Destination::Template(template)) => {
                let mut path = template.clone();
                for (key, value) in keys {
                    path = path.replace(&format!("{{{{{key}}}}}"), &value.text());
                }
                Some(path)
            }
        };
        let Some(name) = target.filter(|n| !n.is_empty()) else {
            return self.write_records(data, keys, out);
        };
        let mut files = self.output.borrow_mut();
        if !files.contains_key(&name) {
            if files.len() >= 32 {
                files.pop_front().unwrap().1.flush()?;
            }
            let first = self.initialized.borrow_mut().insert(name.clone());
            if let Some(parent) = std::path::Path::new(&name)
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
            {
                std::fs::create_dir_all(parent)?;
            }
            let file = File::options()
                .create(true)
                .write(true)
                .append(!first)
                .truncate(first)
                .open(&name)?;
            files.insert(name.clone(), io::BufWriter::new(file));
        }
        self.write_records(data, keys, files.get_refresh(&name).unwrap())
    }
    pub fn flush(&self) -> io::Result<()> {
        for (_, file) in self.output.borrow_mut().iter_mut() {
            file.flush()?;
        }
        Ok(())
    }
    fn write_records(&self, data: &[u8], keys: &Row, out: &mut impl Write) -> io::Result<()> {
        if (keys.is_empty() && self.filename.is_none()) || !self.record_output {
            return out.write_all(data);
        }
        for line in data.split(|b| *b == 10).filter(|s| !s.is_empty()) {
            let mut row = decode(line, false).ok_or_else(invalid)?;
            row.extend(keys.clone());
            if let Some(k) = &self.filename {
                *crate::expr::path_mut(&mut row, k).ok_or_else(invalid)? = "-".into();
            }
            write_row(out, &row)?;
            writeln!(out)?;
        }
        Ok(())
    }
    pub fn feed(
        &self,
        stage: &mut Stage,
        row: &Row,
        id: u64,
        keys: &Row,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let mut buf = vec![];
        self.bindings.with(|| -> io::Result<()> {
            if let Some(k) = &self.line_key {
                let line = lookup(row, k).map(Value::text).unwrap_or_default();
                stage.feed(line.as_bytes(), &mut buf)?;
            } else if let Stage::Bulk(b) = stage {
                b.push_tagged(row, (id != 0).then_some(id), &mut buf)?;
            } else if let Stage::Script(s) = stage {
                s.push_frame(row.clone(), (id != 0).then_some(id), &mut buf)?;
            } else if let Stage::Deferred(_, input) = stage {
                let row = Value::Object(row.clone());
                if id != 0 {
                    Value::Shared(id, Box::new(row)).write_frame(input)?;
                } else {
                    row.write_frame(input)?;
                }
                writeln!(input)?;
            } else {
                let mut line = vec![];
                crate::value::write_operands(&mut line, row)?;
                stage.feed(&line, &mut buf)?;
            }
            Ok(())
        })?;
        self.forward(&buf, keys, out)
    }
    // Delta edits the preceding member in place. A window that
    // overlaps this one must receive those edits before it computes
    // its own differences, without the multiplex output decorations.
    pub fn delta_window(
        &self,
        history: &mut std::collections::VecDeque<(u64, Row)>,
        keys: &Row,
        out: &mut impl Write,
    ) -> io::Result<bool> {
        if self.args[0] != "delta" || self.line_key.is_some() {
            return Ok(false);
        }
        let mut stage = self.stage()?;
        let mut previous: Option<&mut Row> = None;
        let mut line = vec![];
        let mut result = vec![];
        for (id, row) in history {
            crate::snippets::refresh_row(row, Some(*id));
            line.clear();
            result.clear();
            crate::value::write_operands(&mut line, row)?;
            self.bindings.with(|| stage.feed(&line, &mut result))?;
            if let Some(last) = previous {
                let data = result.strip_suffix(b"\n").ok_or_else(invalid)?;
                *last = crate::json::internal_input(true, || decode(data, false))
                    .ok_or_else(invalid)?;
                self.forward(&result, keys, out)?;
            }
            previous = Some(row);
        }
        self.finish(stage, keys, out)?;
        Ok(true)
    }
    pub fn finish(&self, stage: Stage, keys: &Row, out: &mut impl Write) -> io::Result<()> {
        let mut buf = spooled_tempfile(SPOOL);
        stage.close(&mut buf)?;
        buf.rewind()?;
        let mut reader = BufReader::new(buf);
        let mut line = vec![];
        while reader.read_until(10, &mut line)? != 0 {
            self.forward(&line, keys, out)?;
            line.clear()
        }
        Ok(())
    }
}
/// Whether a stage hands its records to the next one with their private
/// identities. Only the TypeScript chain does: there the stages share
/// record objects. In the default mode a stage writes what it would
/// write to a pipe, so a chain gives exactly what the same commands
/// joined by pipes give. Perl 4.0.25 shared references between stages,
/// which let a later stage change what an earlier one had kept.
fn connected() -> bool {
    crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
}

fn feed(stages: &mut [Stage], line: &[u8], out: &mut impl Write, typed: bool) -> io::Result<Flow> {
    feed_record(stages, line, out, typed, None)
}

// A Perl generate --passthrough pushes the original record synchronously.
// If a following operation edits that record in place, both the command
// expression and its keychain see the edited fields. Track a single row
// only along that path. A pipe or a buffering stage ends the alias.
fn feed_record(
    stages: &mut [Stage],
    line: &[u8],
    out: &mut impl Write,
    typed: bool,
    mut source: Option<&mut crate::value::Row>,
) -> io::Result<Flow> {
    let Some((head, tail)) = stages.split_first_mut() else {
        out.write_all(line)?;
        writeln!(out)?;
        return Ok(Flow::Next);
    };
    let mut buf = vec![];
    let internal = connected()
        && !matches!(
            tail.first(),
            None | Some(Stage::Program(..) | Stage::Sink(_, _, false))
        );
    let flow = match head {
        Stage::Script(generator) if internal && generator.passes_source() => {
            let mut row = crate::json::internal_input(typed, || decode(line, false))
                .ok_or_else(|| crate::status_error(crate::json::invalid(line, false)))?;
            feed_record(tail, line, out, typed, Some(&mut row))?;
            crate::value::intermediate(true, || generator.push_after_pass(row, &mut buf))
                .map(|_| Flow::Next)
        }
        _ => crate::json::internal_input(typed, || {
            crate::value::intermediate(internal, || head.feed(line, &mut buf))
        }),
    };
    if let Some(row) = source.as_deref_mut() {
        let one = buf.strip_suffix(b"\n").filter(|v| !v.contains(&10));
        let changed = one
            .filter(|_| matches!(head,Stage::Script(script) if script.edits_source()))
            .and_then(|s| crate::json::internal_input(internal, || decode(s, false)));
        // A grep expression can edit the passed record even if its
        // predicate suppresses the downstream emission.
        if let Some(changed) = changed.or_else(|| match head {
            Stage::Script(script) if buf.is_empty() => script.rejected.take(),
            _ => None,
        }) {
            *row = changed;
        } else {
            source = None;
        }
    }
    // A stage may emit a record and then encounter an error (notably
    // when substream tests its end predicate). Forward the prefix first.
    if tail.is_empty() {
        out.write_all(&buf)?;
    } else {
        // The next stage reads this one, not a named file: its errors end
        // with the status the command gives on standard input.
        let _piped = (!connected()).then(|| crate::json::named_input(false));
        for next in buf.split_inclusive(|b| *b == 10) {
            feed_record(
                tail,
                next.strip_suffix(b"\n").unwrap_or(next),
                out,
                !matches!(head, Stage::Program(..)),
                source.as_deref_mut(),
            )?;
        }
    }
    let mut stage = head;
    if let Stage::Annotated { op: inner, .. } = stage {
        stage = inner;
    }
    if let Stage::Substream(_, finish) = stage {
        let mut extra = vec![];
        let result =
            crate::value::intermediate(internal, || finish(&mut extra)).ok_or_else(invalid)?;
        out.write_all(&extra)?;
        match result {
            Flow::Exit(0) => return Ok(result),
            Flow::Exit(code) => return Err(crate::status_error(code)),
            Flow::Next => (),
        }
    }
    flow
}
fn pump(
    stages: &mut [Stage],
    stream: impl Read,
    out: &mut impl Write,
    typed: bool,
    mut source: Option<(&Filename, &str)>,
    mut shared: Option<&mut SharedInput>,
) -> io::Result<Flow> {
    let mut reader = BufReader::new(stream);
    let mut line = vec![];
    if reader.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
        reader.consume(3)
    }
    loop {
        crate::stream::before_line(&reader, out)?;
        if reader.read_until(10, &mut line)? == 0 {
            break;
        }
        if let Some(input) = &mut shared {
            input.sync(&mut reader)?;
        }
        if let Some((current, name)) = source.take() {
            name.clone_into(&mut current.borrow_mut());
        }
        ChainPerl::next_record();
        let flow = feed(
            stages,
            line.strip_suffix(b"\n").unwrap_or(&line),
            out,
            typed,
        )?;
        // Perl checks the return value of the stage reading the input.
        // Record pushes between operations ignore a successful early exit.
        if !typed && matches!(flow, Flow::Exit(0)) {
            return Ok(flow);
        }
        line.clear()
    }
    Ok(Flow::Next)
}
// Array import validates a complete array before releasing its bytes.
// Feed its existing spool directly into the rest of the chain, retaining
// at most one unfinished record between writes.
struct ChainInput<'a, W> {
    stages: &'a mut [Stage],
    out: &'a mut W,
    partial: Vec<u8>,
}
impl<W: Write> Write for ChainInput<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        for piece in bytes.split_inclusive(|&b| b == b'\n') {
            if let Some(line) = piece.strip_suffix(b"\n") {
                self.partial.extend_from_slice(line);
                feed(self.stages, &self.partial, self.out, false)?;
                self.partial.clear();
            } else {
                self.partial.extend_from_slice(piece);
            }
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

pub fn chain(args: &[String], out: &mut impl Write, ts: bool) -> io::Result<i32> {
    // Each stage binds its own keys, as the same commands joined by
    // pipes do. Perl 4.0.25 shared one key cache between the stages.
    if !ts {
        if let Some(status) = crate::stream::reduce::run(args, out)? {
            return Ok(status);
        }
    }
    plan_chain(args, out, ts)
}

/// Whether exec could find this program: a path that exists, or a name
/// in one of the PATH directories.
fn runnable(program: &str) -> bool {
    let extensions: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat", ".com"]
    } else {
        &[""]
    };
    let exists = |path: &std::path::Path| {
        extensions.iter().any(|extension| {
            let mut name = path.as_os_str().to_owned();
            name.push(extension);
            std::path::Path::new(&name).is_file()
        })
    };
    if program.contains('/') || cfg!(windows) && program.contains(['\\', ':']) {
        return exists(std::path::Path::new(program));
    }
    // Without PATH exec searches a system default. Let it decide.
    std::env::var_os("PATH")
        .is_none_or(|path| std::env::split_paths(&path).any(|dir| exists(&dir.join(program))))
}

/// Perl also hands a command to the shell when it begins with exec or
/// with a variable assignment.
fn shell_words(command: &str) -> bool {
    let mut words = command.split_ascii_whitespace();
    let first = words.next().unwrap_or_default();
    first == "exec" && words.next().is_some()
        || first.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty()
                && !name.starts_with(|c: char| c.is_ascii_digit())
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

fn plan_chain(args: &[String], out: &mut impl Write, ts: bool) -> io::Result<i32> {
    if ts && args.is_empty() {
        return Ok(0);
    }
    let args = match args {
        [key, _, tail @ ..] if matches!(key.as_str(), "--fk" | "--filename-key") => tail,
        _ => args,
    };
    let mut dry = false;
    let mut show = false;
    let mut args = args;
    while let Some((flag, rest)) = args.split_first() {
        match flag.as_str() {
            "-n" | "--n" => dry = true,
            "--dry-run" if ts => dry = true,
            "--show-chain" => (),
            _ => break,
        }
        show = true;
        args = rest;
    }
    // Perl calls load_operation to distinguish built-ins from external
    // commands. The prefix alone does not make an unknown name a stage.
    let known = |name: &str| {
        include_str!("../options.tsv")
            .lines()
            .any(|s| s.split('\t').next() == Some(name))
    };
    if !ts
        && args
            .first()
            .is_some_and(|name| !name.strip_prefix("recs-").is_some_and(known))
    {
        eprintln!("First chained command must be standard recs command not shell command!");
        crate::help::show(&["chain".into(), "--help".into()])?;
        return Ok(1);
    }
    // A stage that names its own input reads it, as the same command does
    // at the end of a pipe: nothing reaches it from the stages before it.
    // Perl 4.0.25 dropped the names without a word, so an option written
    // after the expression (`recs-grep EXPR -C 1`) or mistyped had no
    // effect and the chain still ended with status 0.
    let mut args = args;
    if !ts && !dry && !show {
        let is_recs = |stage: &[String]| {
            stage
                .first()
                .and_then(|name| name.strip_prefix("recs-"))
                .is_some_and(known)
        };
        let names_input = |stage: &[String]| {
            normal(stage).is_some_and(|cmd| {
                let mut options = cmd.clone();
                crate::arguments::discard_stage_files(&mut options);
                let files = &cmd[options.len().min(cmd.len())..];
                !files.is_empty() && !files.iter().any(|name| name == "-")
            })
        };
        let (mut start, mut restart, mut connected) = (0, 0, false);
        for stage in args.split(|word| word == "|") {
            let recs = is_recs(stage);
            if connected && recs && names_input(stage) {
                restart = start;
            }
            connected = recs;
            start += stage.len() + 1;
        }
        args = &args[restart..];
    }
    let mut stages = vec![];
    let mut delayed = Vec::new();
    let mut substreams = std::collections::HashMap::new();
    let mut forward = Vec::new();
    // Every directly connected Perl operation observes the same input
    // reader. A shell stage starts a new segment whose input is stdin.
    let source = Rc::new(RefCell::new(if ts { "-" } else { "NONE" }.to_owned()));
    let mut current = source.clone();
    let mut files = vec![];
    let mut csv_source = None;
    let mut record_source = None;
    let mut indent = 1;
    let mut last_recs = true;
    if args.is_empty() {
        // Perl leaves the input and output connected when there are no stages.
        if !ts {
            io::copy(&mut io::stdin().lock(), out)?;
        }
        return Ok(0);
    }
    let mut description = Vec::new();
    if show && !ts {
        writeln!(description, "Chain Starts with:")?
    }
    let mut perl = ChainPerl::default();
    let mut segments = std::collections::VecDeque::new();
    let mut annotation_steps = vec![];
    let mut after_annotation = false;
    for (i, stage) in args.split(|s| s == "|").enumerate() {
        let Some(name) = stage.first() else {
            if !ts && i > 0 {
                eprintln!("Use of uninitialized value $script in pattern match (m//)");
                eprintln!("Can't exec \"\": No such file or directory");
                continue;
            }
            return Err(invalid());
        };
        let plugin = if ts {
            crate::snippets::plugin_path(name)
        } else {
            None
        };
        let recs = plugin.is_some()
            || name.strip_prefix("recs-").is_some_and(|s| ts || known(s))
            || ts && known(name);
        if show && ts {
            let kind = if recs && !name.starts_with("recs-") {
                "recs"
            } else {
                "shell"
            };
            eprintln!("Chain step {}: [{kind}] {}", i + 1, stage.join(" "));
        } else if show {
            let prefix = if i == 0 {
                ""
            } else if last_recs && recs {
                "Passed in memory to "
            } else {
                indent += 1;
                "Passed through a pipe to "
            };
            writeln!(
                description,
                "{}{prefix}{} command: {}",
                "  ".repeat(indent),
                if recs { "Recs" } else { "Shell" },
                stage.join(" ")
            )?;
        }
        last_recs = recs;
        if dry {
            continue;
        }
        if let Some(path) = plugin {
            stages.push(Stage::Script(Box::new(Runner::plugin(path, &stage[1..])?)));
            continue;
        }
        if !recs {
            // Perl uses exec LIST. A single argument can be a complete
            // shell command, but separate arguments must stay literal.
            let command = if !ts
                && stage.len() == 1
                && (name.contains(|c: char| c == '\n' || r#"$&*(){}[]'";\|?<>~`"#.contains(c))
                    || shell_words(name))
            {
                #[cfg(unix)]
                let shell = vec!["/bin/sh".into(), "-c".into(), name.clone()];
                #[cfg(not(unix))]
                let shell = vec!["cmd".into(), "/D".into(), "/C".into(), name.clone()];
                shell
            } else if !ts && stage.len() == 1 {
                let words: Vec<_> = name.split_ascii_whitespace().map(str::to_owned).collect();
                if words.is_empty() {
                    continue;
                }
                words
            } else {
                stage.to_vec()
            };
            // Perl printed "Can't exec" and passed the records on, so a
            // mistyped stage left the data unfiltered with status 0.
            if !ts && !runnable(&command[0]) {
                if command[0].starts_with("recs-") {
                    eprintln!(
                        "recs chain: {} is not a recs command that chain can run",
                        command[0]
                    );
                } else {
                    eprintln!("recs chain: {}: command not found", command[0]);
                }
                return Ok(1);
            }
            segments.push_back(std::mem::take(&mut perl));
            after_annotation = false;
            stages.push(Stage::Program(command, tempfile::tempfile()?, None));
            current = Rc::new(RefCell::new("-".to_owned()));
            continue;
        }
        let mut cmd = normal(stage).ok_or_else(invalid)?;
        if !ts && i > 0 && !matches!(stages.last(), Some(Stage::Program(..))) {
            // A later stage reads the stage before it, as a command in a
            // pipe reads standard input: that is its $filename.
            current = Rc::new(RefCell::new("-".to_owned()));
        }
        if !ts && matches!(cmd[0].as_str(), "decollate" | "collate") {
            if let Some(code) = crate::arguments::registry_error(&cmd[0], &cmd[1..])? {
                // An unknown aggregator ends the chain as it ends the
                // command alone. Perl 4.0.25 printed chain's own usage
                // to standard output and ended with status 1.
                return Ok(code);
            }
        }
        if i == 0 && cmd[0] == "fromarchive" {
            // Validate before any later shell stage can run.
            record_source = Some(Source::Archive(crate::fromarchive::Source::from_args(
                &cmd[1..],
            )?));
            continue;
        }
        if i == 0 && !ts {
            record_source = match cmd[0].as_str() {
                "fromjsonarray" => crate::array::Import::parse(&cmd).map(Source::Array),
                "fromdb" => crate::database::Database::parse(&cmd, false)
                    .map(Box::new)
                    .map(Source::Database),
                "fromxml" => crate::xml::Xml::parse(&cmd).map(Box::new).map(Source::Xml),
                "frommongo" => crate::mongo::Query::parse(&cmd[1..])
                    .map(Box::new)
                    .map(Source::Mongo),
                _ => None,
            };
            if record_source.is_some() {
                continue;
            }
        }
        if !ts && cmd[0] == "multiplex" {
            if let Some(code) = crate::arguments::multiplex_error(&cmd[1..]) {
                return Ok(code);
            }
            // Validate child arguments before extracting the chain's files.
            if let Some(code) = crate::arguments::registry_error("multiplex", &cmd[1..])? {
                return Ok(code);
            }
        }
        if ts && !name.starts_with("recs-") {
            crate::javascript_default(&mut cmd);
        }
        // Each shell command ends a connected segment. The first recs
        // command after it can have its own ARGV, replacing the pipe
        // input unless "-" is among those operands.
        let segment_start = i == 0 || (!ts && matches!(stages.last(), Some(Stage::Program(..))));
        if segment_start {
            let mut paths_for_stage = vec![];
            // File operands are determined by option arity, even if every
            // file is missing. Falling back to stdin here can transform the
            // wrong data or hang a command that never requested stdin.
            let paths = if !ts && cmd[0] == "todb" {
                // The DB file is a switch operand even if it already exists.
                Some(vec![])
            } else if ts {
                None
            } else if matches!(
                cmd[0].as_str(),
                "xform" | "grep" | "eval" | "assert" | "annotate" | "generate"
            ) {
                Runner::stage_files(&cmd)
            } else {
                crate::arguments::operands(&cmd)
            };
            // TypeScript takes options after operands, so only the count
            // is used there: no more words are files than the syntax allows.
            let limit = if ts {
                crate::arguments::operands(&cmd).map(|paths| paths.len())
            } else {
                None
            };
            if let Some(paths) = paths {
                cmd.truncate(cmd.len() - paths.len());
                if !ts
                    && matches!(
                        cmd[0].as_str(),
                        "sort"
                            | "topn"
                            | "flatten"
                            | "collate"
                            | "totable"
                            | "tocsv"
                            | "toptable"
                            | "frommultire"
                            | "fromkv"
                    )
                    && cmd.last().is_some_and(|s| s == "--")
                {
                    cmd.pop();
                }
                paths_for_stage = paths;
            } else {
                while cmd.len() > 1
                    && limit.is_none_or(|n| paths_for_stage.len() < n)
                    && cmd.last().is_some_and(|s| crate::files::is_input(s))
                    && !matches!(cmd[cmd.len() - 2].as_str(), "-E" | "--snippet-file")
                    && !matches!(cmd[0].as_str(), "join" | "asofjoin")
                {
                    paths_for_stage.insert(0, cmd.pop().unwrap());
                }
            }
            if i == 0 {
                files = paths_for_stage;
            } else if !paths_for_stage.is_empty() {
                if let Some(Stage::Program(_, _, operands)) = stages.last_mut() {
                    *operands = Some((current.clone(), paths_for_stage));
                }
            }
        }
        // Directly connected operations share their segment's reader.
        if !segment_start && !ts {
            crate::arguments::discard_stage_files(&mut cmd);
        }
        let mut key = None;
        if !ts {
            if let Some((options, _, Some(field))) = crate::arguments::sources(&cmd) {
                if !matches!(cmd[0].as_str(), "eval" | "assert" | "annotate") {
                    cmd = options;
                    if !matches!(
                        cmd[0].as_str(),
                        "totable" | "tocsv" | "tohtml" | "toprettyprint" | "tojsonarray"
                    ) && (cmd[0] != "toptable"
                        || cmd.iter().any(|s| s == "--records" || s == "--recs"))
                    {
                        key = Some(field);
                    }
                }
            }
        }
        if i == 0 && !ts && cmd[0] == "fromcsv" {
            csv_source = Some(cmd.clone());
        }
        let substream = Rc::new(std::cell::Cell::new(false));
        let parse = |cmd: &[String]| {
            // Each stage has its own interpreter, as each command of a
            // pipe has: a stage sees no variable another stage set.
            let _ = &perl;
            ChainPerl::within(None, || {
                if !ts && cmd[0] == "substream" {
                    Ok(
                        ordered::substream_stage(&cmd[1..], current.clone(), substream.clone())
                            .map(|(push, finish)| Stage::Substream(push, finish)),
                    )
                } else {
                    match Stage::try_parse(cmd, !segment_start) {
                        Err(error)
                            if !ts
                                && matches!(
                                    cmd[0].as_str(),
                                    "generate" | "annotate" | "grep" | "eval"
                                )
                                && error.to_string().starts_with("Compilation error:") =>
                        {
                            eprintln!("{error}");
                            crate::help::show(&[cmd[0].clone(), "--help".into()])?;
                            Err(crate::status_error(1))
                        }
                        Err(error)
                            if !ts
                                && cmd[0] == "xform"
                                && error.to_string().starts_with("Compilation error:") =>
                        {
                            eprintln!("FATAL: Problem compiling a snippet: {error}");
                            Err(crate::status_error(1))
                        }
                        result => Ok(result.ok().flatten()),
                    }
                }
            })
        };
        let mut parsed = parse(&cmd)?;
        if i > 0 && !ts && !matches!(cmd[0].as_str(), "join" | "asofjoin") {
            while cmd.len() > 1
                && cmd.last().is_some_and(|s| crate::files::is_input(s))
                && !matches!(cmd[cmd.len() - 2].as_str(), "-E" | "--snippet-file")
                && parsed.is_none()
            {
                cmd.pop();
                parsed = parse(&cmd)?;
            }
        }
        if parsed.is_none() && !ts {
            if cmd[0] == "collate"
                && cmd.windows(2).any(|pair| {
                    matches!(pair[0].as_str(), "-K" | "--dlkey")
                        && pair[1]
                            .split_once('=')
                            .is_some_and(|(_, code)| crate::collate::setup_key(code, false))
                })
            {
                eprintln!("Cannot look for key in scalar");
                crate::help::show(&["collate".into(), "--help".into()])?;
                return Ok(1);
            }
            if let Some(message) = crate::arguments::usage_error(&cmd[0], &cmd[1..]) {
                eprintln!("{message}");
                crate::help::show(&[cmd[0].clone(), "--help".into()])?;
                return Ok(1);
            }
            eprintln!("recs: invalid arguments for {name}");
            crate::help::show(&["chain".into(), "--help".into()])?;
            return Ok(1);
        }
        let stage = parsed.ok_or_else(invalid)?;
        // fromcsv reads its own handle at the start of a segment.
        // Connected stages use the record interface, so a CSV header
        // from tocsv is rejected as JSON. Never recurse between
        // accept_line and accept_record on a well-formed object.
        let stage = if !segment_start && !ts && cmd[0] == "fromcsv" {
            Stage::Ordered(Box::new(|line, _| {
                if let Some(bytes) = line {
                    decode(bytes, false)?;
                    eprintln!("fromcsv cannot consume in-memory records");
                    return Some(Flow::Exit(255));
                }
                Some(Flow::Next)
            }))
        } else {
            stage
        };
        // Perl's sort and table readers first access fields at stream
        // end. An upstream conditional may bind a name on the last row.
        // Preserve internal frames in a bounded spool only when a
        // preceding in-process stage can still affect those bindings.
        let defer = !ts
            && !matches!(stages.last(), None | Some(Stage::Program(..)))
            && matches!(cmd[0].as_str(), "sort" | "totable");
        let stage = match stage {
            Stage::Script(mut runner) if !ts => {
                runner.source = Some(current.clone());
                Stage::Script(runner)
            }
            Stage::Bulk(op) if defer => Stage::Deferred(op, spooled_tempfile(SPOOL)),
            stage => stage,
        };
        if !ts && cmd[0] == "substream" {
            substreams.insert(stages.len(), substream);
        }
        after_annotation |= cmd[0] == "annotate";
        if !ts
            && after_annotation
            && key.is_none()
            && matches!(stage, Stage::Ordered(_))
            && matches!(
                cmd[0].as_str(),
                "annotate" | "xform" | "grep" | "assert" | "eval"
            )
            && crate::arguments::fast_options(&cmd[1..]).is_none()
        {
            annotation_steps.push((stages.len(), perl.clone(), current.clone(), cmd.clone()));
        }
        if !ts
            && matches!(
                cmd[0].as_str(),
                "topn" | "normalizetime" | "substream" | "flatten" | "decollate" | "annotate"
            )
        {
            forward.push(stages.len());
        }
        if !ts && matches!(cmd[0].as_str(), "stream2table" | "delta" | "toptable") {
            delayed.push(stages.len());
        }
        // A sink requires an object, so the xform must check
        // whether its output is still a record before serialization.
        if let (Some(Stage::Script(runner)), Stage::Sink(..)) = (stages.last_mut(), &stage) {
            runner.sink_record_error = Some(match cmd[0].as_str() {
                "todb" => 2,
                "tognuplot" => 25,
                _ => 255,
            });
        }
        stages.push(match key {
            Some(field) => Stage::Annotated {
                op: Box::new(stage),
                source: current.clone(),
                key: field,
                // Map stdin only for validate, without changing the shared
                // name used by other stages or later file operands.
                stdin_label: if cmd[0] == "validate" { "NONE" } else { "-" },
            },
            None => stage,
        });
    }
    // An annotation can be a simple assignment, yet a later Perl
    // stage may mutate the tied first row. Reuse the segment interpreter
    // in that case, including ordinary assignments between the two.
    // Otherwise restoring a tied reference can undo intermediate edits.
    // Fully native segments still need no interpreter.
    for (index, segment, source, cmd) in annotation_steps {
        ChainPerl::within(Some(segment), || -> io::Result<()> {
            if ChainPerl::has_interpreter() {
                if let Some(mut runner) = Runner::for_stage(&cmd)? {
                    runner.source = Some(source);
                    stages[index] = Stage::Script(Box::new(runner));
                }
            }
            Ok(())
        })?;
    }
    // An adjacent Perl stage can use the original nested references.
    // A flat sort can rearrange these records without opening a container.
    let mut linked = false;
    let mut buffered = false;
    let mut after = 0;
    for (index, stage) in stages.iter_mut().enumerate().rev() {
        linked = match stage {
            Stage::Script(r) => r.link(linked, buffered, after),
            Stage::Deferred(b, _) if b.flat_sort() => linked,
            _ => false,
        };
        // A native transform that forwards a row does not end the
        // lifetime of references needed by a later lookahead.
        after = match stage {
            Stage::Script(r) => r.lookahead(),
            _ if forward.contains(&index) => after,
            _ => 0,
        };
        if let Some(saves_edits) = substreams.get(&index) {
            saves_edits.set(buffered);
        }
        buffered = match stage {
            Stage::Deferred(..) => true,
            Stage::Bulk(op) => {
                op.link_window(buffered);
                op.retains_values()
            }
            Stage::Script(r) => r.retains_input(buffered),
            _ => delayed.contains(&index) || (buffered && forward.contains(&index)),
        };
    }
    // In a row-at-a-time chain the last consumer has returned before
    // the next input row. Other operators can retain handles past EOF
    // (for instance in a sort run or a look-ahead window).
    let streaming = args.split(|s| s == "|").all(|stage| {
        matches!(
            stage.first().map(String::as_str),
            Some(
                "recs-assert"
                    | "recs-xform"
                    | "recs-grep"
                    | "recs-eval"
                    | "recs-flatten"
                    | "recs-tocsv"
                    | "recs-topn"
            )
        )
    }) && stages.iter().all(|s| match s {
        Stage::Script(r) => !r.has_window(),
        Stage::Ordered(_) => true,
        _ => false,
    });
    if streaming {
        perl.streaming();
    }
    segments.push_back(perl);
    if !description.is_empty() {
        // Each Perl continuation prints the same plan to its own STDOUT
        // before it consumes input. Shell filters therefore see it too.
        out.write_all(&description)?;
        for stage in &mut stages {
            if let Stage::Program(_, file, _) = stage {
                file.write_all(&description)?;
            }
        }
    }
    if dry {
        return Ok(0);
    }
    ChainPerl::running(segments, streaming, || {
        for stage in &stages {
            if let Stage::Script(r) = stage {
                r.register_keys();
            }
        }
        run_chain(
            stages,
            (files, source),
            csv_source,
            record_source,
            out,
            ts,
            SharedInput::new(!ts && args.iter().any(|s| SharedInput::needed(s))),
        )
    })
}

// Perl sends direct writes to the end of the current in-memory
// segment. A shell filter reads both those bytes and the final records
// from this segment. Cloned files share the spool's append position.
thread_local! {
    static SHELL_OUTPUT: RefCell<Option<File>> = const { RefCell::new(None) };
}
fn destination(stages: &[Stage]) -> io::Result<Option<File>> {
    stages
        .iter()
        .find_map(|stage| match stage {
            Stage::Program(_, file, _) => Some(file.try_clone()),
            _ => None,
        })
        .transpose()
}
pub(crate) fn side_output(text: &[u8]) -> Option<io::Result<()>> {
    SHELL_OUTPUT.with_borrow_mut(|file| file.as_mut().map(|f| f.write_all(text)))
}
struct RestoreOutput(Option<File>);
impl Drop for RestoreOutput {
    fn drop(&mut self) {
        SHELL_OUTPUT.set(self.0.take());
    }
}

fn run_chain(
    mut stages: Vec<Stage>,
    (files, source): (Vec<String>, Filename),
    csv_source: Option<Vec<String>>,
    record_source: Option<Source>,
    out: &mut impl Write,
    ts: bool,
    mut shared: SharedInput,
) -> io::Result<i32> {
    let _restore = RestoreOutput(SHELL_OUTPUT.replace(destination(&stages)?));
    let mut at_eof = false;
    let result = (|| {
        if !ts {
            // Initialize hooks in command order before delivering any rows.
            // A downstream hook's own output precedes its first input.
            let mut initial = Vec::new();
            for (i, stage) in stages.iter_mut().enumerate() {
                if matches!(stage, Stage::Program(..)) {
                    break;
                }
                if let Stage::Script(runner) = stage {
                    let mut rows = Vec::new();
                    runner.chain_pre(&mut rows)?;
                    if !rows.is_empty() {
                        initial.push((i + 1, rows));
                    }
                }
            }
            for (next, rows) in initial.into_iter().rev() {
                let tail = &mut stages[next..];
                if tail.is_empty() {
                    out.write_all(&rows)?;
                } else {
                    for row in rows.split_inclusive(|b| *b == b'\n') {
                        feed(tail, row.strip_suffix(b"\n").unwrap_or(row), out, false)?;
                    }
                }
            }
        }
        if let Some(import) = record_source {
            let mut sink = ChainInput {
                stages: &mut stages,
                out,
                partial: vec![],
            };
            let code = match import {
                Source::Archive(archive) => {
                    crate::fromarchive::records(archive, &mut |row| {
                        write_row(&mut sink, row)?;
                        writeln!(sink)
                    })?;
                    0
                }
                Source::Array(import) => {
                    import.run_with(&mut sink, |name| name.clone_into(&mut source.borrow_mut()))?
                }
                Source::Database(db) => db.run_with(true, io::empty(), &mut sink)?,
                Source::Xml(xml) => xml.run(&[], &mut sink)?,
                Source::Mongo(query) => query.run(&mut sink)?,
            };
            if code != 0 {
                return Err(crate::status_error(code));
            }
        } else if files.is_empty() {
            let name = if csv_source.is_some() { "NONE" } else { "-" };
            pump(
                &mut stages,
                shared.reader()?,
                out,
                false,
                Some((&source, name)),
                Some(&mut shared),
            )?;
        } else {
            for (index, name) in files.into_iter().enumerate() {
                // fromcsv opens a separate header and quote parser per file.
                // Downstream operations and their counters remain connected.
                if let (Some(cmd), 1..) = (&csv_source, index) {
                    let head = match &mut stages[0] {
                        Stage::Annotated { op, .. } => op.as_mut(),
                        stage => stage,
                    };
                    *head = Stage::parse(cmd).ok_or_else(invalid)?;
                }
                let flow = if name == "-" && csv_source.is_none() {
                    pump(
                        &mut stages,
                        shared.reader()?,
                        out,
                        false,
                        Some((&source, "-")),
                        Some(&mut shared),
                    )?
                } else {
                    match File::open(&name) {
                        Ok(f) if f.metadata().is_ok_and(|m| m.is_dir()) => {
                            crate::files::cannot_open(&name, "Is a directory");
                            continue;
                        }
                        Ok(f) => {
                            let _file = crate::json::named_input(true);
                            pump(&mut stages, f, out, false, Some((&source, &name)), None)?
                        }
                        Err(e) if ts => return Err(e),
                        Err(e) if csv_source.is_some() => {
                            eprintln!("Could not open file: {e}");
                            return Ok(2);
                        }
                        Err(e) => {
                            crate::files::cannot_open(&name, e);
                            continue;
                        }
                    }
                };
                if let Flow::Exit(0) = flow {
                    break;
                }
            }
        }
        at_eof = true;
        finish_chain(&mut stages, out, !ts)
    })();
    let Err(error) = result else {
        return result;
    };

    // Perl's shell child has already received every record preceding the
    // error. Its EOF still closes downstream stages. Discard only the
    // failed in-memory segment, never finalize its partial aggregates.
    let mut piped = false;
    while let Some(i) = stages.iter().position(|s| matches!(s, Stage::Program(..))) {
        piped = true;
        stages.drain(..i);
        // finish_chain removes at least the program itself even on failure.
        // Keep the original error if another segment also fails.
        if finish_chain(&mut stages, out, false).is_ok() {
            break;
        }
    }
    if piped && !ts && !at_eof && crate::exit_code(&error) == Some(255) {
        // The Perl parent exits with ESPIPE on a fatal error while
        // writing to a shell filter. Failures after EOF, such as an
        // invalid sort comparator, keep their original exit status.
        return Ok(29);
    }
    Err(error)
}

fn finish_chain(
    stages: &mut Vec<Stage>,
    out: &mut impl Write,
    mut parent: bool,
) -> io::Result<i32> {
    // The Perl parent owns the first in-memory sequence. Its tail
    // supplies the status even when a pipe continues in another process.
    let mut status = 0;
    while !stages.is_empty() {
        let mut spool = spooled_tempfile(SPOOL);
        let mut stage = stages.remove(0);
        let operands = match &mut stage {
            Stage::Program(_, _, files) => files.take(),
            _ => None,
        };
        let typed = !matches!(stage, Stage::Program(..));
        if !typed {
            SHELL_OUTPUT.set(destination(stages)?);
            ChainPerl::next_segment();
            crate::expr::reset_chain_keys();
        }
        parent &= typed;
        let internal = connected()
            && !matches!(
                stages.first(),
                None | Some(Stage::Program(..) | Stage::Sink(_, _, false))
            );
        let validate_tail = matches!(stage, Stage::AsofJoin(_));
        let closed = crate::value::intermediate(internal, || stage.close(&mut spool));
        if let Err(error) = &closed {
            if let Some(code) = crate::exit_code(error).filter(|_| validate_tail) {
                // Abandon in-memory aggregates on invalid input. A separate
                // shell process can still finish with the rows already sent.
                if parent || crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                    status = code;
                }
                let skip = stages
                    .iter()
                    .take_while(|s| !matches!(s, Stage::Program(..)))
                    .count();
                stages.drain(..skip);
                continue;
            }
        }
        let code = closed?;
        if parent {
            status = code;
        }
        spool.rewind()?;
        if stages.is_empty() {
            io::copy(&mut spool, out)?;
        } else if let Some((source, paths)) = operands {
            for name in paths {
                let source = Some((&source, name.as_str()));
                let flow = if name == "-" {
                    pump(stages, &mut spool, out, false, source, None)?
                } else {
                    match File::open(&name) {
                        Ok(file) if file.metadata().is_ok_and(|m| m.is_dir()) => {
                            crate::files::cannot_open(&name, "Is a directory");
                            continue;
                        }
                        Ok(file) => pump(stages, file, out, false, source, None)?,
                        Err(e) => {
                            crate::files::cannot_open(&name, e);
                            continue;
                        }
                    }
                };
                if let Flow::Exit(0) = flow {
                    break;
                }
            }
        } else if let Err(error) = pump(stages, spool, out, typed, None, None) {
            // The Perl parent waits for the continuation, but keeps
            // its own status if the child cannot decode shell output.
            // Malformed UTF-8 must still stop the entire chain.
            if !typed
                && !crate::value::TYPESCRIPT.get().copied().unwrap_or_default()
                && crate::exit_code(&error) == Some(255)
            {
                return Ok(status);
            }
            return Err(error);
        }
    }
    Ok(status)
}
