//! Accept only projected schemas we can reproduce exactly. Keep the
//! already-open file through commit. A stream on stdin cannot be probed.
use super::*;
use crate::columnar::{io_error, projection, Options};
use arrow_array::{
    Array, BooleanArray, Float64Array, Int64Array, RecordBatch, RecordBatchReader, StringArray,
};
use arrow_schema::{DataType, Schema};
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;

fn supported(schema: &Schema, options: &Options) -> Option<Vec<usize>> {
    let indices = projection(schema, &options.keys).ok()?;
    for &i in &indices {
        if !matches!(
            schema.field(i).data_type(),
            DataType::Int64 | DataType::Float64 | DataType::Utf8 | DataType::Boolean
        ) {
            return None;
        }
    }
    Some(indices)
}

fn rows(batch: &RecordBatch, send: &mut dyn FnMut(Row) -> io::Result<()>) -> io::Result<()> {
    let schema = batch.schema();
    for i in 0..batch.num_rows() {
        let mut row = Row::new();
        for (field, col) in schema.fields().iter().zip(batch.columns()) {
            let array = col.as_any();
            let value = if col.is_null(i) {
                Value::Null
            } else if let Some(v) = array.downcast_ref::<StringArray>() {
                v.value(i).into()
            } else if let Some(v) = array.downcast_ref::<BooleanArray>() {
                v.value(i).into()
            } else if let Some(v) = array.downcast_ref::<Int64Array>() {
                v.value(i).into()
            } else if let Some(v) = array.downcast_ref::<Float64Array>() {
                // Arrow's public JSON writer renders non-finite values as
                // null and uses lexical-core for the other float tokens.
                let x = v.value(i);
                if x.is_finite() {
                    crate::json::number_token(lexical_core::write(x, &mut [0; 128]), false)
                        .ok_or(io::ErrorKind::InvalidData)?
                } else {
                    Value::Null
                }
            } else {
                return Err(io::ErrorKind::InvalidData.into());
            };
            row.insert(field.name().clone(), value);
        }
        send(row)?;
    }
    Ok(())
}
fn ipc(reader: impl RecordBatchReader + 'static, opt: Options) -> Option<Producer> {
    let order = supported(&reader.schema(), &opt)?;
    Some(Box::new(move |send| {
        for batch in reader {
            let batch = batch
                .map_err(io::Error::other)?
                .project(&order)
                .map_err(io::Error::other)?;
            rows(&batch, send)?;
        }
        Ok(())
    }))
}
pub(super) fn source(args: &[String]) -> Option<Producer> {
    let arrow = args[0] == "fromarrow";
    let opt = Options::parse(&args[1..], false, arrow).ok()?;
    let path = std::path::Path::new(opt.path.as_ref()?);
    if !path.is_file() {
        return None;
    }
    let file = File::open(path).ok()?;
    if arrow {
        if opt.stream {
            ipc(
                arrow_ipc::reader::StreamReader::try_new(BufReader::new(file), None).ok()?,
                opt,
            )
        } else {
            ipc(
                arrow_ipc::reader::FileReader::try_new(file, None).ok()?,
                opt,
            )
        }
    } else {
        let reader = ParquetRecordBatchReaderBuilder::try_new(file).ok()?;
        supported(reader.schema(), &opt)?;
        Some(Box::new(move |send| {
            crate::parquet_io::batches(reader, &opt, |batch| Ok(rows(batch, send)?))
                .map_err(io_error)
        }))
    }
}
