//! Local Parquet IO. A manifest is the only publication point for partition updates.
use crate::columnar::{emit, projection, publish, Input, Options, Result};
use arrow_array::{
    Array, BooleanArray, Float64Array, Int64Array, RecordBatch, StringArray, UInt32Array,
};
use arrow_schema::DataType;
use arrow_select::{filter::filter_record_batch, take::take_record_batch};
use parquet::{
    arrow::{arrow_reader::ParquetRecordBatchReaderBuilder, ArrowWriter, ProjectionMask},
    basic::Compression,
    file::{properties::WriterProperties, statistics::Statistics},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
};

fn writer<'a>(
    file: &'a mut File,
    batch_rows: usize,
    schema: arrow_schema::SchemaRef,
) -> Result<ArrowWriter<&'a mut File>> {
    let props = WriterProperties::builder()
        .set_compression(Compression::SNAPPY)
        .set_max_row_group_row_count(Some(batch_rows))
        .build();
    Ok(ArrowWriter::try_new(file, schema, Some(props))?)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u8,
    partition: String,
    parts: BTreeMap<String, Vec<String>>,
}

fn load(path: &Path) -> Result<Manifest> {
    let manifest: Manifest = serde_json::from_reader(File::open(path)?)?;
    if manifest.version != 1 || manifest.partition.is_empty() || manifest.parts.is_empty() {
        return Err("invalid manifest".into());
    }
    for files in manifest.parts.values() {
        if files.is_empty() {
            return Err("empty partition".into());
        }
        for file in files {
            if !file.starts_with("part-")
                || !file.ends_with(".parquet")
                || file.contains(['/', '\\', ':'])
                || file.contains("..")
            {
                return Err("invalid part name".into());
            }
        }
    }
    Ok(manifest)
}

fn write_parts(dir: &Path, key: &str, input: &mut Input<'_>, batch_rows: usize) -> Result<()> {
    let column = input.schema.index_of(key)?;
    fs::create_dir_all(dir)?;
    let path = dir.join("manifest.json");
    let mut manifest = if path.try_exists()? {
        let prior = load(&path)?;
        if prior.partition != key {
            return Err("partition key does not match manifest".into());
        }
        prior
    } else {
        Manifest {
            version: 1,
            partition: key.to_owned(),
            parts: BTreeMap::new(),
        }
    };
    let mut updates = BTreeMap::<String, Vec<String>>::new();
    let mut staged = Vec::new();
    let mut row = 0usize;
    while let Some(batch) = input.next()? {
        let keys = batch.column(column);
        let mut groups = BTreeMap::<String, Vec<u32>>::new();
        for i in 0..batch.num_rows() {
            row += 1;
            if keys.is_null(i) {
                return Err(format!("row {row}: null partition key").into());
            }
            let name = match keys.data_type() {
                DataType::Int64 => format!(
                    "i:{}",
                    keys.as_any().downcast_ref::<Int64Array>().unwrap().value(i)
                ),
                DataType::Utf8 => format!(
                    "s:{}",
                    keys.as_any()
                        .downcast_ref::<StringArray>()
                        .unwrap()
                        .value(i)
                ),
                _ => {
                    return Err(
                        format!("row {row}: expected a string or integer partition key").into(),
                    )
                }
            };
            groups.entry(name).or_default().push(i as u32);
        }
        for (name, indices) in groups {
            let subset = take_record_batch(&batch, &UInt32Array::from(indices))?;
            let mut file = tempfile::Builder::new()
                .prefix("part-")
                .suffix(".parquet")
                .tempfile_in(dir)?;
            let mut out = writer(file.as_file_mut(), batch_rows, subset.schema())?;
            out.write(&subset)?;
            out.close()?;
            let part = file.into_temp_path();
            updates.entry(name).or_default().push(
                part.file_name()
                    .unwrap()
                    .to_str()
                    .ok_or("invalid part name")?
                    .into(),
            );
            staged.push(part);
        }
    }
    if updates.is_empty() {
        return Err("empty partition update".into());
    }
    manifest.parts.extend(updates);
    // Keep completed parts before committing the new manifest. A reader
    // holding the old snapshot may still need every superseded part.
    for path in staged {
        path.keep().map_err(|e| e.error)?;
    }
    publish(&path, true, |file| {
        serde_json::to_writer(file, &manifest)?;
        Ok(())
    })
}

