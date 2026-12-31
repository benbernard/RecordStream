//! Compile a typed accessor once per column and batch. The source only
//! reads the first IPC stream header after the group commits.
use super::*;
use crate::columnar::{io_error, projection, Options};
use arrow_array::{
    cast::AsArray, downcast_dictionary_array, downcast_run_array, types::*, Array, ArrayRef,
    RecordBatch, RecordBatchReader,
};
use arrow_cast::display::{ArrayFormatter, FormatOptions};
use arrow_schema::DataType;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;

type Cell<'a> = Box<dyn Fn(usize) -> io::Result<Value> + 'a>;

fn number(raw: &[u8]) -> io::Result<Value> {
    crate::json::number_token(raw, false).ok_or(io::ErrorKind::InvalidData.into())
}

fn fields<'a>(
    schema: &arrow_schema::Fields,
    columns: &'a [ArrayRef],
) -> io::Result<Vec<(String, Cell<'a>)>> {
    schema
        .iter()
        .zip(columns)
        .map(|(f, c)| Ok((f.name().clone(), cell(c.as_ref())?)))
        .collect()
}

fn record(cols: &[(String, Cell<'_>)], i: usize) -> io::Result<Row> {
    cols.iter()
        .map(|(k, get)| Ok((k.clone(), get(i)?)))
        .collect()
}

fn cell(a: &dyn Array) -> io::Result<Cell<'_>> {
    use DataType::*;
    macro_rules! list {
        ($array:expr, $range:expr) => {{
            let list = $array;
            let get = cell(list.values().as_ref())?;
            Box::new(move |i| {
                let range: std::ops::Range<usize> = ($range)(list, i);
                Ok(Value::Array(range.map(&get).collect::<io::Result<_>>()?))
            })
        }};
    }
    macro_rules! float {
        ($t:ty $(,$method:ident)?) => {{
            let values = a.as_primitive::<$t>();
            Box::new(move |i| {
                let n = values.value(i)$(.$method())?;
                if n.is_finite() { number(lexical_core::write(n,&mut [0;128])) } else {Ok(Value::Null)}
            })
        }};
    }
    let get: Cell<'_> = match a.data_type() {
        Null => Box::new(|_| Ok(Value::Null)),
        Boolean => Box::new(|i| Ok(a.as_boolean().value(i).into())),
        Utf8 => Box::new(|i| Ok(a.as_string::<i32>().value(i).into())),
        LargeUtf8 => Box::new(|i| Ok(a.as_string::<i64>().value(i).into())),
        Utf8View => Box::new(|i| Ok(a.as_string_view().value(i).into())),
        Int64 => Box::new(|i| Ok(a.as_primitive::<Int64Type>().value(i).into())),
        Int32 => Box::new(|i| Ok(i64::from(a.as_primitive::<Int32Type>().value(i)).into())),
        Float16 => float!(Float16Type, to_f32),
        Float32 => float!(Float32Type),
        Float64 => float!(Float64Type),
        Struct(names) => {
            let cols = fields(names, a.as_struct().columns())?;
            Box::new(move |i| Ok(Value::Object(record(&cols, i)?)))
        }
        List(_) => list!(
            a.as_list::<i32>(),
            |v: &arrow_array::ListArray, i: usize| v.value_offsets()[i] as usize
                ..v.value_offsets()[i + 1] as usize
        ),
        LargeList(_) => list!(
            a.as_list::<i64>(),
            |v: &arrow_array::LargeListArray, i: usize| v.value_offsets()[i] as usize
                ..v.value_offsets()[i + 1] as usize
        ),
        ListView(_) => list!(
            a.as_list_view::<i32>(),
            |v: &arrow_array::ListViewArray, i| v.value_offset(i) as usize
                ..(v.value_offset(i) + v.value_size(i)) as usize
        ),
        LargeListView(_) => list!(
            a.as_list_view::<i64>(),
            |v: &arrow_array::LargeListViewArray, i| v.value_offset(i) as usize
                ..(v.value_offset(i) + v.value_size(i)) as usize
        ),
        FixedSizeList(_, _) => list!(
            a.as_fixed_size_list(),
            |v: &arrow_array::FixedSizeListArray, i| v.value_offset_at(i)
                ..v.value_offset_at(i) + v.value_length() as usize
        ),
        Dictionary(_, _) => downcast_dictionary_array! {
            a => {
                let get = cell(a.values().as_ref())?;
                Box::new(move |i| get(a.key(i).ok_or(io::ErrorKind::InvalidData)?)) as Cell<'_>
            },
            _ => unreachable!()
        },
        RunEndEncoded(_, _) => downcast_run_array! {
            a => {
                let get = cell(a.values().as_ref())?;
                Box::new(move |i| get(a.get_physical_index(i))) as Cell<'_>
            },
            _ => unreachable!()
        },
        Map(_, _) => {
            let map = a.as_map();
            if !matches!(map.keys().data_type(), Utf8 | LargeUtf8 | Utf8View)
                || map.keys().null_count() != 0
                || map.entries().null_count() != 0
            {
                return Err(io::Error::other("expected non-null string map keys"));
            }
            let key = cell(map.keys().as_ref())?;
            let value = cell(map.values().as_ref())?;
            Box::new(move |i: usize| {
                let mut row = Row::new();
                for j in map.value_offsets()[i]..map.value_offsets()[i + 1] {
                    let Value::String(k) = key(j as usize)? else {
                        return Err(io::ErrorKind::InvalidData.into());
                    };
                    row.insert(k, value(j as usize)?);
                }
                Ok(Value::Object(row))
            })
        }
        t if t.is_integer() || t.is_decimal() => {
            let fmt = ArrayFormatter::try_new(a, &FormatOptions::new().with_display_error(true))
                .map_err(io::Error::other)?;
            Box::new(move |i| number(fmt.value(i).to_string().as_bytes()))
        }
        t if t.is_temporal()
            || matches!(t, Binary | LargeBinary | BinaryView | FixedSizeBinary(_)) =>
        {
            let fmt = ArrayFormatter::try_new(a, &FormatOptions::new().with_display_error(true))
                .map_err(io::Error::other)?;
            Box::new(move |i| Ok(fmt.value(i).to_string().into()))
        }
        t => return Err(io::Error::other(format!("unsupported Arrow type {t}"))),
    };
    Ok(Box::new(move |i| {
        if a.is_null(i) {
            Ok(Value::Null)
        } else {
            get(i)
        }
    }))
}

