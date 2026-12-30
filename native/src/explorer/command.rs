//! Parse an editable command without expanding variables, globs or shell code.
//! The same argv builder drives execution, previews and shell export.
use super::model::*;
use serde_json::{json, Value as V};
use std::io;

pub fn invalid(s: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, s.into())
}

// Split while quotes are still present. Splitting the result of shlex::split
// would confuse grep 'a|b', a literal "|" argument, and adjacent commands.
fn unquoted<'a>(line: &'a str, separators: &'static str) -> impl Iterator<Item = usize> + 'a {
    let (mut quote, mut escaped) = (None, false);
    line.char_indices().filter_map(move |(i, c)| {
        if escaped {
            escaped = false;
        } else if c == '\\' && quote != Some('\'') {
            escaped = true;
        } else if quote == Some(c) {
            quote = None;
        } else if quote.is_none() {
            if matches!(c, '\'' | '"') {
                quote = Some(c);
            } else if separators.contains(c) {
                return Some(i);
            }
        }
        None
    })
}

/// Only advance the picker on a delimiter outside the program name.
/// Keep the raw suffix for the argument editor, including a pasted pipe.
pub fn split_operation(query: &str) -> (&str, &str) {
    let line = query.trim_start();
    let end = unquoted(line, " \t|").next().unwrap_or(line.len());
    line.split_at(end)
}

pub fn segments(line: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    for i in unquoted(line, "|") {
        parts.push(line[start..i].trim());
        start = i + 1;
    }
    parts.push(line[start..].trim());
    parts
}

pub fn ends_pipe(line: &str) -> bool {
    line.ends_with('|') && segments(line).last() == Some(&"")
}

pub fn words(line: &str) -> io::Result<Vec<String>> {
    if line.contains('\0') {
        return Err(invalid("NUL in command"));
    }
    if unquoted(line, "<").any(|i| {
        (i == 0 || line[..i].ends_with(char::is_whitespace)) && !line[i + 1..].starts_with('=')
    }) {
        return Err(invalid(
            "Input redirection is shell syntax. Omit < FILE and supply FILE separately.",
        ));
    }
    shlex::split(line).ok_or_else(|| invalid("Unclosed quote or trailing backslash"))
}

pub fn config(name: &str, args: &[String]) -> V {
    let external = name.starts_with('!');
    let name = name.strip_prefix('!').unwrap_or(name);
    let mut cfg = json!({"operationName":name, "args":args, "enabled":true});
    if external {
        cfg["external"] = true.into();
    }
    cfg
}

pub fn parse_stage(segment: &str) -> io::Result<V> {
    let argv = words(segment)?;
    let args = if argv.first().is_some_and(|a| a == "recs") {
        &argv[1..]
    } else {
        &argv
    };
    let (name, args) = args
        .split_first()
        .ok_or_else(|| invalid("Empty stage in pipeline"))?;
    let name = name.strip_prefix("recs-").unwrap_or(name);
    if name.is_empty() || name == "!" || name.starts_with('-') {
        return Err(invalid("Expected an operation name"));
    }
    if name == "explorer" && args.first().is_some_and(|v| v == "--render") {
        return render::config_from_args(&args[1..]);
    }
    Ok(config(name, args))
}

pub fn parse(line: &str) -> io::Result<Vec<V>> {
    segments(line).into_iter().map(parse_stage).collect()
}

pub fn name(cfg: &V) -> String {
    format!(
        "{}{}",
        if cfg["external"] == true { "!" } else { "" },
        text(&cfg["operationName"])
    )
}

pub fn arguments(cfg: &V) -> String {
    shlex::try_join(list(&cfg["args"]).iter().map(text)).unwrap_or_default()
}

pub fn is_reader(cfg: &V) -> bool {
    cfg["external"] != true && text(&cfg["operationName"]).starts_with("from")
}