#[derive(Clone, Copy)]
enum Op {
    Lt,
    Le,
    Eq,
    Ne,
    Ge,
    Gt,
}
impl Op {
    fn test<T: PartialOrd>(self, x: T, v: T) -> bool {
        match self {
            Self::Lt => x < v,
            Self::Le => x <= v,
            Self::Eq => x == v,
            Self::Ne => x != v,
            Self::Ge => x >= v,
            Self::Gt => x > v,
        }
    }
    fn possible<T: PartialOrd>(self, min: Option<&T>, max: Option<&T>, v: &T) -> bool {
        let (Some(lo), Some(hi)) = (min, max) else {
            return true;
        };
        if lo.partial_cmp(hi).is_none_or(|c| c.is_gt()) {
            return true;
        }
        match self {
            Self::Lt => lo < v,
            Self::Le => lo <= v,
            Self::Eq => lo <= v && v <= hi,
            // NaNs may be absent from both min and max.
            Self::Ne => true,
            Self::Ge => hi >= v,
            Self::Gt => hi > v,
        }
    }
}
enum Operand {
    I(i64),
    F(f64),
}
struct Predicate {
    name: String,
    op: Op,
    target: Operand,
}
impl Predicate {
    fn parse(schema: &arrow_schema::Schema, s: &str) -> Result<Self> {
        let terms: Vec<_> = s.split_whitespace().collect();
        let [field, op, text] = terms.as_slice() else {
            return Err("expected FIELD OP NUMBER".into());
        };
        let op = match *op {
            "<" => Op::Lt,
            "<=" => Op::Le,
            "=" => Op::Eq,
            "!=" => Op::Ne,
            ">=" => Op::Ge,
            ">" => Op::Gt,
            _ => return Err("invalid comparison".into()),
        };
        let target = match schema.field_with_name(field)?.data_type() {
            DataType::Int64 => Operand::I(text.parse()?),
            DataType::Float64 => {
                let n: f64 = text.parse()?;
                if !n.is_finite() {
                    return Err("non-finite operand".into());
                }
                Operand::F(n)
            }
            _ => return Err("predicate needs an i64 or f64 field".into()),
        };
        Ok(Self {
            name: field.to_string(),
            op,
            target,
        })
    }
    fn possible(&self, stats: Option<&Statistics>) -> bool {
        let Some(stats) = stats else { return true };
        if !stats.min_is_exact() || !stats.max_is_exact() {
            return true;
        }
        match (&self.target, stats) {
            (Operand::I(n), Statistics::Int64(s)) => self.op.possible(s.min_opt(), s.max_opt(), n),
            (Operand::F(n), Statistics::Double(s)) => self.op.possible(s.min_opt(), s.max_opt(), n),
            _ => true,
        }
    }
    fn filter(&self, batch: &RecordBatch) -> Result<RecordBatch> {
        let col = batch
            .column_by_name(&self.name)
            .ok_or("missing predicate column")?;
        let mask: BooleanArray = match self.target {
            Operand::I(n) => col
                .as_any()
                .downcast_ref::<Int64Array>()
                .unwrap()
                .iter()
                .map(|x| x.map(|v| self.op.test(v, n)))
                .collect(),
            Operand::F(n) => col
                .as_any()
                .downcast_ref::<Float64Array>()
                .unwrap()
                .iter()
                .map(|x| x.map(|v| self.op.test(v, n)))
                .collect(),
        };
        Ok(filter_record_batch(batch, &mask)?)
    }
}