pub(super) fn rows(
    batch: &RecordBatch,
    send: &mut dyn FnMut(Row) -> io::Result<()>,
) -> io::Result<()> {
    let cols = fields(batch.schema().fields(), batch.columns())?;
    for i in 0..batch.num_rows() {
        send(record(&cols, i)?)?;
    }
    Ok(())
}

pub(super) type Reader =
    Box<dyn FnOnce(&mut dyn FnMut(&RecordBatch) -> io::Result<()>) -> io::Result<()>>;

fn ipc(
    reader: impl RecordBatchReader,
    opt: &Options,
    send: &mut dyn FnMut(&RecordBatch) -> io::Result<()>,
) -> io::Result<()> {
    let order = projection(&reader.schema(), &opt.keys).map_err(io_error)?;
    for batch in reader {
        let batch = batch
            .map_err(io::Error::other)?
            .project(&order)
            .map_err(io::Error::other)?;
        send(&batch)?;
    }
    Ok(())
}

pub(super) fn reader(args: &[String]) -> Option<Reader> {
    let arrow = args[0] == "fromarrow";
    let opt = Options::parse(&args[1..], false, arrow).ok()?;
    if arrow && opt.stream && opt.path.is_none() {
        return Some(Box::new(move |send| {
            let reader = arrow_ipc::reader::StreamReader::try_new(io::stdin().lock(), None)
                .map_err(io::Error::other)?;
            ipc(reader, &opt, send)
        }));
    }
    let path = std::path::Path::new(opt.path.as_ref()?);
    if arrow {
        let path = path.to_owned();
        Some(Box::new(move |send| {
            let file = File::open(path)?;
            if opt.stream {
                let reader = arrow_ipc::reader::StreamReader::try_new(BufReader::new(file), None)
                    .map_err(io::Error::other)?;
                ipc(reader, &opt, send)
            } else {
                let reader =
                    arrow_ipc::reader::FileReader::try_new(file, None).map_err(io::Error::other)?;
                ipc(reader, &opt, send)
            }
        }))
    } else {
        let paths = if path.is_dir() {
            crate::parquet_io::parts(path).ok()?
        } else {
            vec![path.to_owned()]
        };
        Some(Box::new(move |send| {
            for path in paths {
                let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(path)?)
                    .map_err(io::Error::other)?;
                crate::parquet_io::batches(reader, &opt, |batch| Ok(send(batch)?))
                    .map_err(io_error)?;
            }
            Ok(())
        }))
    }
}

