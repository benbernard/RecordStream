//! Resolve Getopt::Long spelling once, before compiling command plans.
//! Only recognized switches are normalized. Arguments consumed by a switch,
//! code, and nested commands are opaque, even if they resemble switches.
fn entries(cmd: &str) -> impl Iterator<Item = &'static str> + '_ {
    include_str!("../options.tsv")
        .lines()
        .filter(move |line| {
            let name = line.split('\t').next().unwrap();
            name == cmd || (matches!(cmd, "fromdb" | "todb") && name.starts_with("DBHandle/"))
        })
        .flat_map(|s| s.split('\t').skip(1))
}
fn names(spec: &str) -> impl Iterator<Item = &str> {
    spec.split(['=', ':', '!'])
        .next()
        .unwrap()
        .split('|')
        .map(|n| n.trim_start_matches('-'))
}
fn resolve(cmd: &str, name: &str) -> Option<(&'static str, &'static str)> {
    let mut matching = None;
    let mut ambiguous = false;
    for spec in entries(cmd) {
        for alias in names(spec) {
            if alias == name {
                return Some((alias, spec));
            }
            if alias.starts_with(name) {
                if matching.is_some_and(|(_, other)| other != spec) {
                    ambiguous = true
                }
                matching = Some((alias, spec));
            }
        }
    }
    if ambiguous {
        None
    } else {
        matching
    }
}

/// The Getopt specification an option name or unique prefix selects.
pub(crate) fn spec(cmd: &str, name: &str) -> Option<&'static str> {
    resolve(cmd, name).map(|(_, spec)| spec)
}
/// True when the option table has an entry for this command.
pub(crate) fn known(cmd: &str) -> bool {
    let cmd = cmd.strip_prefix("recs-").unwrap_or(cmd);
    include_str!("../options.tsv")
        .lines()
        .any(|line| line.split('\t').next() == Some(cmd))
}

pub(crate) fn count(spec: &str) -> usize {
    if spec.ends_with("{4}") {
        4
    } else {
        usize::from(spec.contains('='))
    }
}

/// Getopt takes a help option wherever it stands among the options,
/// so `recs sort -k a --help` is a request for help. Only the words
/// before the first operand are options, and an option's value is not.
pub fn hoist_help(args: &mut Vec<String>) {
    let Some(cmd) = args.first().cloned() else {
        return;
    };
    if matches!(cmd.as_str(), "chain" | "help" | "story" | "examples") || cmd.starts_with('-') {
        return;
    }
    let mut at = 1;
    while let Some(arg) = args.get(at) {
        if arg == "--" || arg == "-" || !arg.starts_with('-') {
            return;
        }
        let show = arg.starts_with("--show-");
        if arg.starts_with("--help") || arg.starts_with("--list-") || show {
            let request: Vec<_> = args.drain(at..).take(1 + usize::from(show)).collect();
            args.truncate(1);
            args.extend(request);
            return;
        }
        let flag = arg.trim_start_matches('-').split('=').next().unwrap();
        let Some((_, spec)) = resolve(&cmd, flag) else {
            return;
        };
        let values = if arg.contains('=') {
            0
        } else if spec.contains(':') {
            usize::from(args.get(at + 1).is_some_and(|v| !v.starts_with('-')))
        } else {
            count(spec)
        };
        at += 1 + values;
    }
}