fn group_args(args: &[V]) -> Option<(Vec<String>, &[V])> {
    // Normalize the grouping options only. Just as in the standalone
    // CLI, --key=value and abbreviated flags consume their operands.
    let mut normalized = vec!["multiplex".to_owned()];
    normalized.extend(args.iter().map(|v| text(v).to_owned()));
    crate::arguments::normalize(&mut normalized);
    let mut prefix = Vec::new();
    let mut language = None;
    let mut domain_key = false;
    let mut rest = &normalized[1..];
    while let Some((arg, tail)) = rest.split_first() {
        match arg.as_str() {
            "--" => break,
            "-1" | "--adjacent" | "--cube" => {
                prefix.push(arg.clone());
                rest = tail;
            }
            "-k" | "--key" | "-K" | "--dlkey" | "-L" | "--line-key" | "--size" | "--sz" | "-n"
            | "--clumper" | "-c" | "--dlclumper" | "-C" | "--filename-key" | "--fk" => {
                let (operand, after) = tail.split_first()?;
                domain_key |= matches!(arg.as_str(), "-K" | "--dlkey" | "-C" | "--dlclumper");
                prefix.extend([arg.clone(), operand.clone()]);
                rest = after;
            }
            flag if !flag.starts_with('-') => break,
            flag => {
                // Leave duplicate or unknown options for the CLI to diagnose.
                let (name, inline) = flag
                    .split_once('=')
                    .map_or((flag, None), |(k, v)| (k, Some(v)));
                if !matches!(name, "--lang" | "-l") || language.is_some() {
                    return None;
                }
                rest = tail;
                language = Some(if let Some(value) = inline {
                    value
                } else {
                    let (value, after) = rest.split_first()?;
                    rest = after;
                    value.as_str()
                });
            }
        }
    }
    // Aggregate::parse expects its own language first, independent of
    // the child snippet. Only the prefix was normalized. The child
    // operands are still a verbatim suffix of the editable argument list.
    if let Some(lang) = language.or(domain_key.then_some("js")) {
        prefix.splice(0..0, ["--lang".into(), lang.into()]);
    }
    Some((prefix, &args[args.len().checked_sub(rest.len())?..]))
}

// Keep the original spelling editable. At execution and export time, turn
// "multiplex ... -- recs topn" (old help) and "... topn" (old sessions)
// into the native "... recs-topn". Never search inside option values or
// the child command's own operands for the stage boundary.
fn leaf_operation(cfg: &V, mut group: impl FnMut(Vec<String>, &str)) -> (&str, &[V]) {
    let mut name = text(&cfg["operationName"]);
    let mut args = list(&cfg["args"]);
    while name == "multiplex" && cfg["external"] != true {
        let Some((prefix, mut child)) = group_args(args) else {
            break;
        };
        for marker in ["--", "recs"] {
            if child.first().is_some_and(|v| v == marker) {
                child = &child[1..];
            }
        }
        let Some((command, rest)) = child.split_first() else {
            break;
        };
        let command = text(command);
        let op = command.strip_prefix("recs-").unwrap_or(command);
        if !known(op) {
            break;
        }
        group(prefix, op);
        name = op;
        args = rest;
    }
    (name, args)
}

pub fn text_output(cfg: &V) -> bool {
    if cfg["external"] == true {
        return false;
    }
    let (name, args) = leaf_operation(cfg, |_, _| {});
    match name {
        "topn" => false,
        "toptable" => !args.iter().any(|v| v == "--records" || v == "--recs"),
        "eval" => true,
        _ => name.starts_with("to"),
    }
}
pub fn bar_chart(cfg: &V) -> bool {
    if cfg["external"] == true || cfg["operationName"] != "tochart" {
        return false;
    }
    let mut args = list(&cfg["args"]).iter().map(text);
    while let Some(arg) = args.next() {
        match arg {
            "--dump-spec" => return false,
            "--type" if args.next() != Some("bar") => return false,
            _ if arg.starts_with("--type=") && arg != "--type=bar" => return false,
            _ => {}
        }
    }
    true
}

