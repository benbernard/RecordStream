//! Project a chain's row operations into a stable sort or aggregate.
//! The workers read immutable layouts and the coordinator owns all
//! ordering, grouping, spill files and output.
use super::*;
use crate::{
    collate::Aggregate,
    sort::{Key, Keys, Sort},
};

pub(super) struct Reduction {
    before: Plan,
    sorts: Vec<(Sort, Keys, Vec<Action>)>,
    group: Option<Aggregate>,
}

pub(super) fn parse(args: &[String]) -> Option<Reduction> {
    let mut before = Vec::new();
    let mut sorts = Vec::new();
    let mut group = None;
    for stage in args.split(|s| s == "|") {
        let (cmd, flags) = stage.split_first()?;
        if group.is_some() {
            return None;
        }
        match cmd.strip_prefix("recs-")? {
            "sort" => {
                let op = Sort::parse(flags)?;
                let keys = op.projected_keys()?;
                sorts.push((op, keys, Vec::new()));
            }
            "collate" if simple_group(flags) => {
                group = Some(Aggregate::parse(flags)?);
            }
            cmd @ ("grep" | "xform") => {
                let step = snippet(cmd, flags, false)?;
                if let Some((_, _, after)) = sorts.last_mut() {
                    after.push(step)
                } else {
                    before.push(step)
                }
            }
            _ => return None,
        }
    }
    if sorts.is_empty() && group.is_none() || !args.iter().any(|s| s == "|") {
        return None;
    }
    Some(Reduction {
        before: Plan {
            actions: before,
            file: None,
            fast: false,
            typescript: false,
        },
        sorts,
        group,
    })
}

// No snippet callbacks or subcommands on a speculative path.
pub(super) fn simple_group(flags: &[String]) -> bool {
    flags.chunks_exact(2).remainder().is_empty()
        && flags.chunks_exact(2).all(|pair| match pair[0].as_str() {
            "-k" | "--key" => pair[1].split(',').all(key),
            "-a" | "--aggregator" => {
                let mut it = pair[1].split(',');
                let agg = it
                    .next()
                    .unwrap_or_default()
                    .rsplit('=')
                    .next()
                    .unwrap_or_default();
                match agg {
                    "ct" | "count" => it.next().is_none(),
                    "sum" | "min" | "max" | "first" | "last" => {
                        it.next().is_some_and(key) && it.next().is_none()
                    }
                    _ => false,
                }
            }
            _ => false,
        })
}

enum Item {
    Fields(usize, u64),
    Original(Key, usize, usize),
    Row(Row, usize, usize, Option<Vec<u8>>),
    Invalid(usize, usize, Option<&'static str>),
}

#[derive(Default)]
struct Batch {
    items: Vec<Item>,
    values: Vec<Value>,
}

impl Plan {
    // Slow path for the initial binding, changing layouts and nested rows.
    fn apply(&self, line: &[u8], original: &mut Option<Vec<u8>>) -> Option<Option<Row>> {
        let mut row = decode(line, false)?;
        // Coercing a scalar or array into a record can warn and invent a
        // key containing its address. Keep the first interpretation as
        // the sort input so it never happens again in sorted order.
        if line.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
            let mut input = Vec::new();
            crate::value::write_row(&mut input, &row).ok()?;
            *original = Some(input);
        }
        for step in &self.actions {
            let (Action::Grep(e, _) | Action::Xform(e)) = step else {
                return None;
            };
            let v = e.run(&mut row)?;
            if matches!(step, Action::Grep(_,inv) if truth(&v) == *inv) {
                return Some(None);
            }
            if e.dest().is_some() {
                Self::reread(&mut row, e.dest())?;
            }
        }
        Some(Some(row))
    }
}

fn original(sort: &mut Sort, key: Key, row: Option<Row>, line: &[u8]) -> io::Result<()> {
    sort.check_projected(row)?;
    let mut record = Vec::with_capacity(line.len() + 1);
    record.extend_from_slice(line);
    record.push(10);
    sort.insert(key, record)?;
    Ok(())
}