pub fn normalize(args: &mut Vec<String>) {
    let Some(cmd) = args.first() else { return };
    if matches!(cmd.as_str(), "chain" | "help" | "story" | "examples") || cmd.starts_with('-') {
        return;
    }
    let mut out = vec![cmd.clone()];
    let mut it = args[1..].iter();
    while let Some(word) = it.next() {
        if word == "--"
            && cmd == "multiplex"
            && it.clone().next().is_some_and(|w| w.starts_with("recs-"))
        {
            // The usage and both examples put this separator before the
            // child operation. Perl 4.0.25 took it as the script name.
            out.extend(it.cloned());
            break;
        }
        if !word.starts_with('-') || word == "--" || word == "-" || word.starts_with("--help") {
            out.push(word.clone());
            out.extend(it.cloned());
            break;
        }
        let perl = !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default();
        if perl
            && ((cmd == "decollate" && matches!(word.as_str(), "-A" | "-D" | "-o" | "--only"))
                || (cmd == "collate" && matches!(word.as_str(), "--perfect" | "--cube-default"))
                || (cmd == "frommultire"
                    && matches!(word.as_str(), "--post-re" | "--pre-re" | "--start"))
                || (cmd == "tocsv" && matches!(word.as_str(), "--header" | "--no-header"))
                || (cmd == "flatten" && matches!(word.as_str(), "--all" | "-0"))
                || (cmd == "tohtml"
                    && matches!(word.as_str(), "--pretty" | "--nh" | "--noheaders"))
                || (cmd == "toprettyprint" && word == "--nested")
                || (cmd == "delta" && word == "--no-verbose"))
        {
            // These options have no Perl entry. Getopt::Long pass_through leaves
            // unknown operands in Perl's input file list.
            out.push("--".into());
            out.push(word.clone());
            out.extend(it.cloned());
            break;
        }
        let raw = word.trim_start_matches('-');
        let (key, value) = raw
            .split_once('=')
            .map_or((raw, None), |(k, v)| (k, Some(v)));
        if matches!(
            key,
            "lang"
                | "l"
                | "expr"
                | "snippet-file"
                | "pre"
                | "post"
                | "port"
                | "sqlite"
                | "password-file"
                | "after-context"
                | "before-context"
        ) && resolve(cmd, key).is_none()
        {
            out.push(word.clone());
            if value.is_none() {
                out.extend(it.next().cloned());
            }
            continue;
        }
        if perl
            && cmd == "collate"
            && value.is_none()
            && key
                .strip_prefix("no-")
                .or_else(|| key.strip_prefix("no"))
                .is_some_and(|prefix| !prefix.is_empty() && "bucket".starts_with(prefix))
        {
            out.push("--no-bucket".into());
            continue;
        }
        let Some((alias, spec)) = resolve(cmd, key) else {
            if perl && cmd == "grep" {
                // Getopt bundling permits an inversion switch immediately
                // followed by a context count or an executor option.
                if let Some(rest) = word
                    .strip_prefix("-v")
                    .filter(|s| s.starts_with(['A', 'B', 'C', 'e', 'E', 'm', 'M']))
                {
                    out.push("-v".into());
                    out.push(format!("-{rest}"));
                    if rest.len() == 1 {
                        out.extend(it.next().cloned());
                    }
                    continue;
                }
            }
            // The snippet commands enable Getopt bundling, where a short
            // option takes the rest of its word as the value: -dTEXT, -kKEY.
            if perl
                && matches!(
                    cmd.as_str(),
                    "xform" | "grep" | "assert" | "annotate" | "eval" | "generate"
                )
                && !word.starts_with("--")
                && word.len() > 2
                && word.is_char_boundary(2)
            {
                let letter = &word[1..2];
                if entries(cmd)
                    .any(|spec| count(spec) == 1 && names(spec).any(|alias| alias == letter))
                {
                    out.push(word[..2].to_owned());
                    out.push(word[2..].to_owned());
                    continue;
                }
            }
            // These operations have no positional operands other than files
            // and do not enable short option bundling. An unknown spelling
            // terminates parsing, even if it starts with a recognized letter.
            if perl
                && matches!(
                    cmd.as_str(),
                    "sort"
                        | "topn"
                        | "totable"
                        | "tocsv"
                        | "toptable"
                        | "frommultire"
                        | "collate"
                        | "flatten"
                )
                && !matches!(key, "no-bucket" | "nobucket")
            {
                out.push("--".into());
                out.push(word.clone());
                out.extend(it.cloned());
                break;
            }
            out.push(word.clone());
            continue;
        };
        // Only commands using Getopt::Long bundling treat -fk as
        // separate short switches. Other commands accept it as an alias.
        if perl
            && spec.starts_with("--filename-key|")
            && !word.starts_with("--")
            && matches!(
                cmd.as_str(),
                "xform" | "grep" | "assert" | "annotate" | "eval" | "generate"
            )
        {
            out.extend(["--".into(), word.clone()]);
            out.extend(it.cloned());
            break;
        }
        // A few Getopt definitions have a leading hyphen in the name itself.
        let flag = if alias.len() == 1 {
            format!("-{alias}")
        } else {
            format!("--{alias}")
        };
        if perl
            && matches!(cmd.as_str(), "collate" | "decollate")
            && matches!(
                alias,
                "list-aggregators" | "list-clumpers" | "list-deaggregators"
            )
            && value.is_none()
        {
            // Registry listings exit during option processing, including
            // after other valid switches and their operands.
            out.truncate(1);
            out.push(flag);
            break;
        }
        if perl
            && alias == "aligned"
            && value.is_none()
            && it.as_slice().first().is_some_and(|s| !s.starts_with('-'))
        {
            // Accept --aligned left and --aligned=left identically, even
            // if another option or a file name follows the alignment.
            out.push(format!("{flag}={}", it.next().unwrap()));
            continue;
        }
        if spec.contains(':') {
            out.push(value.map_or_else(|| flag.clone(), |v| format!("{flag}={v}")));
            continue;
        }
        let n = count(spec);
        if perl
            && value.is_none()
            && n > it.len()
            // A partially supplied multi-argument option reaches the
            // operation with missing operands. A bare flag remains a file.
            && (n == 1 || it.len() == 0)
            && matches!(
                cmd.as_str(),
                "sort"
                    | "toprettyprint"
                    | "frommultire"
                    | "fromkv"
                    | "decollate"
                    | "collate"
                    | "topn"
                    | "totable"
                    | "toptable"
                    | "tocsv"
                    | "delta"
                    | "flatten"
                    | "grep"
                    | "xform"
                    | "eval"
            )
        {
            out.push("--".into());
            out.push(word.clone());
            out.extend(it.cloned());
            break;
        }
        if value.is_some() && n == 0 {
            out.push(word.clone());
            continue;
        }
        if perl && spec.ends_with("=i") {
            // Getopt::Long permits underscores between decimal digits.
            // An invalid operand leaves the option in the file list.
            if let Some(raw) = value.or_else(|| it.as_slice().first().map(String::as_str)) {
                let cleaned = raw.replace('_', "");
                if cleaned.parse::<i64>().is_ok() {
                    if value.is_none() {
                        it.next();
                    }
                    out.extend([flag, cleaned]);
                    continue;
                }
                if matches!(
                    cmd.as_str(),
                    "topn" | "toprettyprint" | "flatten" | "collate"
                ) {
                    out.extend(["--".into(), word.clone()]);
                    out.extend(it.cloned());
                    break;
                }
            }
        }
        // Read a snippet file once. The same parser can now select a native
        // expression or compile the whole source in a persistent interpreter.
        if flag == "-E"
            && matches!(
                cmd.as_str(),
                "grep" | "xform" | "eval" | "annotate" | "assert" | "generate"
            )
        {
            let Some(path) = value.or_else(|| it.next().map(String::as_str)) else {
                out.push(flag);
                break;
            };
            match std::fs::read_to_string(path) {
                Ok(source) => out.extend(["-e".into(), source]),
                Err(_) => out.extend([flag, path.into()]),
            }
            continue;
        }
        out.push(flag);
        if let Some(v) = value {
            out.push(v.to_owned())
        }
        out.extend(it.by_ref().take(n - usize::from(value.is_some())).cloned());
    }
    *args = out;
}

