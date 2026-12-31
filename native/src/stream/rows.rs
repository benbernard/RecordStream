//! A group has to have a complete native execution plan before commit.
//! Stateful callbacks stay on the coordinator. Workers can decode ahead,
//! but an input record is consumed exactly once and in input order.
use super::*;
mod columns;
use crate::ordered::{self, Flow, Operation, Port};
use crate::{bulk::Bulk, collate::Aggregate, sort::Sort};

pub(super) fn terminal(args: &[String]) -> bool {
    matches!(
        args[0].as_str(),
        "toarrow"
            | "toparquet"
            | "tochart"
            | "togdgraph"
            | "tognuplot"
            | "todb"
            | "toindex"
            | "tofiles"
            | "tojsonl"
            | "tocsv"
            | "eval"
            | "totable"
            | "tohtml"
            | "toprettyprint"
            | "tojsonarray"
    ) || args[0] == "toptable"
        && !args
            .iter()
            .any(|arg| matches!(arg.as_str(), "--recs" | "--records"))
}

fn source(name: &str) -> bool {
    matches!(
        name,
        "fromarrow"
            | "fromparquet"
            | "fromxls"
            | "frommongo"
            | "fromxml"
            | "fromatomfeed"
            | "fromtcpdump"
            | "fromps"
            | "fromdb"
            | "fromjsonarray"
            | "fromarchive"
            | "fromcsv"
            | "fromsplit"
            | "fromfixed"
            | "fromapache"
            | "fromxferlog"
            | "fromre"
            | "frommultire"
            | "fromkv"
    )
}

// Fast mode preserves the original numeric tokens, including -0 and
// exponent spelling. Only join other non-mutating fast filters.
pub(super) fn fast_action(args: &[String]) -> Option<Action> {
    if args.first()?.as_str() != "grep" {
        return None;
    }
    let opts = crate::arguments::fast_options(&args[1..])?;
    match snippet("grep", &opts, true)? {
        Action::Grep(expr, invert) if expr.dest().is_none() => Some(Action::Grep(expr, invert)),
        _ => None,
    }
}

pub(super) fn named_scalar(args: &[String]) -> Option<String> {
    if !matches!(args[0].as_str(), "grep" | "xform") || args.len() < 3 {
        return None;
    }
    let file = Plan::parse(args, false)?.file?;
    std::path::Path::new(&file).is_file().then_some(file)
}

pub(super) fn candidate(args: &[String]) -> bool {
    let flags = &args[1..];
    match args[0].as_str() {
        "grep" | "xform" | "eval" | "assert" | "annotate" => {
            !flags
                .iter()
                .any(|s| matches!(s.as_str(), "-l" | "--lang") || s.starts_with("--lang="))
                && (snippet(&args[0], flags, false).is_some()
                    || ordered::parse(args).is_some()
                    || named_scalar(args).is_some())
        }
        "chain" => {
            Plan::parse(args, false).is_some()
                || reduce::parse(flags).is_some()
                || flags.split(|s| s == "|").all(|segment| {
                    let Some(cmd) = segment.first().and_then(|s| s.strip_prefix("recs-")) else {
                        return false;
                    };
                    if !matches!(
                        cmd,
                        "grep"
                            | "xform"
                            | "delta"
                            | "topn"
                            | "flatten"
                            | "decollate"
                            | "sort"
                            | "collate"
                            | "normalizetime"
                    ) {
                        return false;
                    }
                    let mut op = segment.to_vec();
                    op[0] = cmd.to_owned();
                    candidate(&op)
                })
        }
        "expandjson" | "parsedate" => true,
        "sort" => Sort::parse(flags).is_some(),
        "multiplex" => {
            flags.iter().any(|arg| {
                matches!(
                    arg.as_str(),
                    "recs-sort"
                        | "recs-grep"
                        | "recs-xform"
                        | "recs-topn"
                        | "recs-flatten"
                        | "recs-normalizetime"
                        | "recs-decollate"
                        | "recs-stream2table"
                )
            }) && !flags.iter().any(|s| {
                matches!(
                    s.as_str(),
                    "-K" | "-A"
                        | "-C"
                        | "--dlclumper"
                        | "--mr-agg"
                        | "--ii-agg"
                        | "--lang"
                        | "--dlkey"
                        | "--dlaggregator"
                )
            })
        }
        "collate" => !flags.iter().any(|s| {
            matches!(
                s.as_str(),
                "-K" | "-A"
                    | "-C"
                    | "--dlclumper"
                    | "--mr-agg"
                    | "--ii-agg"
                    | "--lang"
                    | "--dlkey"
                    | "--dlaggregator"
            )
        }),
        "validate" => true,
        "join" => {
            !flags
                .iter()
                .any(|s| matches!(s.as_str(), "--operation" | "--lang"))
                && flags
                    .last()
                    .is_some_and(|file| std::path::Path::new(file).is_file())
        }
        "substream" => flags
            .chunks_exact(2)
            .all(|pair| Expr::ordered(&pair[1]).is_some()),
        "topn" | "flatten" | "delta" | "normalizetime" | "decollate" | "stream2table"
        | "asofjoin" | "toptable" => true,
        cmd => source(cmd) || terminal(args),
    }
}

