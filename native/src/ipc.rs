use crate::columnar::{emit, projection, publish, Input, Options, Result};
use arrow_array::RecordBatchReader;
use arrow_ipc::{
    reader::{FileReader, StreamReader},
    writer::{FileWriter, StreamWriter},
};
use std::{
    fs::File,
    io::{self, BufReader, BufWriter, Write},
    path::Path,
};

fn read(reader: impl RecordBatchReader, keys: &[String]) -> Result<()> {
    let columns = projection(&reader.schema(), keys)?;
    let mut out = BufWriter::new(io::stdout().lock());
    for batch in reader {
        emit(&mut out, &batch?.project(&columns)?)?;
    }
    out.flush()?;
    Ok(())
}

pub(crate) fn write_batches(
    options: &Options,
    mut input: Input<'_>,
    out: &mut impl Write,
) -> Result<()> {
    if options.stream {
        let mut writer = StreamWriter::try_new(&mut *out, &input.schema)?;
        while let Some(batch) = input.next()? {
            writer.write(&batch)?;
        }
        writer.finish()?;
        drop(writer);
        out.flush()?;
    } else {
        publish(
            Path::new(options.path.as_ref().unwrap()),
            options.replace,
            |file| {
                let mut writer = FileWriter::try_new(file, &input.schema)?;
                while let Some(batch) = input.next()? {
                    writer.write(&batch)?;
                }
                writer.finish()?;
                Ok(())
            },
        )?;
    }
    Ok(())
}

pub fn run(write: bool, args: &[String]) -> Result<()> {
    let options = Options::parse(args, write, true)?;
    if write {
        let input = Input::new(io::stdin().lock(), &options)?;
        write_batches(&options, input, &mut BufWriter::new(io::stdout().lock()))
    } else if options.stream {
        if let Some(path) = options.path {
            read(
                StreamReader::try_new(BufReader::new(File::open(path)?), None)?,
                &options.keys,
            )
        } else {
            read(
                StreamReader::try_new(io::stdin().lock(), None)?,
                &options.keys,
            )
        }
    } else {
        read(
            FileReader::try_new(File::open(options.path.unwrap())?, None)?,
            &options.keys,
        )
    }
}