// Split source files only for commands whose positional syntax is known.
// The DB argument to join and the pattern for fromre are not source files.
pub fn sources(args: &[String]) -> Option<(Vec<String>, Vec<String>, Option<String>)> {
    let (options, files, key) = split(args)?;
    if key.is_none() && files.is_empty() {
        return None;
    }
    Some((options, files, key))
}

/// The file operands of a command whose syntax is known. An empty list
/// means the command line names no files: a trailing option value is
/// never an operand, whatever exists in the current directory.
pub fn operands(args: &[String]) -> Option<Vec<String>> {
    split(args).map(|(_, files, _)| files)
}

fn split(args: &[String]) -> Option<(Vec<String>, Vec<String>, Option<String>)> {
    let cmd = args[0].as_str();
    let mut remaining = match cmd {
        "join" => 3,
        "fromre" | "annotate" | "assert" | "eval" => 1,
        "delta" | "flatten" | "normalizetime" | "decollate" | "frommultire" | "fromkv"
        | "fromxferlog" | "fromapache" | "topn" | "sort" | "collate" | "totable" | "tocsv"
        | "toprettyprint" | "tohtml" | "tojsonarray" | "toptable" | "stream2table"
        | "fromfixed" | "validate" | "substream" | "fromcsv" | "fromsplit" => 0,
        _ => return None,
    };
    let mut options = vec![args[0].clone()];
    let mut key = None;
    let mut files = vec![];
    let mut it = args[1..].iter().peekable();
    while let Some(arg) = it.next() {
        if arg == "--" {
            files.extend(it.cloned());
            break;
        }
        if !arg.starts_with('-') || arg == "-" {
            if remaining == 0 {
                files.push(arg.clone());
                files.extend(it.cloned());
                break;
            }
            remaining -= 1;
            options.push(arg.clone());
            if matches!(cmd, "fromre" | "assert" | "eval" | "annotate")
                && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
            {
                // Getopt stops at the positional code or regex, including when a
                // subsequent filename happens to be an option name.
                files.extend(it.cloned());
                break;
            }
            continue;
        }
        if arg == "--fk" || arg == "--filename-key" {
            key = Some(it.next()?.clone());
            continue;
        }
        let flag = arg.trim_start_matches('-').split('=').next()?;
        let n = match flag {
            "lang" | "l" | "D" => 1,
            "nobucket" | "no-bucket" | "perfect" => 0,
            _ => {
                let (_, spec) = resolve(cmd, flag)?;
                if spec.contains(':') {
                    usize::from(
                        !arg.contains('=') && it.peek().is_some_and(|v| !v.starts_with('-')),
                    )
                } else {
                    count(spec)
                }
            }
        };
        options.push(arg.clone());
        for _ in 0..n {
            options.push(it.next()?.clone());
        }
    }
    if remaining != 0 {
        return None;
    }
    Some((options, files, key))
}

