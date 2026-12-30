//! File arguments shared by command execution, cached results and export.
//! This pass never opens a path, loads a program or contacts a service.
use super::*;

#[derive(Default)]
pub struct Inputs {
    // Empty means stdin. An explicit '-' interleaves stdin with other files.
    pub(super) sources: Vec<String>,
    // A lookup affects the result without replacing the incoming stream.
    lookup: Option<String>,
    // Program source and database files are not JSON records.
    additional: Vec<String>,
    // The command reads its own input, a URL or an archive, not the stream.
    own_input: bool,
}

impl Inputs {
    pub fn reads_stream(&self) -> bool {
        (!self.own_input && self.sources.is_empty()) || self.sources.iter().any(|s| s == "-")
    }

    pub fn records(&self) -> impl Iterator<Item = &String> {
        self.lookup
            .iter()
            .chain(self.sources.iter().filter(|s| *s != "-"))
    }

    pub fn paths(&self) -> impl Iterator<Item = &String> {
        self.records().chain(&self.additional)
    }
}

fn join_table(options: &[String]) -> Option<String> {
    let mut it = options.iter();
    let mut keys = 0;
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--lang" | "-l" | "--operation" | "--filename-key" | "--fk" => {
                it.next()?;
            }
            s if s.starts_with('-') => {}
            _ if keys < 2 => keys += 1,
            _ => return Some(arg.clone()),
        }
    }
    None
}

