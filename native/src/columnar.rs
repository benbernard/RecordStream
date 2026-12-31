//! Shared bounded conversion between JSON objects and nullable Arrow batches.
use arrow_array::{ArrayRef, BooleanArray, Float64Array, Int64Array, RecordBatch, StringArray};
use arrow_schema::{DataType, Field, Schema, SchemaRef};
use serde_json::{Map, Value};
use std::{
    io::{self, BufRead, Write},
    path::Path,
    sync::Arc,
};
use tempfile::NamedTempFile;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub(crate) type Row = Map<String, Value>;

#[derive(Default)]
pub struct Options {
    pub path: Option<String>,
    pub keys: Vec<String>,
    pub batch: usize,
    pub schema: Option<String>,
    pub replace: bool,
    pub stream: bool,
    pub partition: Option<String>,
    pub filter: Option<String>,
}

impl Options {
    pub fn parse(args: &[String], write: bool, ipc: bool) -> Result<Self> {
        let mut opt = Self {
            batch: 4096,
            ..Self::default()
        };
        let mut replace_parts = false;
        let mut positional = false;
        let mut seen = std::collections::HashSet::new();
        let mut iter = args.iter();
        while let Some(token) = iter.next() {
            let (flag, inline) = token
                .split_once('=')
                .filter(|_| token.starts_with("--"))
                .map_or((token.as_str(), None), |(k, v)| (k, Some(v)));
            let mut value = || {
                inline
                    .or_else(|| iter.next().map(String::as_str))
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| format!("missing value for {flag}"))
            };
            if positional || !flag.starts_with('-') {
                if token.is_empty() || opt.path.replace(token.clone()).is_some() {
                    return Err("expected one filename".into());
                }
                continue;
            }
            if !matches!(flag, "--key" | "-k") && !seen.insert(flag) {
                return Err(format!("duplicate option {flag}").into());
            }
            match flag {
                "--" if inline.is_none() => positional = true,
                "--key" | "-k" if !write => {
                    for key in value()?.split(',') {
                        if key.is_empty() || opt.keys.iter().any(|k| k == key) {
                            return Err("invalid or duplicate projection".into());
                        }
                        opt.keys.push(key.into());
                    }
                }
                "--batch-rows" if write => {
                    opt.batch = value()?.parse()?;
                    if !(1..=1048576).contains(&opt.batch) {
                        return Err("invalid batch size".into());
                    }
                }
                "--schema" if write => opt.schema = Some(value()?.into()),
                "--replace" if write && inline.is_none() => opt.replace = true,
                "--stream" if ipc && inline.is_none() => opt.stream = true,
                "--partition" if write && !ipc => opt.partition = Some(value()?.into()),
                "--replace-partitions" if write && !ipc && inline.is_none() => replace_parts = true,
                "--where" if !write && !ipc => opt.filter = Some(value()?.into()),
                _ => return Err(format!("unknown option {token}").into()),
            }
        }
        if opt.stream && write && (opt.replace || opt.path.is_some()) {
            return Err("stream output requires stdout".into());
        }
        if !opt.stream && opt.path.is_none() {
            return Err("expected a file".into());
        }
        if replace_parts != opt.partition.is_some() || replace_parts && opt.replace {
            return Err("use --partition with --replace-partitions only".into());
        }
        Ok(opt)
    }
}

fn explicit(spec: &str) -> Result<SchemaRef> {
    let mut fields = Vec::<Field>::new();
    for item in spec.split(',') {
        let (name, kind) = item.split_once(':').ok_or("expected NAME:TYPE")?;
        if name.is_empty() || fields.iter().any(|f| f.name() == name) {
            return Err("invalid or duplicate field name".into());
        }
        let ty = match kind {
            "i64" => DataType::Int64,
            "f64" => DataType::Float64,
            "bool" => DataType::Boolean,
            "string" => DataType::Utf8,
            _ => return Err(format!("unsupported type {kind}").into()),
        };
        fields.push(Field::new(name, ty, true));
    }
    Ok(Arc::new(Schema::new(fields)))
}

fn infer(rows: &[Row]) -> Result<SchemaRef> {
    use DataType::*;
    let mut fields = Vec::<(String, DataType)>::new();
    for (i, row) in rows.iter().enumerate() {
        for (name, v) in row {
            let ty = match v {
                Value::Null => Null,
                Value::Bool(_) => Boolean,
                Value::String(_) => Utf8,
                Value::Number(n) if n.is_i64() => Int64,
                // A wide integer is a double. `1e400` has no value.
                Value::Number(n) if n.as_f64().is_some() => Float64,
                _ => return Err(format!("row {}: unsupported value in {name}", i + 1).into()),
            };
            if let Some((_, prev)) = fields.iter_mut().find(|(n, _)| n == name) {
                match (&*prev, &ty) {
                    (Null, _) => *prev = ty,
                    (Int64, Float64) | (Float64, Int64) => *prev = Float64,
                    (_, Null) => {}
                    (a, b) if a == b => {}
                    _ => return Err(format!("row {}: conflicting type for {name}", i + 1).into()),
                }
            } else {
                fields.push((name.clone(), ty))
            }
        }
    }
    if fields.is_empty()
        || fields
            .iter()
            .any(|(name, ty)| name.is_empty() || *ty == Null)
    {
        return Err("cannot infer schema, supply --schema".into());
    }
    Ok(Arc::new(Schema::new(
        fields
            .into_iter()
            .map(|(n, t)| Field::new(n, t, true))
            .collect::<Vec<_>>(),
    )))
}