/// Strip just the language switch, wherever it precedes the expression.
/// Skip values consumed by other options, including inline snippet text.
pub fn fast_options(opts: &[String]) -> Option<Vec<String>> {
    let mut i = 0;
    while i < opts.len() {
        let width = match opts[i].as_str() {
            "--lang=fast" => 1,
            "--lang" | "-l" if opts.get(i + 1)?.as_str() == "fast" => 2,
            "-e" | "-E" | "-A" | "-B" | "-C" | "-d" | "--diagnostic" | "--filename-key"
            | "--fk" => {
                i += 2;
                continue;
            }
            s if !s.starts_with('-') || s == "--" => return None,
            _ => {
                i += 1;
                continue;
            }
        };
        let mut rest = opts.to_vec();
        rest.drain(i..i + width);
        return Some(rest);
    }
    None
}

// Called only after parsing failed. Preserve the useful part of Perl's
// diagnostic without its source filename and line number.
pub fn usage_error(cmd: &str, flags: &[String]) -> Option<String> {
    let has = |names: &[&str]| flags.iter().any(|s| names.contains(&s.as_str()));
    let value = |names: &[&str]| {
        flags
            .windows(2)
            .rev()
            .find(|p| names.contains(&p[0].as_str()))
            .map(|p| p[1].as_str())
    };
    let message = match cmd {
        "fromcsv" | "tocsv"
            if value(&["-d", "--delim"]).is_some_and(|d| d.chars().count() != 1) =>
        {
            "Delimiter must be a single character\n"
        }
        "toptable" if has(&["--sort"]) && has(&["--sort-all-to-end", "--sa"]) => {
            "Cannot specify both --sort and --sort-all-to-end"
        }
        "tognuplot" if !has(&["--key", "--fields", "-f", "-k"]) => {
            "Must specify at least one field"
        }
        "topn" if value(&["-n", "--topn"]).is_none_or(|n| n == "0") => {
            "Must at least specify --topn <value>"
        }
        "xform" | "grep" | "eval" | "assert" if flags.is_empty() => "Missing expression.",
        "stream2table" if value(&["-f", "--field"]).is_none() => {
            "You must specify a --field option"
        }
        "delta" if value(&["-k", "--key", "--keys"]).is_none() => "Must specify --key",
        "join" if flags.len() >= 3 => {
            let mut args = vec!["join".to_owned()];
            args.extend_from_slice(flags);
            // Make the lookup file visible even when input files follow it.
            let (options, _, _) = sources(&args).unwrap_or((args, vec![], None));
            let path = options.last()?;
            if path.starts_with('-') {
                return None;
            }
            let error = std::fs::metadata(path).err()?;
            return Some(format!("Cannot open {path}: {error}"));
        }
        "normalizetime" if !has(&["-k", "--key"]) => "Must specify --key",
        "normalizetime" if !has(&["-n", "--threshold"]) => "Must specify --threshold",
        "collate" if has(&["-K", "--dlkey"]) => {
            "recs: invalid arguments for collate (invalid domain language valuation)"
        }
        "collate" if has(&["-C", "--dlclumper"]) => {
            "recs: invalid arguments for collate (invalid domain language clumper)"
        }
        "collate" if has(&["-A", "--dlaggregator"]) => {
            if let Some(value) = flags
                .windows(2)
                .find(|p| matches!(p[0].as_str(), "-A" | "--dlaggregator") && !p[1].contains('='))
            {
                return Some(format!("Bad domain language aggregator option (missing '=' to separate name and code): {}",value[1]));
            }
            "recs: invalid arguments for collate (invalid domain language aggregator)"
        }
        _ => return None,
    };
    Some(message.into())
}