// XML, BSON, process and packet readers already produce structured
// serde values. Move their strings directly and interpret only number
// tokens using the same public scalar rules as the standalone receiver.
fn imported(row: serde_json::Value) -> io::Result<Row> {
    from_object(row, false)
}
fn from_object(row: serde_json::Value, js: bool) -> io::Result<Row> {
    fn convert(v: serde_json::Value, js: bool) -> Option<Value> {
        use serde_json::Value as Json;
        Some(match v {
            Json::Null => Value::Null,
            Json::Bool(b) => Value::Bool(b),
            Json::String(s) => Value::String(s),
            Json::Number(n) if js && n.as_str().contains(['.', 'E', 'e']) => {
                crate::json::number_token(crate::extensions::js(n.as_f64()?).as_bytes(), false)?
            }
            Json::Number(n) => crate::json::number_token(n.as_str().as_bytes(), false)?,
            Json::Array(v) => Value::Array(
                v.into_iter()
                    .map(|v| convert(v, js))
                    .collect::<Option<_>>()?,
            ),
            Json::Object(m) => Value::Object(
                m.into_iter()
                    .map(|(k, v)| Some((k, convert(v, js)?)))
                    .collect::<Option<_>>()?,
            ),
        })
    }
    match convert(row, js) {
        Some(Value::Object(row)) => Ok(row),
        _ => Err(io::Error::other("invalid source row")),
    }
}
fn object(value: Value) -> io::Result<serde_json::Value> {
    use serde_json::Value as Json;
    Ok(match value {
        Value::String(s) => Json::String(s),
        Value::Null => Json::Null,
        Value::Bool(v) => Json::Bool(v),
        Value::Object(m) => Json::Object(
            m.into_iter()
                .map(|(k, v)| Ok((k, object(v)?)))
                .collect::<io::Result<_>>()?,
        ),
        Value::Array(a) => Json::Array(a.into_iter().map(object).collect::<io::Result<_>>()?),
        v => {
            let mut token = Vec::new();
            v.write(&mut token)?;
            serde_json::from_slice(&token)?
        }
    })
}
fn status(code: i32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(crate::status_error(code))
    }
}

pub(super) enum Execution {
    Scalar(Plan, Vec<String>),
    Project(Box<reduce::Reduction>),
    Ordered(Vec<Stage>),
    Columns(columns::Reader, Plan, bool),
}