fn invalid(line: &[u8]) -> i32 {
    crate::json::invalid(line, false)
}

pub(crate) fn run(args: &[String], out: &mut impl Write) -> io::Result<Option<i32>> {
    let Some(plan) = parse(args) else {
        return Ok(None);
    };
    execute(plan, out)
}

pub(super) fn execute(plan: Reduction, out: &mut impl Write) -> io::Result<Option<i32>> {
    let Reduction {
        mut before,
        sorts,
        group,
    } = plan;
    let mut src =
        BufReader::with_capacity(128 * 1024, Box::new(io::stdin().lock()) as Box<dyn Read>);
    if src.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
        src.consume(3);
    }

    // Each sorter owns the original input slices, in the preceding
    // sort's order. Append only the scalar steps up to the next barrier.
    // The previously bound prefix can be reapplied without serializing
    // edited rows between the sorts or before the final aggregation.
    let mut after_empty = true;
    for (mut sort, keys, after) in sorts {
        if let Some(code) = project(&before, &mut src, Some((&mut sort, &keys)), None, out)? {
            return Ok(Some(code));
        }
        src = BufReader::with_capacity(128 * 1024, Box::new(sort.ordered_input()?));
        after_empty = after.is_empty();
        before.actions.extend(after);
    }
    if let Some(mut group) = group {
        if let Some(code) = project(&before, &mut src, None, Some(&mut group), out)? {
            return Ok(Some(code));
        }
        group.finish(out)?;
        return Ok(Some(0));
    }
    // A sort-only chain still needs the public row writer to canonicalize
    // whitespace and key order. Its plan has no user scalar action.
    if before.actions.is_empty() {
        before
            .actions
            .push(snippet("grep", &["1".into()], false).unwrap());
    }
    let mut ordered = src;
    let mut line = Vec::new();
    let mut progress = Progress::default();
    let mut cache = Worker::default();
    while !before.bound() {
        line.clear();
        if ordered.read_until(10, &mut line)? == 0 {
            break;
        }
        before.bind(&line);
        let chunk = before.chunk_into(&line, &mut cache, vec![], true);
        if let Some(code) = chunk.emit(out, &mut progress.emitted, false)? {
            return Ok(Some(code));
        }
    }
    let end = before.parallel_stream(vec![], &mut ordered, &|| Some(true), out, &mut progress)?;
    Ok(Some(end.status.unwrap_or_else(|| {
        i32::from(
            !progress.emitted
                && matches!(before.actions.last(), Some(Action::Grep(..)))
                && !after_empty,
        )
    })))
}