// These grouped operations consume a stream and write only their result.
// Collate additionally needs an argument check before automatic execution.
// Do not use the option normalizer on snippet stages here: it can read -E.
fn local_child(name: &str) -> bool {
    matches!(
        name,
        "collate"
            | "sort"
            | "topn"
            | "toptable"
            | "totable"
            | "tocsv"
            | "tohtml"
            | "toprettyprint"
            | "tojsonarray"
    )
}

// The Explorer has always used JS for unqualified snippets. Do not silently
// fall through to the compatibility CLI's default interpreter on export.
pub fn argv(cfg: &V) -> Vec<String> {
    let mut command = vec![text(&cfg["operationName"]).to_owned()];
    let (name, args) = leaf_operation(cfg, |prefix, child| {
        command.extend(prefix);
        command.push(format!("recs-{child}"));
    });
    let child_args = command.len();
    if cfg["external"] != true {
        if matches!(
            name,
            "grep"
                | "eval"
                | "xform"
                | "generate"
                | "annotate"
                | "assert"
                | "join"
                | "substream"
                | "collate"
        ) && !args.iter().any(|arg| {
            matches!(text(arg), "--lang" | "-l" | "--shell") || text(arg).starts_with("--lang=")
        }) {
            command.extend(["--lang".into(), "js".into()]);
        }
        if name == "fromps" && args.is_empty() {
            command.extend([
                "-k".into(),
                "pid,ppid,uid,fname,pctcpu,pctmem,rss,state".into(),
            ]);
        }
    }
    command.extend(args.iter().map(|v| text(v).to_string()));
    if child_args > 1 && local_child(name) {
        // The native CLI normalizes the outer command only. Use the
        // same spelling for e.g. --topn=1 when it belongs to a child.
        let mut nested = vec![name.to_owned()];
        nested.extend(command.split_off(child_args));
        crate::arguments::normalize(&mut nested);
        command.extend(nested.into_iter().skip(1));
    }
    command
}

mod inputs;
pub mod render;
pub use inputs::file_operands;

pub fn match_args(args: &[String]) -> io::Result<(&str, Option<V>)> {
    match args {
        [flag, key] if flag == "--match-missing" => Ok((key, None)),
        [flag, key, value] if flag == "--match-json" => {
            let value = crate::extensions::json_value(value.as_bytes())
                .map_err(|e| invalid(format!("Expected a JSON value: {e}")))?;
            Ok((key, Some(value)))
        }
        _ => Err(invalid(
            "Expected --match-json KEY JSON or --match-missing KEY",
        )),
    }
}

pub fn valid(cfg: &V) -> io::Result<()> {
    let name = text(&cfg["operationName"]);
    if name.is_empty() || name.contains('\0') || name.starts_with('-') {
        return Err(invalid("Expected an operation name"));
    }
    if cfg["external"] == true {
        return Ok(());
    }
    // Never launch the interactive program recursively as a stage.
    if name == "explorer" {
        return match_args(&argv(cfg)[1..]).map(|_| ());
    }
    if !known(name) || matches!(name, "help" | "story" | "examples" | "chain") || name.contains('/')
    {
        return Err(invalid(format!(
            "Unknown operation '{name}'. Press e then Ctrl+O to change it."
        )));
    }
    Ok(())
}

pub fn binary_reader(cfg: &V) -> bool {
    cfg["external"] != true && matches!(text(&cfg["operationName"]), "fromxls" | "fromtcpdump")
}

pub fn file_argument(cfg: &V) -> bool {
    // Multiplex treats everything after the child operation as that
    // operation's arguments, even a filename. Feed it via stdin instead.
    cfg["external"] != true
        && cfg["operationName"] != "multiplex"
        && (binary_reader(cfg)
            || list(&cfg["args"])
                .iter()
                .any(|a| matches!(text(a).split('=').next(), Some("--filename-key" | "--fk"))))
}