/// Perl prints the registry entry's own usage on a bad arity. Unknown
/// clumpers go through Getopt's callback and use the enclosing command's
/// help. The TS aliases are validated by the TS parser instead.
pub fn registry_error(cmd: &str, flags: &[String]) -> std::io::Result<Option<i32>> {
    if cmd == "multiplex" {
        if let Some(i) = flags.iter().position(|s| s.starts_with("recs-")) {
            if flags[i] == "recs-decollate" {
                return registry_error("decollate", &flags[i + 1..]);
            }
            if flags[i] == "recs-collate" {
                let mut child = flags[i..].to_vec();
                child[0] = "collate".into();
                normalize(&mut child);
                if sources(&child).is_some_and(|(_, files, _)| !files.is_empty()) {
                    eprintln!("Extra options to multiplex operation.");
                    return Ok(Some(2));
                }
                // Child initialization runs before the first input row.
                // An unknown aggregator dies inside the multiplex callback.
                return registry_error("collate", &child[1..])
                    .map(|result| result.map(|code| if code == 255 { 2 } else { code }));
            }
        }
    }
    if !matches!(cmd, "collate" | "decollate" | "toprettyprint" | "totable") {
        return Ok(None);
    }
    let mut it = flags.iter();
    while let Some(arg) = it.next() {
        if !arg.starts_with('-') || arg == "--" {
            break;
        }
        let flag = arg.trim_start_matches('-');
        let Some((_, spec)) = resolve(cmd, flag) else {
            continue;
        };
        let n = count(spec);
        if n == 0 {
            continue;
        }
        let Some(value) = it.next() else { break };
        if n > 1 && it.len() < n - 1 {
            eprintln!("Insufficient arguments for option {flag}");
            eprintln!("Use of uninitialized value $code in pattern match (m//)");
            crate::help::show(&[cmd.into(), "--help".into()])?;
            return Ok(Some(1));
        }
        for _ in 1..n {
            it.next();
        }
        let kind = match (cmd, flag) {
            ("toprettyprint" | "totable", "k" | "keys" | "key" | "f" | "field") => {
                for pattern in value.split(',').filter(|s| s.starts_with('!')) {
                    if let Err(e) = crate::groups::parse(pattern) {
                        eprintln!("{e}");
                        crate::help::show(&[cmd.into(), "--help".into()])?;
                        return Ok(Some(1));
                    }
                }
                continue;
            }
            ("collate", "a" | "aggregator") => "aggregator",
            ("collate", "c" | "clumper") => "clumper",
            ("decollate", "d" | "deaggregator") => "deaggregator",
            _ => continue,
        };
        let specs = if kind == "deaggregator" {
            value.split(':').collect::<Vec<_>>()
        } else {
            vec![value.as_str()]
        };
        for spec in specs {
            let spec = if kind == "aggregator" {
                spec.rsplit_once('=').map_or(spec, |(_, s)| s)
            } else {
                spec
            };
            let mut parts = spec.trim_end_matches(',').split(',');
            let name = parts.next().unwrap_or("");
            let got = parts.count();
            let valid = match (kind, name) {
                ("deaggregator", "unpivot") => got >= 1,
                ("deaggregator", "unhash") => (2..=3).contains(&got),
                ("deaggregator", "unarray") | ("clumper", "keylru") => got == 2,
                ("deaggregator", "split") => got == 3,
                ("clumper", "dedup") => (1..=2).contains(&got),
                ("clumper", "session") => (2..=3).contains(&got),
                ("clumper", "window" | "keyperfect" | "cubekeyperfect") => got == 1,
                (
                    "aggregator",
                    "count" | "ct" | "records" | "recs" | "firstrec" | "firstrecord" | "lastrec"
                    | "lastrecord",
                ) => got == 0,
                (
                    "aggregator",
                    "concat" | "concatenate" | "uconcat" | "uconcatenate" | "perc" | "percentile"
                    | "percmap" | "percentilemap" | "correlation" | "corr" | "correl"
                    | "covariance" | "cov" | "covar" | "linearregression" | "linreg" | "vk"
                    | "valuestokeys",
                ) => got == 2,
                (
                    "aggregator",
                    "sum" | "average" | "avg" | "array" | "countby" | "cb" | "distinctcount"
                    | "distinctct" | "dcount" | "dct" | "first" | "last" | "min" | "minimum"
                    | "max" | "maximum" | "mode" | "recformax" | "recformaximum" | "recordformax"
                    | "recordformaximum" | "recformin" | "recforminimum" | "recordformin"
                    | "recordforminimum" | "var" | "variance" | "stddev" | "uarray",
                ) => got == 1,
                _ if kind == "deaggregator" => continue,
                _ => {
                    eprintln!("Bad {kind}: {name}");
                    if kind == "aggregator" {
                        return Ok(Some(255));
                    }
                    crate::help::show(&[cmd.to_owned(), "--help".into()])?;
                    return Ok(Some(1));
                }
            };
            if !valid {
                crate::help::show(&[cmd.to_owned(), format!("--show-{kind}"), name.to_owned()])?;
                return Ok(Some(1));
            }
        }
    }
    Ok(None)
}