// Keep each record batch shared and immutable. A worker reads a slice
// and only builds final stdout bytes. Drain in slice order and bound the
// number in flight so an early reader never leaves an unbounded backlog.
pub(super) fn parallel(
    read: Reader,
    plan: Plan,
    live: bool,
    out: &mut impl Write,
) -> io::Result<i32> {
    use std::sync::mpsc::{channel, Receiver, Sender};
    type Reply = io::Result<Vec<u8>>;
    type Work = (RecordBatch, Sender<Reply>);
    fn process(plan: &Plan, batch: &RecordBatch) -> Reply {
        let mut buf = Vec::new();
        rows(batch, &mut |row| {
            plan.apply_row(row, &mut buf).ok_or_else(|| {
                io::Error::other(
                    crate::json::take_operand_error().unwrap_or("invalid column expression"),
                )
            })
        })?;
        Ok(buf)
    }
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for _ in 0..crate::jobs::threads() {
            let (tx, rx) = channel::<Work>();
            let plan = &plan;
            std::thread::Builder::new()
                .stack_size(8 << 20)
                .spawn_scoped(scope, move || {
                    for (batch, send) in rx {
                        if send.send(process(plan, &batch)).is_err() {
                            break;
                        }
                    }
                })?;
            workers.push(tx);
        }
        let mut emitted = false;
        let mut write = |buf: Vec<u8>| {
            emitted |= !buf.is_empty();
            out.write_all(&buf)?;
            if live {
                out.flush()?;
            }
            Ok::<_, io::Error>(())
        };
        let mut pending = std::collections::VecDeque::<Receiver<Reply>>::new();
        let mut index = 0;
        let flush = |rx: Receiver<Reply>| rx.recv().map_err(io::Error::other)?;
        read(&mut |batch| {
            let mut start = 0;
            if !plan.bound() {
                let cols = fields(batch.schema().fields(), batch.columns())?;
                let mut buf = Vec::new();
                while start < batch.num_rows() && !plan.bound() {
                    plan.apply_row(record(&cols, start)?, &mut buf)
                        .ok_or_else(|| {
                            io::Error::other(
                                crate::json::take_operand_error()
                                    .unwrap_or("invalid column expression"),
                            )
                        })?;
                    start += 1;
                    if buf.len() >= 131072 {
                        write(std::mem::take(&mut buf))?;
                    }
                }
                write(buf)?;
            }
            while start < batch.num_rows() {
                let n = 1024.min(batch.num_rows() - start);
                let (tx, rx) = channel();
                workers[index]
                    .send((batch.slice(start, n), tx))
                    .map_err(|_| io::Error::other("column worker stopped"))?;
                index = (index + 1) % workers.len();
                pending.push_back(rx);
                start += n;
                if pending.len() >= workers.len() * 2 {
                    write(flush(pending.pop_front().unwrap())?)?;
                }
            }
            if live {
                for rx in pending.drain(..) {
                    write(flush(rx)?)?;
                }
            }
            Ok(())
        })?;
        for rx in pending {
            write(flush(rx)?)?;
        }
        Ok(i32::from(
            !emitted && matches!(plan.actions.last(), Some(Action::Grep(..))),
        ))
    })
}