pub fn independent(cfg: &V) -> bool {
    cfg["external"] != true
        && matches!(
            text(&cfg["operationName"]),
            "fromps" | "fromdb" | "frommongo" | "fromatomfeed"
        )
}

// Collate's domain-language keys, clumpers and aggregators can evaluate
// snippets while parsing the command. Permit only the ordinary options
// whose operands are field names, native aggregators or numeric settings.
fn simple_collate(args: &[V]) -> bool {
    let mut it = args.iter().map(text);
    while let Some(arg) = it.next() {
        let (flag, inline) = arg
            .split_once('=')
            .map_or((arg, None), |(k, v)| (k, Some(v)));
        match flag {
            "--adjacent" | "-1" | "--cube" | "-i" | "--incremental" | "--bucket" | "--nobucket"
            | "--no-bucket"
                if inline.is_none() => {}
            "-k" | "--key" | "--k" | "-a" | "--a" | "--aggregator" | "-c" | "--clumper"
            | "--size" | "--sz" | "-n" | "--fk" | "--filename-key" | "--lang" | "-l" => {
                if inline.is_none() {
                    it.next();
                }
            }
            _ => return false,
        }
    }
    true
}

pub fn previewable(cfg: &V) -> bool {
    if cfg["external"] == true {
        return false;
    }
    // Only preview read-only, local transforms. Editing a field must not
    // launch a network client, run user code, or create an output file.
    let name = text(&cfg["operationName"]);
    let args = list(&cfg["args"]);
    if args.iter().any(|a| {
        let option = text(a).split('=').next();
        // parsedate writes --output into a record field, not a file.
        (matches!(option, Some("--output" | "-E")) && name != "parsedate")
            || matches!(
                option,
                Some(
                    "--output-file"
                        | "--filename"
                        | "--dlaggregator"
                        | "--dldeaggregator"
                        | "--snippet-file"
                        | "--shell"
                )
            )
    }) {
        return false;
    }
    match name {
        "explorer" => valid(cfg).is_ok(),
        "grep" | "xform" | "eval" => crate::arguments::fast_options(&argv(cfg)[1..]).is_some(),
        "collate" => simple_collate(args),
        "multiplex" => {
            let mut plain = true;
            let (child, operands) = leaf_operation(cfg, |flags, _| {
                plain &= !flags
                    .iter()
                    .any(|f| matches!(f.as_str(), "-K" | "--dlkey" | "-C" | "--dlclumper"));
            });
            plain && local_child(child) && (child != "collate" || simple_collate(operands))
        }
        "sort" | "toptable" | "totable" | "toprettyprint" | "tojsonarray" | "tocsv" | "tohtml"
        | "tochart" | "topn" | "fromcsv" | "fromsplit" | "fromre" | "fromkv" | "fromapache"
        | "fromjsonarray" | "frommultire" | "delta" | "expandjson" | "flatten"
        | "normalizetime" | "parsedate" | "stream2table" => true,
        _ => false,
    }
}

// A plain join needs no interpreter and can refresh a stale lookup.
// Keep sampling opt-in because a preview has to read the entire table.
// Only accept known bare switches here, never --operation or an alias.
pub fn replayable(cfg: &V) -> bool {
    if cfg["external"] != true && cfg["operationName"] == "join" {
        return list(&cfg["args"]).iter().map(text).all(|arg| {
            !arg.starts_with('-')
                || matches!(
                    arg,
                    "-" | "--"
                        | "--inner"
                        | "--outer"
                        | "--left"
                        | "--right"
                        | "--accumulate-right"
                        | "--filename-key"
                        | "--fk"
                        | "--lang"
                        | "-l"
                )
        });
    }
    previewable(cfg)
}

