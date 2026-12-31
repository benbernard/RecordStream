//! Shell exports and previews use the same native text emitters. Each
//! invocation owns its header state, including across named inputs.
use super::*;
use crate::ordered::{self, Flow};
use std::io::Write;

fn renderer(op: &str, args: &[V]) -> bool {
    match op {
        "tocsv" | "tohtml" | "toprettyprint" => true,
        "totable" => {
            let mut words = vec![op.to_owned()];
            words.extend(args.iter().map(|a| text(a).to_owned()));
            crate::arguments::normalize(&mut words);
            let opts = crate::arguments::sources(&words)
                .map(|(opts, _, _)| opts)
                .unwrap_or(words);
            crate::text::InferredTable::parse(&opts[1..]).is_some()
        }
        _ => false,
    }
}

fn leaf_index(cfg: &V) -> Option<usize> {
    let mut index = 0;
    let (op, args) = leaf_operation(cfg, |prefix, _| index += prefix.len() + 1);
    (cfg["external"] != true && renderer(op, args)).then_some(index)
}

pub(super) fn config_from_args(args: &[String]) -> io::Result<V> {
    let (op, args) = args
        .split_first()
        .ok_or_else(|| invalid("Expected an output operation"))?;
    let cfg = config(op, args);
    if leaf_index(&cfg).is_none() {
        return Err(invalid(
            "Expected tocsv, tohtml, toprettyprint or totable without a key list",
        ));
    }
    Ok(cfg)
}

// A chain or multiplex must identify the child as a text sink. Use the
// native printer's record interface there. Shell commands can also use
// the standalone renderer's filename and stdin handling.
pub fn invocation(cfg: &V, chain: bool) -> Vec<String> {
    let mut args = argv(cfg);
    if let Some(i) = leaf_index(cfg) {
        if chain {
            // A multiplex leaf has already been normalized by argv. For
            // an ordinary stage, expand aliases and --key=... before
            // handing the options to the in-process printer.
            if i == 0 {
                crate::arguments::normalize(&mut args);
            }
            let rendered = if i == 0 {
                "toprettyprint"
            } else {
                "recs-toprettyprint"
            };
            let name = args[i].trim_start_matches("recs-").to_owned();
            args.splice(i..=i, [rendered.into(), "--render".into(), name]);
        } else {
            args.splice(0..0, ["explorer".into(), "--render".into()]);
        }
    }
    args
}

pub fn run(args: &[String]) -> io::Result<i32> {
    let cfg = config_from_args(args)?;
    file_operands(&cfg)?;
    let bad = || invalid(format!("Invalid arguments for {}", name(&cfg)));
    let mut out = io::BufWriter::new(io::stdout().lock());
    if cfg["operationName"] == "multiplex" {
        let group = invocation(&cfg, true);
        let group = crate::bulk::Bulk::parse(&group).ok_or_else(bad)?;
        let status = group.read(io::stdin(), &mut out)?;
        out.flush()?;
        return Ok(status);
    }
    let mut args = args.to_vec();
    crate::arguments::normalize(&mut args);
    let (options, paths, _) = crate::arguments::sources(&args).unwrap_or((args, vec![], None));
    let status = if options[0] == "totable" {
        let mut table = crate::text::InferredTable::parse(&options[1..]).ok_or_else(bad)?;
        let status = feed(&options, paths, |line, _| table.push(line), &mut out)?;
        if status == 0 {
            table.finish(&mut out)?;
        }
        status
    } else {
        let op = crate::text::render(&options).ok_or_else(bad)?;
        feed(&options, paths, op, &mut out)?
    };
    out.flush()?;
    Ok(status)
}

fn feed(
    options: &[String],
    mut paths: Vec<String>,
    mut op: impl FnMut(Option<&[u8]>, &mut ordered::Port) -> Option<Flow>,
    out: &mut impl Write,
) -> io::Result<i32> {
    if paths.is_empty() {
        paths.push("-".into());
    }
    for (i, path) in paths.iter().enumerate() {
        let input: Box<dyn io::Read + Send> = if path == "-" {
            Box::new(io::stdin())
        } else {
            Box::new(
                std::fs::File::open(path)
                    .map_err(|e| invalid(format!("Cannot open {path}: {e}")))?,
            )
        };
        // End the renderer once even when several files feed the same
        // stage. In particular, don't close an HTML table at each EOF.
        let mut stopped = false;
        let status = ordered::resume_named(
            |line, buf| {
                if line.is_none() && i + 1 < paths.len() {
                    return Some(Flow::Next);
                }
                let flow = op(line, buf)?;
                stopped = matches!(flow, Flow::Exit(_));
                Some(flow)
            },
            options,
            out,
            input,
            path,
        )?;
        if stopped || status != 0 {
            return Ok(status);
        }
    }
    Ok(0)
}