pub(crate) fn parts(path: &Path) -> Result<Vec<PathBuf>> {
    let manifest = load(&path.join("manifest.json"))?;
    let mut parts = Vec::new();
    for file in manifest.parts.values().flatten() {
        let part = path.join(file);
        if !part.symlink_metadata()?.is_file() {
            return Err("expected a regular part".into());
        }
        parts.push(part);
    }
    Ok(parts)
}

fn read_file(file: &Path, opt: &Options, out: &mut impl Write) -> Result<()> {
    let builder = ParquetRecordBatchReaderBuilder::try_new(File::open(file)?)?;
    batches(builder, opt, |batch| emit(out, batch))
}
pub(crate) fn batches(
    mut builder: ParquetRecordBatchReaderBuilder<File>,
    opt: &Options,
    mut send: impl FnMut(&arrow_array::RecordBatch) -> Result<()>,
) -> Result<()> {
    let mut roots = projection(builder.schema(), &opt.keys)?;
    let predicate = opt
        .filter
        .as_ref()
        .map(|s| Predicate::parse(builder.schema(), s))
        .transpose()?;
    if let Some(ref p) = predicate {
        let root = builder.schema().index_of(&p.name)?;
        if !roots.contains(&root) {
            roots.push(root)
        }
        let desc = builder.parquet_schema();
        let leaf = (0..desc.num_columns())
            .find(|i| desc.get_column_root_idx(*i) == root)
            .ok_or("missing predicate column")?;
        let keep = builder
            .metadata()
            .row_groups()
            .iter()
            .enumerate()
            .filter_map(|(i, group)| p.possible(group.column(leaf).statistics()).then_some(i))
            .collect();
        builder = builder.with_row_groups(keep);
    }
    let mask = ProjectionMask::roots(builder.parquet_schema(), roots);
    let reader = builder.with_projection(mask).build()?;
    for batch in reader {
        let mut batch = batch?;
        if let Some(ref p) = predicate {
            batch = p.filter(&batch)?;
        }
        let order = projection(&batch.schema(), &opt.keys)?;
        send(&batch.project(&order)?)?;
    }
    Ok(())
}

pub(crate) fn write_batches(options: &Options, mut input: Input<'_>) -> Result<()> {
    let path = PathBuf::from(options.path.as_ref().unwrap());
    if let Some(key) = &options.partition {
        return write_parts(&path, key, &mut input, options.batch);
    }
    publish(&path, options.replace, |file| {
        let mut out = writer(file, options.batch, input.schema.clone())?;
        while let Some(batch) = input.next()? {
            out.write(&batch)?;
            out.flush()?;
        }
        out.close()?;
        Ok(())
    })
}

pub fn run(write: bool, args: &[String]) -> Result<()> {
    let options = Options::parse(args, write, false)?;
    let path = PathBuf::from(options.path.as_ref().unwrap());
    if write {
        let input = Input::new(io::stdin().lock(), &options)?;
        write_batches(&options, input)
    } else {
        let mut out = BufWriter::new(io::stdout().lock());
        if path.is_dir() {
            for part in parts(&path)? {
                read_file(&part, &options, &mut out)?;
            }
        } else {
            read_file(&path, &options, &mut out)?
        }
        out.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds_are_conservative() {
        let (lo, hi) = (2_i64, 5_i64);
        for op in [Op::Lt, Op::Le, Op::Eq, Op::Ne, Op::Ge, Op::Gt] {
            for n in 0..=7 {
                if (lo..=hi).any(|v| op.test(v, n)) {
                    assert!(op.possible(Some(&lo), Some(&hi), &n))
                }
                assert!(op.possible(None, Some(&hi), &n));
            }
        }
        assert!(!Op::Gt.possible(Some(&lo), Some(&hi), &hi));
    }
}