impl Execution {
    pub(super) fn parse(args: Vec<String>) -> Option<Self> {
        if let Some(plan) = Plan::parse(&args, false) {
            return Some(Self::Scalar(plan, args));
        }
        if let Some(plan) = reduce::parse(&args[1..]) {
            return Some(Self::Project(Box::new(plan)));
        }
        if matches!(args.get(1)?.as_str(), "recs-fromarrow" | "recs-fromparquet") {
            let split = args.iter().position(|a| a == "|")?;
            // These consumers preserve the schema's insertion order and
            // original number tokens. An ordinary Row would sort the keys.
            if matches!(
                args.get(split + 1)?.as_str(),
                "recs-tojsonarray"
                    | "recs-expandjson"
                    | "recs-parsedate"
                    | "recs-tojsonl"
                    | "recs-toindex"
                    | "recs-toarrow"
                    | "recs-toparquet"
                    | "recs-tofiles"
            ) {
                return None;
            }
            let mut suffix = vec!["chain".to_owned()];
            suffix.extend_from_slice(&args[split + 1..]);
            if let Some(plan) = Plan::parse(&suffix, false) {
                if !plan.actions.is_empty() && !matches!(plan.actions.last(), Some(Action::Csv(..)))
                {
                    let mut op = args[1..split].to_vec();
                    op[0] = op[0].trim_start_matches("recs-").into();
                    return Some(Self::Columns(
                        columns::reader(&op)?,
                        plan,
                        op.iter().any(|arg| arg == "--stream"),
                    ));
                }
            }
        }
        let segments: Vec<_> = args[1..].split(|s| s == "|").collect();
        let mut stages = Vec::new();
        for (i, segment) in segments.iter().enumerate() {
            let mut op = segment.to_vec();
            op[0] = op.first()?.strip_prefix("recs-")?.to_string();
            let last = i + 1 == segments.len();
            if !candidate(&op) || !last && terminal(&op) || i > 0 && source(&op[0]) {
                return None;
            }
            let kind = match op[0].as_str() {
                "expandjson" | "parsedate" => Kind::Transform(Box::new(
                    crate::extensions::Transform::stdin_only(&op[0], &op[1..])?,
                )),
                "fromcsv" | "fromsplit" => {
                    let input = crate::files::delimited_args(&op)?;
                    if input.files.is_empty() {
                        Kind::Callback(ordered::parse(&op)?)
                    } else {
                        let parser = crate::delimited::parse(&op[0], &input.options)?;
                        Kind::Source(Some(named_input(
                            parser,
                            input.files,
                            input.key,
                            (op[0] == "fromcsv").then_some(input.options),
                        )?))
                    }
                }
                "frommultire" | "fromre" | "fromfixed" | "fromkv" | "fromapache"
                | "fromxferlog" => {
                    if let Some((opts, paths, key)) = crate::arguments::sources(&op) {
                        Kind::Source(Some(named_input(ordered::parse(&opts)?, paths, key, None)?))
                    } else {
                        Kind::Callback(ordered::parse(&op)?)
                    }
                }
                "fromarrow" | "fromparquet" => Kind::Columns(Some(columns::reader(&op)?)),
                "fromxls" => {
                    let flags = op[1..].to_vec();
                    Kind::Source(Some(Box::new(move |send| {
                        crate::extensions::spreadsheet(&flags, |v| send(from_object(v, true)?))
                    })))
                }
                "fromxml" | "fromatomfeed" => {
                    let xml = crate::xml::Xml::parse(&op)?;
                    Kind::Source(Some(Box::new(move |send| {
                        status(xml.records(&mut |v| send(imported(v)?))?)
                    })))
                }
                "frommongo" => {
                    let query = crate::mongo::Query::parse(&op[1..])?;
                    Kind::Source(Some(Box::new(move |send| {
                        status(query.records(|v| send(imported(v)?))?)
                    })))
                }
                "fromps" | "fromtcpdump" => {
                    let process = op[0] == "fromps";
                    let flags = op[1..].to_vec();
                    Kind::Source(Some(Box::new(move |send| {
                        let emit = |v| send(imported(v)?);
                        let result = if process {
                            crate::processes::records(&flags, false, emit)
                        } else {
                            crate::pcap::records(&flags, false, emit)
                        };
                        status(result?.ok_or_else(|| io::Error::other("invalid source options"))?)
                    })))
                }
                "fromarchive" => {
                    let src = crate::fromarchive::Source::from_args(&op[1..]).ok()?;
                    Kind::Source(Some(Box::new(move |send| {
                        crate::fromarchive::records(src, &mut |row| send(row.clone()))
                    })))
                }
                "fromdb" => {
                    let db = crate::database::Database::parse(&op, false)?.sqlite_source()?;
                    Kind::Source(Some(Box::new(move |send| db.rows(send))))
                }
                "fromjsonarray" => {
                    let import = crate::array::Import::parse(&op)?.stdin_only()?;
                    Kind::Source(Some(Box::new(move |send| import.rows(send))))
                }
                "tochart" => {
                    if !crate::chart::input_files(&op[1..]).ok()?.is_empty() {
                        return None;
                    }
                    Kind::Files(op[1..].to_vec())
                }
                "togdgraph" | "tognuplot" => {
                    if !crate::graph::Graph::parse(&op[0], &op[1..])?
                        .input_files()
                        .is_empty()
                    {
                        return None;
                    }
                    Kind::Files(op[1..].to_vec())
                }
                "toarrow" | "toparquet" => {
                    crate::columnar::Options::parse(&op[1..], true, op[0] == "toarrow").ok()?;
                    Kind::Files(op[1..].to_vec())
                }
                "todb" => {
                    crate::database::Database::parse(&op, false)?.sqlite_sink()?;
                    Kind::Files(op.clone())
                }
                "toindex" | "tofiles" | "tojsonl" => Kind::Files(op[1..].to_vec()),
                "validate" if op.iter().any(|s| s.split('=').next() == Some("--rejects")) => {
                    Kind::Deferred(op.clone())
                }
                "sort" => Kind::Sort(Sort::parse(&op[1..])?, Vec::new()),
                "multiplex" => Kind::Group(Box::new(Aggregate::multiplex_rows(&op[1..])?)),
                "collate" => {
                    let mut agg = Aggregate::parse(&op[1..])?;
                    if !last {
                        agg.collect_rows();
                    }
                    Kind::Group(Box::new(agg))
                }
                "totable" => Kind::Table(Box::new(Bulk::parse(&op)?.stdin_only()?)),
                "tojsonarray" if op.len() == 1 => Kind::Array(false),
                "tojsonarray" => return None,
                _ => Kind::Callback(ordered::parse(&op)?),
            };
            stages.push(Stage {
                name: op.remove(0),
                kind,
                bytes: Vec::new(),
                rows: Vec::new(),
            });
        }
        Some(Self::Ordered(stages))
    }
    pub(super) fn run(self, out: &mut (impl Write + Send)) -> io::Result<i32> {
        match self {
            Self::Columns(reader, plan, live) => columns::parallel(reader, plan, live, out),
            Self::Scalar(plan, args) => plan.run(&args, out),
            Self::Project(plan) => Ok(reduce::execute(*plan, out)?.unwrap_or_default()),
            Self::Ordered(stages) => run(stages, out),
        }
    }
}