pub fn file_operands(cfg: &V) -> io::Result<Inputs> {
    let mut inputs = Inputs::default();
    if cfg["external"] == true {
        return Ok(inputs);
    }
    let (op, args) = leaf_operation(cfg, |_, _| {});
    let grouped = cfg["operationName"] == "multiplex";
    let mut words = if grouped {
        let mut child = vec![op.to_owned()];
        child.extend(args.iter().map(|a| text(a).to_owned()));
        child
    } else {
        argv(cfg)
    };
    if matches!(
        op,
        "grep" | "xform" | "eval" | "assert" | "annotate" | "generate"
    ) {
        // Never normalize -E here. That would consume a snippet file even
        // when only showing a preview or checking an old session.
        if let Some(rest) = crate::arguments::fast_options(&words[1..]) {
            words.truncate(1);
            words.extend(rest);
        }
        let files = crate::snippets::Runner::input_files(&words, &mut inputs.additional);
        if !grouped {
            inputs.sources = files.unwrap_or_default();
        }
        return Ok(inputs);
    }
    let bad_args = || {
        invalid(format!(
            "recs: invalid arguments for {op}\n{} {}",
            name(cfg),
            arguments(cfg)
        ))
    };
    // The compatibility parser inserts '--' before rejected options. Count
    // separators rather than word positions because --key=-- can split.
    let markers = |words: &[String]| {
        words
            .iter()
            .flat_map(|s| s.split('='))
            .filter(|s| *s == "--")
            .count()
    };
    let before = markers(&words);
    crate::arguments::normalize(&mut words);
    if markers(&words) > before {
        return Err(bad_args());
    }
    if grouped && op != "join" {
        // The child consumes a group, not positional input files.
        return Ok(inputs);
    }
    match op {
        "fromcsv" => {
            let mut rest = &words[1..];
            while let Some((flag, tail)) = rest.split_first() {
                rest = match flag.as_str() {
                    "--header" | "--strict" => tail,
                    "-f" | "--field" | "--keys" | "--key" | "-k" | "-d" | "--delim" | "--quote"
                    | "--escape" | "--filename-key" | "--fk" => {
                        tail.get(1..).ok_or_else(bad_args)?
                    }
                    s if s.starts_with('-') && s != "-" => return Err(bad_args()),
                    _ => {
                        inputs.sources = rest.to_vec();
                        break;
                    }
                };
            }
        }
        "fromjsonarray" => {
            inputs.sources = crate::array::Import::parse(&words)
                .ok_or_else(bad_args)?
                .input_files();
        }
        "expandjson" | "parsedate" | "fromxls" => {
            inputs.sources = crate::extensions::input_files(op, &words[1..])?;
        }
        // The observations are a second input beside the stream, as a
        // join table is. asofjoin takes exactly one such file, last.
        "asofjoin" => {
            let file = words[1..]
                .last()
                .filter(|s| !s.starts_with('-'))
                .ok_or_else(bad_args)?;
            inputs.lookup = Some(file.clone());
        }
        // An archive replaces the stream and is not a file of records.
        "fromarchive" => {
            let file = words[1..]
                .last()
                .filter(|s| !s.starts_with('-'))
                .ok_or_else(bad_args)?;
            inputs.additional.push(file.clone());
            inputs.own_input = true;
        }
        "tochart" => inputs.sources = crate::chart::input_files(&words[1..])?,
        "tognuplot" | "togdgraph" => {
            inputs.sources = crate::graph::Graph::parse(op, &words[1..])
                .ok_or_else(bad_args)?
                .input_files();
        }
        "fromxml" | "fromatomfeed" => {
            for source in crate::xml::Xml::parse(&words)
                .ok_or_else(bad_args)?
                .input_sources()
            {
                if let Some(path) = source.strip_prefix("file:") {
                    inputs.sources.push(path.to_owned());
                } else if source.starts_with("http://") || source.starts_with("https://") {
                    inputs.own_input = true;
                } else {
                    return Err(invalid("Use file:PATH or a URL for an XML source"));
                }
            }
        }
        "todb" | "fromdb" => {
            // A todb destination is not an input. SQLite's --dbfile ends
            // option parsing, so never mistake a trailing flag for a path.
            let db = crate::database::Database::parse(&words, false)
                .ok_or_else(|| invalid(format!("Invalid arguments for {op}")))?;
            let (files, sqlite) = db.input_files();
            if files.iter().any(|f| f.starts_with('-') && f != "-") {
                return Err(invalid("Unexpected option after the database connection. Put options first or use ./-file."));
            }
            inputs.sources = files;
            inputs.additional.extend(sqlite);
        }
        "fromtcpdump" => {
            // Unlike the other readers the packet parser opens each
            // capture while parsing its arguments. Skip only its two flags.
            let mut it = words[1..].iter();
            while let Some(arg) = it.next() {
                match arg.as_str() {
                    "--data" => {}
                    "--filename-key" | "--fk" => {
                        it.next().ok_or_else(bad_args)?;
                    }
                    s if s.starts_with('-') => return Err(bad_args()),
                    _ => inputs.sources.push(arg.clone()),
                }
            }
        }
        _ => {
            let options = if let Some((prefix, files, _)) = crate::arguments::sources(&words) {
                if !grouped {
                    inputs.sources = files;
                }
                prefix
            } else {
                words
            };
            if op == "join" {
                inputs.lookup = Some(join_table(&options[1..]).ok_or_else(bad_args)?);
            }
        }
    }
    Ok(inputs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_and_code_do_not_replace_the_stream() {
        for (line, stream, names) in [
            ("join id id t", true, vec!["t"]),
            (
                "join --left --operation fn id id t - records",
                true,
                vec!["t", "records"],
            ),
            ("join --fk origin id id t a b", false, vec!["t", "a", "b"]),
            ("multiplex -k id recs-join a b t", true, vec!["t"]),
            (
                "grep -E formula.js - late",
                true,
                vec!["late", "formula.js"],
            ),
            (
                "grep --snippet-file=read.js only",
                false,
                vec!["only", "read.js"],
            ),
            ("substream --begin 'r.get(1)' data", false, vec!["data"]),
            ("substream -b s -e e - data", true, vec!["data"]),
            ("parsedate -E -k date -o field - a", true, vec!["a"]),
            ("asofjoin --time t -f p obs", true, vec!["obs"]),
            ("fromarchive logs.zip", false, vec!["logs.zip"]),
        ] {
            let files = file_operands(&parse_stage(line).unwrap()).unwrap();
            assert_eq!(files.reads_stream(), stream, "{line}");
            assert_eq!(files.paths().collect::<Vec<_>>(), names, "{line}");
        }
    }

    #[test]
    fn only_input_paths_are_tracked() {
        for (line, expected) in [
            ("fromxml --element item file:data", vec!["data"]),
            ("fromatomfeed --max 1 file:feed", vec!["feed"]),
            ("fromxml --element item https://example.invalid", vec![]),
            ("fromxls --sheet S --field k workbook", vec!["workbook"]),
            ("fromtcpdump --data --fk name trace", vec!["trace"]),
            ("fromjsonarray --key=x a b", vec!["a", "b"]),
            ("expandjson -k x - file --recursive", vec!["file"]),
            ("parsedate --key=x --output=out file -F '%Y'", vec!["file"]),
            (
                "tochart --key=k --output-file out.svg a --title=title",
                vec!["a"],
            ),
            (
                "tognuplot --dump-to-screen -k series --file out.png - extra",
                vec!["extra"],
            ),
            ("togdgraph --png-file out -k k a b", vec!["a", "b"]),
            (
                "fromdb --table reports --dbfile data.sqlite",
                vec!["data.sqlite"],
            ),
            (
                "todb --table reports --dbfile out.sqlite - file",
                vec!["file"],
            ),
            ("todb --sqlite db table", vec![]),
            ("explorer --match-json file '1'", vec![]),
            ("asofjoin --time t --by h --field p obs", vec!["obs"]),
            ("fromarchive --match '*.jsonl' logs.zip", vec!["logs.zip"]),
            ("!join a b file", vec![]),
        ] {
            let inputs = file_operands(&parse_stage(line).unwrap()).unwrap();
            assert_eq!(inputs.paths().collect::<Vec<_>>(), expected, "{line}");
        }
    }
}