pub(crate) fn multiplex_error(flags: &[String]) -> Option<i32> {
    if let Some(i) = flags.iter().position(|s| s.starts_with("recs-")) {
        let nested = &flags[i..];
        // A multiplex child has no input files of its own. Leftover
        // arguments are an error before the first group is opened.
        let name = nested[0].trim_start_matches("recs-");
        let has_files = match name {
            "fromkv" => {
                let mut options = nested[1..].iter();
                let mut extra = false;
                while let Some(flag) = options.next() {
                    if !matches!(
                        flag.as_str(),
                        "-e" | "--entry-delim"
                            | "-r"
                            | "--record-delim"
                            | "-f"
                            | "--kv-delim"
                            | "--filename-key"
                            | "--fk"
                    ) {
                        break;
                    }
                    if options.next().is_none() {
                        extra = true;
                        break;
                    }
                }
                extra
            }
            "sort" | "delta" | "topn" | "tocsv" | "xform" | "grep" | "assert" | "eval"
            | "annotate" => {
                let mut args = nested.to_vec();
                args[0] = name.into();
                normalize(&mut args);
                if matches!(name, "sort" | "delta" | "topn" | "tocsv") {
                    sources(&args).is_some_and(|(_, files, _)| !files.is_empty())
                } else {
                    crate::snippets::Runner::stage_files(&args)
                        .is_some_and(|files| !files.is_empty())
                }
            }
            _ => false,
        };
        if has_files || (nested[0] == "recs-chain" && nested.len() > 1) {
            eprintln!("Extra options to multiplex operation.");
            // A nested pipeline with a separator has already tried to
            // resolve its stages before Perl reports the extra arguments.
            return Some(if name == "chain" && nested.iter().any(|arg| arg == "|") {
                2
            } else {
                255
            });
        }
    }
    // Unknown options become the child script name under Perl's
    // pass_through parser. Output file switches belong to --ts.
    let mut it = flags.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "-1" | "--adjacent" | "--cube" => continue,
            "--" | "-o" | "-O" | "--output-file-key" | "--output-file-eval" | "--lru" => {
                eprintln!("Script not named recs-*: {flag}");
                return Some(255);
            }
            arg if !arg.starts_with('-') => {
                // In the Perl CLI a child is a script name, never an
                // unprefixed operation or an arbitrary shell program.
                let Some(name) = arg.strip_prefix("recs-") else {
                    eprintln!("Script not named recs-*: {arg}");
                    return Some(255);
                };
                if entries(name).next().is_none() && crate::snippets::plugin_path(name).is_none() {
                    eprintln!("Could not find operation {name}: Can't locate App/RecordStream/Operation/{name}.pm");
                    return Some(2);
                }
                return None;
            }
            _ => {
                it.next();
            }
        }
    }
    eprintln!("Use of uninitialized value $script in substitution (s///)");
    eprintln!("Script not named recs-*: ");
    Some(255)
}