type Producer = Box<dyn FnOnce(&mut dyn FnMut(Row) -> io::Result<()>) -> io::Result<()>>;
// Only CSV resets the header and quote state between files. The other
// text readers see one continuous stream, including buffered EOF records.
fn named_input(
    mut parser: Operation,
    paths: Vec<String>,
    key: Option<String>,
    csv_options: Option<Vec<String>>,
) -> Option<Producer> {
    let count = paths.len();
    if count == 0 {
        return None;
    }
    let csv = csv_options.is_some();
    let mut files = Vec::new();
    for name in paths {
        if name == "-" || !std::path::Path::new(&name).is_file() {
            return None;
        }
        files.push((File::open(&name).ok()?, name));
    }
    Some(Box::new(move |send| {
        let mut line = Vec::new();
        let mut bytes = Vec::new();
        let mut rows = Vec::new();
        let mut label = String::from("NONE");
        for (index, (file, name)) in files.into_iter().enumerate() {
            if csv && index != 0 {
                parser = crate::delimited::parse("fromcsv", csv_options.as_ref().unwrap()).unwrap();
            }
            let mut reader = BufReader::with_capacity(128 * 1024, file);
            if reader.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
                reader.consume(3);
            }
            loop {
                line.clear();
                let eof = reader.read_until(10, &mut line)? == 0;
                if eof && !csv && index + 1 < count {
                    break;
                }
                if !eof && key.is_some() && label != name {
                    label.clone_from(&name);
                }
                let data = if csv {
                    &line[..]
                } else {
                    line.strip_suffix(b"\n").unwrap_or(&line)
                };
                let mut port = Port {
                    bytes: &mut bytes,
                    input: None,
                    rows: Some(&mut rows),
                };
                let flow = parser((!eof).then_some(data), &mut port)
                    .ok_or_else(|| io::Error::other(format!("invalid input in {name}")))?;
                for mut row in rows.drain(..) {
                    if let Some(key) = &key {
                        crate::files::set_filename(&mut row, key, &label)
                            .ok_or_else(|| io::Error::other("invalid filename key"))?;
                    }
                    send(row)?;
                }
                if let Flow::Exit(code) = flow {
                    status(code)?;
                    break;
                }
                if eof {
                    break;
                }
            }
        }
        Ok(())
    }))
}