pub struct Input<'a> {
    lines: Box<dyn Iterator<Item = Result<Row>> + 'a>,
    rows: Vec<Row>,
    start: usize,
    size: usize,
    pub schema: SchemaRef,
}
impl<'a> Input<'a> {
    pub fn new(reader: impl BufRead + 'a, opt: &Options) -> Result<Self> {
        Self::from_rows(
            reader.lines().enumerate().map(|(i, line)| {
                let row =
                    serde_json::from_str(&line?).map_err(|e| format!("row {}: {e}", i + 1))?;
                Ok(row)
            }),
            opt,
        )
    }
    pub(crate) fn from_rows(
        rows: impl Iterator<Item = Result<Row>> + 'a,
        opt: &Options,
    ) -> Result<Self> {
        let mut lines = Box::new(rows);
        let rows = lines.by_ref().take(opt.batch).collect::<Result<Vec<_>>>()?;
        let schema = match &opt.schema {
            Some(spec) => explicit(spec)?,
            None => infer(&rows)?,
        };
        Ok(Self {
            lines,
            rows,
            start: 1,
            size: opt.batch,
            schema,
        })
    }
    pub fn next(&mut self) -> Result<Option<RecordBatch>> {
        if self.rows.is_empty() {
            self.rows = self.lines.by_ref().take(self.size).collect::<Result<_>>()?;
        }
        if self.rows.is_empty() {
            return Ok(None);
        }
        let rows = std::mem::take(&mut self.rows);
        for (i, row) in rows.iter().enumerate() {
            for (k, v) in row {
                let Some((_, field)) = self.schema.column_with_name(k) else {
                    return Err(format!("row {}: unexpected field {k}", self.start + i).into());
                };
                if !v.is_null()
                    && !match field.data_type() {
                        DataType::Int64 => v.is_i64(),
                        DataType::Float64 => v.as_f64().is_some(),
                        DataType::Boolean => v.is_boolean(),
                        DataType::Utf8 => v.is_string(),
                        _ => false,
                    }
                {
                    return Err(format!("row {}: conflicting type for {k}", self.start + i).into());
                }
            }
        }
        self.start += rows.len();
        let arrays = self
            .schema
            .fields()
            .iter()
            .map(|f| -> ArrayRef {
                let values = rows.iter().map(|r| r.get(f.name()).unwrap_or(&Value::Null));
                match f.data_type() {
                    DataType::Int64 => Arc::new(Int64Array::from_iter(values.map(Value::as_i64))),
                    DataType::Float64 => {
                        Arc::new(Float64Array::from_iter(values.map(Value::as_f64)))
                    }
                    DataType::Boolean => {
                        Arc::new(BooleanArray::from_iter(values.map(Value::as_bool)))
                    }
                    DataType::Utf8 => Arc::new(StringArray::from_iter(values.map(Value::as_str))),
                    _ => unreachable!(),
                }
            })
            .collect();
        Ok(Some(RecordBatch::try_new(self.schema.clone(), arrays)?))
    }
}

pub fn projection(schema: &Schema, keys: &[String]) -> Result<Vec<usize>> {
    let mut seen = std::collections::HashSet::new();
    if schema.fields().iter().any(|f| !seen.insert(f.name())) {
        return Err("duplicate column names".into());
    }
    if keys.is_empty() {
        return Ok((0..schema.fields().len()).collect());
    }
    keys.iter()
        .map(|k| schema.index_of(k).map_err(Into::into))
        .collect()
}

pub fn emit(out: &mut impl Write, batch: &RecordBatch) -> Result<()> {
    let mut writer: arrow_json::writer::LineDelimitedWriter<_> = arrow_json::WriterBuilder::new()
        .with_explicit_nulls(true)
        .build(out);
    writer.write(batch)?;
    writer.finish()?;
    Ok(())
}

pub fn publish(
    path: &Path,
    replace: bool,
    write: impl FnOnce(&mut std::fs::File) -> Result<()>,
) -> Result<()> {
    let mut temp = NamedTempFile::new_in(path.parent().unwrap_or_else(|| Path::new(".")))?;
    write(temp.as_file_mut())?;
    temp.as_file_mut().flush()?;
    if replace {
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    temp.as_file()
                        .set_permissions(std::fs::Permissions::from_mode(
                            meta.permissions().mode() & 0o777,
                        ))?;
                }
            }
            Ok(_) => return Err("expected a regular destination".into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        temp.persist(path).map_err(|err| err.error)?;
    } else {
        temp.persist_noclobber(path).map_err(|err| err.error)?;
    }
    Ok(())
}

pub fn help(doc: &str, command: &str) -> io::Result<()> {
    let prefix = format!("    Usage: recs {command} ");
    let section = doc
        .split("\n\n")
        .find(|p| p.starts_with(&prefix))
        .ok_or_else(|| io::Error::other("missing command help"))?;
    let mut out = io::stdout().lock();
    for line in section.lines() {
        writeln!(out, "{}", line.strip_prefix("    ").unwrap_or(line))?;
    }
    out.write_all(crate::jobs::HELP.as_bytes())
}

pub fn io_error(error: Box<dyn std::error::Error + Send + Sync>) -> io::Error {
    let mut cause: &dyn std::error::Error = error.as_ref();
    loop {
        if let Some(e) = cause.downcast_ref::<io::Error>() {
            return io::Error::new(e.kind(), error);
        }
        match cause.source() {
            Some(next) => cause = next,
            None => return io::Error::other(error),
        }
    }
}