/// Export a runnable command from a compact projection of the current branch.
/// No history, UI state or cache payload is cloned.
pub fn export(s: &V, mode: &str) -> io::Result<String> {
    const HEADER: &str = "#!/usr/bin/env bash\n";
    let mut plan = snapshot(s);
    let mut input = s["inputs"][text(&s["activeInputId"])].clone();
    let mut required = Vec::new();
    let mut enabled = 0;
    let mut xml_filename = false;
    for id in path(s) {
        let cfg = &mut plan["stages"][text(id)]["config"];
        if cfg["enabled"] != true {
            continue;
        }
        valid(cfg)?;
        let files = file_operands(cfg)?;
        required.extend(files.paths().map(|f| escape(f)));
        let files_only = !files.reads_stream();
        cfg["discardPrevious"] = json!(enabled > 0 && (independent(cfg) || files_only));
        if enabled == 0 {
            if independent(cfg) || (files_only && !file_argument(cfg)) {
                input = json!({});
            } else if input["source"]["kind"] == "file" {
                input["source"]["redirect"] = json!(!file_argument(cfg));
                xml_filename = file_argument(cfg) && cfg["operationName"] == "fromxml";
            }
        }
        if mode == "chain"
            && (cfg["external"] == true
                || files.paths().next().is_some()
                || files_only
                || file_argument(cfg)
                || list(&cfg["args"]).iter().any(|v| v == "|")
                || matches!(
                    text(&cfg["operationName"]),
                    "explorer"
                        | "fromatomfeed"
                        | "fromdb"
                        | "frommongo"
                        | "fromxml"
                        | "fromxls"
                        | "fromps"
                        | "fromjsonarray"
                        | "fromtcpdump"
                        | "tochart"
                        | "togdgraph"
                        | "tognuplot"
                        | "parsedate"
                        | "expandjson"
                        | "todb"
                        | "tofiles"
                        | "toindex"
                        | "tojsonl"
                        | "fromarchive"
                        | "fromarrow"
                        | "toarrow"
                        | "fromparquet"
                        | "toparquet"
                ))
        {
            return Err(invalid(
                "Use the pipe script for this pipeline. A stage needs the standalone CLI.",
            ));
        }
        let args = render::invocation(cfg, mode == "chain");
        cfg["operationName"] = json!(args[0]);
        cfg["args"] = json!(args[1..]);
        if mode == "chain" {
            // The native chain parser treats bare names as external commands.
            // Keep the legacy model serializer usable for TS session callers.
            cfg["operationName"] = format!("recs-{}", text(&cfg["operationName"])).into();
        }
        enabled += 1;
    }
    if enabled == 0 {
        if let Some(file) = input["source"]["path"].as_str() {
            let cmd = format!("cat -- {}", escape(file));
            return Ok(if mode == "script" {
                format!("#!/usr/bin/env bash\n{cmd}\n")
            } else {
                cmd
            });
        }
    }
    // A redirect on the first command alone can fail while a later
    // collate still prints a count and returns success in a plain shell.
    // Check the main input together with any named stage inputs.
    if mode != "chain" && (enabled > 1 || input["source"]["redirect"] == false) {
        if let Some(file) = input["source"]["path"].as_str() {
            required.insert(0, escape(file));
        }
    }
    if xml_filename {
        // The XML reader's positional inputs are URIs, including when
        // Explorer passes the original filename for --filename-key.
        input["source"]["path"] = format!("file:{}", text(&input["source"]["path"])).into();
    }
    let mut pipeline = super::model::export(&plan, &input, mode);
    if let Some(records) = input["source"]["records"].as_array() {
        // A v1 stdin capture has no source file after the original process
        // exits. Use a fixed printf format, with every JSON row shell-quoted.
        let mut cmd = if records.is_empty() {
            ":".to_owned()
        } else {
            let args = records
                .iter()
                .map(|r| escape(&r.to_string()))
                .collect::<Vec<_>>();
            format!(r"printf '%s\n' {}", args.join(" "))
        };
        if enabled > 0 {
            cmd.push_str(" | ");
            cmd.push_str(
                pipeline
                    .strip_prefix(HEADER)
                    .unwrap_or(&pipeline)
                    .trim_end(),
            );
        }
        pipeline = if mode == "script" {
            format!("{HEADER}{cmd}\n")
        } else {
            cmd
        };
    }
    if !required.is_empty() {
        // Native readers can continue after an open failure. Check every
        // named input before the pipeline so a later total cannot hide it.
        // Keep exit in a subshell, even if a script is pasted at a prompt.
        let files = required.join(" ");
        let missing = r#"[ ! -r "$recs_input" ] || [ -d "$recs_input" ]"#;
        let report = r#"printf 'Cannot open %s\n' "$recs_input" >&2"#;
        if mode == "script" {
            let cmd = pipeline.strip_prefix(HEADER).unwrap_or(&pipeline);
            pipeline = format!(
                "{HEADER}(\nfor recs_input in {files}; do\n  if {missing}; then\n    {report}\n    exit 1\n  fi\ndone\n{cmd})\n"
            );
        } else {
            pipeline = format!("(for recs_input in {files}; do if {missing}; then {report}; exit 1; fi; done; {pipeline})");
        }
    }
    Ok(pipeline)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_names_keep_quoted_and_escaped_delimiters() {
        for name in [r#"!"a b|c""#, "!'a b|c'", r"!a\ b\|c"] {
            for suffix in ["", " arg", "\targ", "|recs sort"] {
                let command = format!("{name}{suffix}");
                assert_eq!(split_operation(&command), (name, suffix));
            }
            assert_eq!(words(name).unwrap(), ["!a b|c"]);
        }
        // While typing, an open quote should leave the picker active.
        let unfinished = "!'unfinished arguments |";
        assert_eq!(split_operation(unfinished), (unfinished, ""));
        assert!(words(unfinished).is_err());
    }

    #[test]
    fn quoted_pipe_is_data() {
        let s = parse(r#"recs sort -k 'a|b'|recs-tocsv --delim \| | grep "1 || 2""#).unwrap();
        assert_eq!(s.len(), 3);
        assert_eq!(s[0]["args"][1], "a|b");
        assert_eq!(s[1]["args"][1], "|");
        assert_eq!(s[2]["args"][0], "1 || 2");
        assert!(ends_pipe("x |"));
        assert!(!ends_pipe("x 'a|"));
        assert!(!ends_pipe(r"x \|"));
        assert!(parse("fromcsv --header < input.csv").is_err());
        assert!(parse("sort -k id <input.csv").is_err());
        assert!(parse(r"grep --lang fast '.x < 10' | sort -k \<").is_ok());
        for invalid in ["x |", "sort -k 'a", "recs", "a||b"] {
            assert!(parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn unqualified_scripts_and_generated_filters_have_explicit_languages() {
        assert_eq!(
            argv(&parse("grep 'r.x'").unwrap()[0]),
            ["grep", "--lang", "js", "r.x"]
        );
        assert_eq!(
            argv(&parse("grep -l fast '.x'").unwrap()[0]),
            ["grep", "-l", "fast", ".x"]
        );
        assert!(!previewable(&parse("!echo me").unwrap()[0]));
        assert!(valid(&parse("!head -1").unwrap()[0]).is_ok());
        assert!(valid(&parse("typo").unwrap()[0]).is_err());
    }

    #[test]
    fn multiplex_recognizes_only_the_child_position() {
        for child in [
            "-- recs topn",
            "-- recs-topn",
            "recs topn",
            "topn",
            "recs-topn",
        ] {
            let cmd = format!("multiplex --adjacent -k recs-tocsv {child} -n 1");
            let cfg = parse(&cmd).unwrap().remove(0);
            assert_eq!(
                argv(&cfg),
                [
                    "multiplex",
                    "--adjacent",
                    "-k",
                    "recs-tocsv",
                    "recs-topn",
                    "-n",
                    "1"
                ]
            );
            assert!(!text_output(&cfg));
            assert!(previewable(&cfg));
        }
        let nested = parse("multiplex -k x -- multiplex -k y recs-tocsv -k recs-topn").unwrap();
        assert_eq!(
            argv(&nested[0]),
            [
                "multiplex",
                "-k",
                "x",
                "recs-multiplex",
                "-k",
                "y",
                "recs-tocsv",
                "-k",
                "recs-topn"
            ]
        );
        assert!(text_output(&nested[0]));
        let program = parse("!multiplex -k x -- recs tocsv").unwrap();
        assert_eq!(
            argv(&program[0]),
            ["multiplex", "-k", "x", "--", "recs", "tocsv"]
        );
        assert!(!text_output(&program[0]));
    }

    #[test]
    fn reject_implicit_option_files_but_keep_quoted_values_and_paths() {
        let files = |line: &str| file_operands(&parse_stage(line).unwrap()).map(|f| f.sources);
        for line in [
            "sort --bad",
            "sort -k",
            "topn --topn=oops",
            "tocsv -k a --bad",
            "collate --lang js -a count --bad",
            "fromcsv --header --bad",
            "fromcsv -d",
            "multiplex -k thread recs-topn -n nope",
        ] {
            assert!(files(line).is_err(), "{line}");
        }
        for line in [
            "sort -k --bad",
            "sort --key=-- --reverse",
            "fromcsv --keys --bad --delim=-",
            "multiplex -k --bad recs-sort -k --",
            "!sort --bad",
        ] {
            assert!(files(line).unwrap().is_empty(), "{line}");
        }
        assert_eq!(files("sort -k -- -- --bad").unwrap(), ["--bad"]);
        assert_eq!(files("fromcsv --header ./--bad").unwrap(), ["./--bad"]);
        assert_eq!(files("grep --lang fast '{{x}} > 0' a").unwrap(), ["a"]);
        assert_eq!(files("grep -E not-opened - a").unwrap(), ["-", "a"]);
        assert_eq!(files("xform --lang js -e 'r.set(1)' b").unwrap(), ["b"]);
        assert_eq!(
            files("sort -k name - second.jsonl").unwrap(),
            ["-", "second.jsonl"]
        );
    }

    #[test]
    fn group_preview_requires_both_parts_to_be_plain_transforms() {
        for cmd in [
            "multiplex -K 'x={{n}}%2' recs-tocsv",
            "multiplex --dlke='x={{n}}%2' recs-topn -n 1",
            "multiplex --dlclumper window recs-sort -k price",
            "multiplex -k category recs-collate -A 'x=first({{amount}})'",
            "multiplex -k category recs-collate --dlkey='x={{count}}' -a count",
            "multiplex -k category recs-xform --lang js 'r.set(1)'",
            "multiplex -k category --output-file-key category recs-topn -n 1",
            "multiplex --unknown recs-sort",
            "multiplex -k host -- recs todb",
        ] {
            assert!(!previewable(&parse_stage(cmd).unwrap()), "{cmd}");
        }
        for cmd in [
            "multiplex -k category -- recs collate -a count",
            "multiplex --key=host recs-sort --key=count=-n",
            "multiplex -k category recs-tocsv -k name,amount",
            "toptable -x host -y name -v minutes",
        ] {
            assert!(previewable(&parse_stage(cmd).unwrap()), "{cmd}");
        }
    }

    #[test]
    fn group_languages_belong_to_their_own_operation() {
        for group in [
            "--lang js -K 'x={{n}}%2'",
            "-K='x={{n}}%2' -l js",
            "-K 'x={{n}}%2' --lang=js",
            "-K 'x={{n}}%2'",
        ] {
            let cmd = format!("multiplex {group} -- recs grep --lang fast 'n > 0'");
            let cfg = parse_stage(&cmd).unwrap();
            assert_eq!(
                argv(&cfg),
                [
                    "multiplex",
                    "--lang",
                    "js",
                    "-K",
                    "x={{n}}%2",
                    "recs-grep",
                    "--lang",
                    "fast",
                    "n > 0"
                ]
            );
            assert!(!text_output(&cfg));
        }
        let cmd = parse_stage("multiplex -k --lang recs-tocsv -k --lang").unwrap();
        assert_eq!(
            argv(&cmd),
            ["multiplex", "-k", "--lang", "recs-tocsv", "-k", "--lang"]
        );
        assert!(text_output(&cmd));
        for bad in [
            "--lang",
            "--lang js -k",
            "-K",
            "--lang js --lang js",
            "--unknown",
        ] {
            let cfg = parse_stage(&format!("multiplex {bad}")).unwrap();
            assert!(group_args(list(&cfg["args"])).is_none());
        }
    }

    #[test]
    fn replay_only_plain_joins() {
        for args in [
            "city city places",
            "--left --fk src a b db - late",
            "--lang js --outer a b lookup",
        ] {
            let cfg = parse_stage(&format!("join {args}")).unwrap();
            assert!(replayable(&cfg), "{args}");
            assert!(!previewable(&cfg));
        }
        for cmd in [
            "join --operation fn a b db",
            "join --op=fn a b db",
            "join -o fn a b db",
            "!join a b db",
        ] {
            assert!(!replayable(&parse_stage(cmd).unwrap()), "{cmd}");
        }
    }

    #[test]
    fn only_output_operations_can_use_the_standalone_renderer() {
        for bad in [
            "explorer",
            "sort",
            "!tocsv",
            "multiplex -k city recs-xform r",
        ] {
            assert!(parse_stage(&format!("recs explorer --render {bad}")).is_err());
        }
        for op in [
            "tocsv -k address",
            "multiplex -k city recs-tohtml",
            "toprettyprint",
        ] {
            let cfg = parse_stage(op).unwrap();
            let script = parse_stage(&format!("recs explorer --render {op}")).unwrap();
            assert_eq!(cfg, script);
            assert!(text_output(&script));
        }
        let cfg = parse_stage("explorer --match-json id 18446744073709551617").unwrap();
        let args = argv(&cfg);
        let (field, value) = match_args(&args[1..]).unwrap();
        assert_eq!(field, "id");
        assert_eq!(value.unwrap().to_string(), "18446744073709551617");
    }

    #[test]
    fn literal_filter_never_opens_a_nested_terminal() {
        for line in [
            "explorer",
            "explorer --clean",
            "explorer -s saved",
            "explorer --match-json foo",
            "explorer --match-json a invalid",
            "explorer --match-missing",
            "explorer --match-missing a extra",
        ] {
            let cfg = parse(line).unwrap().remove(0);
            assert!(valid(&cfg).is_err(), "{line}");
            assert!(!previewable(&cfg), "{line}");
        }
        let cfg = parse(r#"explorer --match-json a/b '[true,2]'"#)
            .unwrap()
            .remove(0);
        assert!(previewable(&cfg));
        let args = argv(&cfg);
        let (field, value) = match_args(&args[1..]).unwrap();
        let mut filtered = Vec::new();
        let rows = b"{\"a\":{\"b\":[true,2]}}\n{\"a/b\": [true,2]}\n\n{\"a/b\": [true,\"2\"]}\n";
        crate::explorer::data::match_json(&rows[..], &mut filtered, field, value.as_ref()).unwrap();
        assert_eq!(filtered, b"{\"a/b\": [true,2]}\n");
        assert!(crate::explorer::data::match_json(
            &b"bad\n"[..],
            &mut filtered,
            field,
            value.as_ref()
        )
        .is_err());
    }
}