enum Kind {
    Source(Option<Producer>),
    Columns(Option<columns::Reader>),
    Files(Vec<String>),
    Transform(Box<crate::extensions::Transform>),
    Deferred(Vec<String>),
    Callback(Operation),
    Table(Box<Bulk>),
    Sort(Sort, Vec<Row>),
    Group(Box<Aggregate>),
    Array(bool),
}
pub(super) struct Stage {
    name: String,
    kind: Kind,
    bytes: Vec<u8>,
    rows: Vec<Row>,
}

enum Input<'a> {
    Line(&'a [u8]),
    Record(Row),
    Extension(serde_json::Value),
    End,
}

struct Output<'a, W> {
    writer: &'a mut W,
    file: Option<&'a mut dyn FnMut(Row) -> io::Result<()>>,
}
impl<W: Write> Write for Output<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.writer.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}
fn feed(
    stages: &mut [Stage],
    input: Input<'_>,
    out: &mut Output<'_, impl Write>,
) -> io::Result<Flow> {
    let input = match input {
        Input::Record(row)
            if matches!(stages.first().map(|s| &s.kind), Some(Kind::Transform(_))) =>
        {
            Input::Extension(object(Value::Object(row))?)
        }
        other => other,
    };
    let Some((stage, tail)) = stages.split_first_mut() else {
        if let Input::Record(row) = input {
            crate::value::write_row(out, &row)?;
            writeln!(out)?;
        }
        return Ok(Flow::Next);
    };
    let mut flow = Flow::Next;
    stage.bytes.clear();
    match (&mut stage.kind, input) {
        (Kind::Transform(transform), Input::Extension(value)) => {
            let value = transform.apply(value)?;
            match tail.first_mut().map(|stage| &mut stage.kind) {
                None => crate::extensions::write(&value, out)?,
                // tojsonarray copies the preceding command's lines verbatim.
                Some(Kind::Array(seen)) => {
                    out.write_all(if *seen { b"," } else { b"[" })?;
                    *seen = true;
                    crate::extensions::write(&value, out)?;
                }
                Some(Kind::Transform(_)) => {
                    let mut value = value;
                    crate::extensions::normalize(&mut value)?;
                    return feed(tail, Input::Extension(value), out);
                }
                Some(_) => stage.rows.push(from_object(value, true)?),
            }
        }
        (Kind::Transform(_), Input::End) => {
            if crate::extensions::exit() != 0 {
                return Ok(Flow::Exit(1));
            }
        }
        (Kind::Files(_), Input::Record(row)) => out.file.as_mut().unwrap()(row)?,
        (Kind::Files(_) | Kind::Source(_) | Kind::Columns(_), Input::End) => (),
        (Kind::Callback(op), input) => {
            let (line, row) = match input {
                Input::Line(line) => (Some(line), None),
                Input::Record(row) => (Some(&b""[..]), Some(row)),
                Input::End => (None, None),
                Input::Extension(_) => unreachable!(),
            };
            let mut port = Port {
                bytes: &mut stage.bytes,
                input: row,
                rows: (!tail.is_empty()).then_some(&mut stage.rows),
            };
            flow = op(line, &mut port).ok_or_else(|| {
                io::Error::other(format!("{}: invalid input or expression", stage.name))
            })?;
            if port.input.is_some() {
                return Err(io::Error::other(format!(
                    "{} did not consume a record",
                    stage.name
                )));
            }
        }
        (Kind::Array(seen), Input::Record(row)) => {
            out.write_all(if *seen { b"," } else { b"[" })?;
            *seen = true;
            crate::value::write_row(out, &row)?;
            writeln!(out)?;
        }
        (Kind::Array(seen), Input::End) => out.write_all(if *seen { b"]\n" } else { b"[]\n" })?,
        (Kind::Sort(_, rows), Input::Record(row)) => rows.push(row),
        (Kind::Sort(sort, rows), Input::End) => {
            sort.order_rows(rows)?;
            stage.rows = std::mem::take(rows);
        }
        (Kind::Table(table), Input::Record(row)) => {
            table.push_tagged(&row, None, &mut stage.bytes)?
        }
        (Kind::Group(agg), Input::Record(row)) => {
            agg.push(&row, out)?;
            stage.rows = agg.take_rows();
        }
        (Kind::Group(agg), Input::End) => stage.rows = std::mem::take(agg).finish_rows(out)?,
        (Kind::Table(_), Input::End) => (),
        _ => return Err(io::Error::other("unexpected byte input to a record stage")),
    }
    if !stage.bytes.is_empty() {
        if !tail.is_empty() {
            return Err(io::Error::other(format!(
                "{} emitted non-record data",
                stage.name
            )));
        }
        out.write_all(&stage.bytes)?;
    }
    for mut row in stage.rows.drain(..) {
        if !tail.is_empty() {
            Plan::reread(&mut row, None)
                .ok_or_else(|| io::Error::other("invalid computed field"))?;
        }
        if let exit @ Flow::Exit(_) = feed(tail, Input::Record(row), out)? {
            return Ok(exit);
        }
    }
    Ok(flow)
}