fn project(
    before: &Plan,
    src: &mut BufReader<Box<dyn Read>>,
    mut sort: Option<(&mut Sort, &Keys)>,
    mut group: Option<&mut Aggregate>,
    out: &mut impl Write,
) -> io::Result<Option<i32>> {
    let mut line = Vec::new();
    let mut pending = 0usize;
    loop {
        // The standalone stream reader binds on the complete object
        // lines in each block before processing its first non-object.
        // A short-circuited operand may stay unbound across many blocks.
        if !before.bound() && pending == 0 {
            let block = src.fill_buf()?;
            if let Some(last) = memchr::memrchr(10, block) {
                pending = last + 1;
                for input in block[..pending].split_inclusive(|&b| b == 10) {
                    before.bind(input);
                    if before.bound() {
                        break;
                    }
                }
            }
        }
        line.clear();
        if src.read_until(10, &mut line)? == 0 {
            break;
        }
        pending = pending.saturating_sub(line.len());
        let input = line.strip_suffix(b"\n").unwrap_or(&line);
        let mut stable = None;
        let Some(row) = before.apply(input, &mut stable) else {
            return Ok(Some(invalid(input)));
        };
        if let Some(row) = row {
            if let Some((sort, keys)) = &mut sort {
                let k = keys
                    .project(|name| row.get(name).cloned())
                    .ok_or(io::ErrorKind::InvalidData)?;
                original(sort, k, Some(row), stable.as_deref().unwrap_or(input))?;
            } else if let Some(group) = &mut group {
                group.push(&row, out)?;
            }
            if before.bound() {
                break;
            }
        }
    }
    let projection = group.as_deref().and_then(Aggregate::projection);
    let (mut store, keys) = match sort {
        Some((store, keys)) => (Some(store), Some(keys)),
        None => (None, None),
    };
    let work = |cache: &mut crate::flat::Cache, data: &[u8], batch: &mut Batch| {
        batch.items.clear();
        batch.values.clear();
        crate::json::take_operand_error();
        let mut start = 0;
        for end in memchr::memchr_iter(10, data).chain(std::iter::once(data.len())) {
            if start == data.len() {
                break;
            }
            let line = &data[start..end];
            let fast = cache.parse(line, false).and_then(|record| {
                before.visit(&record, |edits| {
                    let get = |name: &str| {
                        if let Some((_, v)) = edits.iter().find(|(k, _)| *k == name) {
                            Some(v.clone())
                        } else {
                            record.get(name)
                        }
                    };
                    if let Some(keys) = keys {
                        let k = keys.borrowed(get)?;
                        batch.items.push(Item::Original(k, start, end));
                    } else {
                        let mark = batch.values.len();
                        if !projection.as_ref()?.append(get, &mut batch.values) {
                            return None;
                        }
                        // Adjacent equal count keys have the same bucket.
                        // No clumper, eviction, incremental output or
                        // numeric accumulator is allowed in this shortcut.
                        if projection.as_ref()?.counts_only() {
                            if let Some(Item::Fields(prev, repeat)) = batch.items.last_mut() {
                                let next = &batch.values[mark..];
                                if next.iter().all(|v| {
                                    matches!(v, Value::String(_) | Value::Number(Number::Int(_)))
                                }) && batch.values[*prev..mark] == *next
                                {
                                    *repeat += 1;
                                    batch.values.truncate(mark);
                                    return Some(());
                                }
                            }
                        }
                        batch.items.push(Item::Fields(mark, 1));
                    }
                    Some(())
                })
            });
            if fast.is_none() {
                let mut stable = None;
                match before.apply(line, &mut stable) {
                    Some(Some(row)) => batch.items.push(Item::Row(row, start, end, stable)),
                    Some(None) => (),
                    None => {
                        batch.items.push(Item::Invalid(
                            start,
                            end,
                            crate::json::take_operand_error(),
                        ));
                        break;
                    }
                }
            }
            start = end + 1;
        }
    };
    let sink = |batch: &mut Batch, data: &[u8]| {
        for item in batch.items.drain(..) {
            match item {
                Item::Fields(i, repeat) => group.as_mut().unwrap().push_run(
                    projection.as_ref().unwrap(),
                    &batch.values[i..],
                    repeat,
                )?,
                Item::Original(key, start, end) => {
                    original(store.as_deref_mut().unwrap(), key, None, &data[start..end])?
                }
                Item::Row(row, start, end, stable) => {
                    if let Some(keys) = keys {
                        let k = keys
                            .project(|name| row.get(name).cloned())
                            .ok_or(io::ErrorKind::InvalidData)?;
                        original(
                            store.as_deref_mut().unwrap(),
                            k,
                            Some(row),
                            stable.as_deref().unwrap_or(&data[start..end]),
                        )?;
                    } else {
                        group.as_mut().unwrap().push(&row, out)?;
                    }
                }
                Item::Invalid(start, end, error) => {
                    if let Some(message) = error {
                        crate::json::operand_error(message);
                    }
                    return Ok(Verdict::Stop(invalid(&data[start..end])));
                }
            }
        }
        Ok(Verdict::Next)
    };
    let ended = parallel::scope(
        crate::jobs::threads(),
        None,
        parallel::STRIDE,
        crate::flat::Cache::default,
        work,
        |engine| {
            engine.stream(
                src,
                &|| Some(true),
                vec![],
                crate::jobs::grain(parallel::PIPE_PIECE),
                sink,
                || Ok(()),
            )
        },
    )?;
    Ok(ended.status)
}