/// Index explicit key-group paths while parsing the whole pipeline.
/// The first accessor compiled at execution time wins, even if the
/// reader that uses the slash spelling is several stages downstream.
/// Regex groups can discover arbitrarily many names and are excluded.
pub(crate) fn register_group_paths(cmd: &[String]) {
    let pivot = cmd[0] == "toptable";
    if !matches!(
        cmd[0].as_str(),
        "annotate"
            | "delta"
            | "flatten"
            | "topn"
            | "tocsv"
            | "tohtml"
            | "toprettyprint"
            | "totable"
            | "toptable"
    ) {
        return;
    }
    let mut it = cmd[1..].iter();
    while let Some(arg) = it.next() {
        let Some(flag) = arg.strip_prefix('-') else {
            break;
        };
        let Some((_, spec)) = resolve(&cmd[0], flag.trim_start_matches('-')) else {
            break;
        };
        if count(spec) == 0 {
            continue;
        }
        let Some(value) = it.next() else { break };
        if names(spec).any(|name| {
            if pivot {
                matches!(name, "x" | "y" | "v")
            } else {
                matches!(name, "key" | "keys" | "field" | "fields" | "deep" | "k")
            }
        }) {
            for path in value.split(',').filter(|k| !k.starts_with('!')) {
                crate::expr::register_nested_key(crate::groups::canonical_key(path));
            }
        }
    }
}

/// An operation downstream in a Perl chain reads the upstream records,
/// ignoring any remaining arguments in its own input file list.
pub(crate) fn discard_stage_files(cmd: &mut Vec<String>) {
    if matches!(
        cmd[0].as_str(),
        "grep" | "xform" | "eval" | "assert" | "annotate"
    ) {
        if let Some(paths) = crate::snippets::Runner::stage_files(cmd) {
            cmd.truncate(cmd.len() - paths.len());
        }
        return;
    }
    if !matches!(
        cmd[0].as_str(),
        "tocsv" | "toptable" | "tohtml" | "totable" | "flatten" | "sort" | "topn" | "collate"
    ) {
        return;
    }
    normalize(cmd);
    let mut end = 1;
    while end < cmd.len() {
        let Some(flag) = cmd[end].strip_prefix('-') else {
            break;
        };
        if cmd[0] == "collate" && matches!(flag, "-no-bucket" | "-nobucket") {
            end += 1;
            continue;
        }
        // The snippet language is a native option outside Perl's table.
        // Explorer adds it to every exported collate stage.
        if matches!(cmd[end].as_str(), "--lang" | "-l") && end + 1 < cmd.len() {
            end += 2;
            continue;
        }
        if cmd[end].starts_with("--lang=") {
            end += 1;
            continue;
        }
        let Some((_, spec)) = resolve(&cmd[0], flag.trim_start_matches('-')) else {
            break;
        };
        let next = end + 1 + count(spec);
        if next > cmd.len() {
            break;
        }
        end = next;
    }
    cmd.truncate(end);
}