fn run(mut stages: Vec<Stage>, writer: &mut (impl Write + Send)) -> io::Result<i32> {
    // Validators with a rejects file create it only after commitment.
    for stage in &mut stages {
        if let Kind::Deferred(args) = &stage.kind {
            stage.kind =
                Kind::Callback(ordered::parse(args).ok_or_else(|| {
                    io::Error::other("invalid validator options or rejects file")
                })?);
        }
    }
    let last = stages.last().unwrap();
    let Kind::Files(flags) = &last.kind else {
        return drive(stages, &mut Output { writer, file: None });
    };
    let flags = flags.clone();
    // Only the final destination sees serialized bytes. Index and shard
    // writers validate and store those exact bytes, as in standalone mode.
    match last.name.as_str() {
        "tochart" => crate::chart::render(&flags, writer, |_, emit| {
            let mut first = true;
            drive(
                stages,
                &mut Output {
                    writer: &mut io::sink(),
                    file: Some(&mut |row| {
                        let native = first.then(|| row.clone());
                        first = false;
                        emit(object(Value::Object(row))?, native)
                    }),
                },
            )
        }),
        "togdgraph" | "tognuplot" => {
            let graph = crate::graph::Graph::parse(&last.name, &flags)
                .ok_or_else(|| io::Error::other("invalid graph options"))?;
            if !graph.available() {
                return Ok(1);
            }
            graph.render_rows(writer, |emit| {
                drive(
                    stages,
                    &mut Output {
                        writer: &mut io::sink(),
                        file: Some(emit),
                    },
                )
            })
        }
        "toarrow" | "toparquet" => {
            let ipc = last.name == "toarrow";
            let options = crate::columnar::Options::parse(&flags, true, ipc)
                .map_err(crate::columnar::io_error)?;
            binary_sink(stages, writer, options, ipc)
        }
        "todb" => crate::database::Database::parse(&flags, false)
            .and_then(|db| db.sqlite_sink())
            .ok_or_else(|| io::Error::other("invalid SQLite destination"))?
            .store(|emit| {
                drive(
                    stages,
                    &mut Output {
                        writer,
                        file: Some(emit),
                    },
                )
            }),
        "tofiles" => crate::tofiles::run_with(&flags, |emit| {
            drive(
                stages,
                &mut Output {
                    writer,
                    file: Some(emit),
                },
            )
        }),
        "toindex" => crate::toindex::run_with(&flags, |emit| {
            drive(
                stages,
                &mut Output {
                    writer,
                    file: Some(&mut |row| {
                        let mut bytes = Vec::new();
                        crate::value::write_row(&mut bytes, &row)?;
                        emit(String::from_utf8(bytes).map_err(io::Error::other)?)
                    }),
                },
            )
        }),
        _ => crate::shards::run_with(&flags, |emit| {
            drive(
                stages,
                &mut Output {
                    writer,
                    file: Some(&mut |row| {
                        let mut bytes = Vec::new();
                        crate::value::write_row(&mut bytes, &row)?;
                        emit(bytes)
                    }),
                },
            )
        }),
    }
}
// The columnar writers pull rows for schema inference and batching.
// Bound the queue and require an explicit EOF before atomic publication.
fn binary_sink(
    stages: Vec<Stage>,
    writer: &mut (impl Write + Send),
    options: crate::columnar::Options,
    ipc: bool,
) -> io::Result<i32> {
    use crate::columnar::{self, Input};
    std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Option<columnar::Row>>(256);
        let task =
            std::thread::Builder::new().spawn_scoped(scope, move || -> columnar::Result<()> {
                let rows = std::iter::from_fn(move || match rx.recv() {
                    Ok(Some(row)) => Some(Ok(row)),
                    Ok(None) => None,
                    Err(_) => Some(Err("aborted record stream".into())),
                })
                .fuse();
                let input = Input::from_rows(rows, &options)?;
                if ipc {
                    crate::ipc::write_batches(&options, input, writer)
                } else {
                    crate::parquet_io::write_batches(&options, input)
                }
            })?;
        let code = drive(
            stages,
            &mut Output {
                writer: &mut io::sink(),
                file: Some(&mut |row| {
                    let serde_json::Value::Object(row) = object(Value::Object(row))? else {
                        unreachable!()
                    };
                    tx.send(Some(row))
                        .map_err(|_| io::Error::other("columnar writer stopped"))
                }),
            },
        );
        if matches!(code, Ok(0)) {
            let _ = tx.send(None);
        }
        drop(tx);
        let res = task
            .join()
            .map_err(|_| io::Error::other("columnar writer failed"))?;
        if let Err(e) = res {
            if e.to_string() != "aborted record stream" {
                return Err(columnar::io_error(e));
            }
        }
        code
    })
}
fn drive(mut stages: Vec<Stage>, out: &mut Output<'_, impl Write>) -> io::Result<i32> {
    let (head, tail) = stages.split_first_mut().unwrap();
    let mut exit = None;
    let mut deliver = |row, out: &mut Output<'_, _>| {
        if let Flow::Exit(code) = feed(tail, Input::Record(row), out)? {
            exit = Some(code);
            return Err(crate::status_error(code));
        }
        Ok(())
    };
    let result = match &mut head.kind {
        Kind::Columns(src) => src.take().unwrap()(&mut |batch| {
            columns::rows(batch, &mut |row| deliver(row, out))?;
            // StreamReader may block for the next batch while the
            // producer is waiting for this batch's output.
            out.flush()
        }),
        Kind::Source(src) => src.take().unwrap()(&mut |mut row| {
            Plan::reread(&mut row, None)
                .ok_or_else(|| io::Error::other("invalid source record"))?;
            deliver(row, out)
        }),
        _ => {
            let code = read(&mut stages, out)?;
            if code != 0 {
                return Ok(code);
            }
            Ok(())
        }
    };
    match exit {
        Some(0) => (),
        Some(code) => return Ok(code),
        None => result?,
    }
    while !stages.is_empty() {
        if let Flow::Exit(code) = feed(&mut stages, Input::End, out)? {
            if code != 0
                && !(code == 1
                    && stages.len() > 1
                    && matches!(stages[0].name.as_str(), "grep" | "substream"))
            {
                return Ok(code);
            }
        }
        if let Kind::Table(table) = stages.remove(0).kind {
            table.finish(out)?;
        }
    }
    Ok(0)
}

fn read(mut stages: &mut [Stage], out: &mut Output<'_, impl Write>) -> io::Result<i32> {
    let stdin = io::stdin();
    let ready = parallel::readiness(&stdin);
    let mut input = BufReader::with_capacity(128 * 1024, stdin.lock());
    if input.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
        input.consume(3);
    }
    if source(&stages[0].name) {
        let csv = stages[0].name == "fromcsv";
        let mut line = Vec::new();
        loop {
            before_line(&input, out)?;
            line.clear();
            if input.read_until(10, &mut line)? == 0 {
                break;
            }
            let bytes = if csv {
                &line[..]
            } else {
                line.strip_suffix(b"\n").unwrap_or(&line)
            };
            if let Flow::Exit(code) = feed(&mut stages, Input::Line(bytes), out)? {
                if code != 0 {
                    return Ok(code);
                }
                break;
            }
        }
    } else {
        // Extension commands use insertion-ordered objects, unlike the
        // sorted Row used by ordinary native record operations.
        let extension = matches!(stages[0].kind, Kind::Transform(_));
        let output = std::cell::RefCell::new(&mut *out);
        let result = parallel::scope(
            crate::jobs::threads(),
            None,
            parallel::STRIDE,
            || (),
            |_, data, batch: &mut Vec<Option<Input<'static>>>| {
                batch.clear();
                batch.extend(data.split_inclusive(|b| *b == 10).map(|s| {
                    let line = s.strip_suffix(b"\n").unwrap_or(s);
                    if extension {
                        crate::extensions::json_value(line)
                            .ok()
                            .filter(|v| v.is_object())
                            .map(Input::Extension)
                    } else {
                        crate::bulk::quiet(line).map(Input::Record)
                    }
                }));
            },
            |pool| {
                pool.stream(
                    &mut input,
                    &ready,
                    vec![],
                    crate::jobs::grain(parallel::PIPE_PIECE),
                    |batch, data| {
                        let mut writer = output.borrow_mut();
                        for (row, line) in batch.drain(..).zip(data.split_inclusive(|b| *b == 10)) {
                            let line = line.strip_suffix(b"\n").unwrap_or(line);
                            if extension && row.is_none() {
                                if std::str::from_utf8(line).is_ok_and(|s| s.trim().is_empty()) {
                                    continue;
                                }
                                return Err(io::Error::other("malformed JSON record"));
                            }
                            let Some(row) = row.or_else(|| decode(line, false).map(Input::Record))
                            else {
                                return Ok(Verdict::Stop(crate::json::invalid(line, false)));
                            };
                            if let Flow::Exit(code) = feed(&mut stages, row, &mut **writer)? {
                                return Ok(Verdict::Stop(code));
                            }
                        }
                        Ok(Verdict::Next)
                    },
                    || output.borrow_mut().flush(),
                )
            },
        )?;
        if let Some(code) = result.status.filter(|v| *v != 0) {
            return Ok(code);
        }
    }
    Ok(0)
}
