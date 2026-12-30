//! Documentation is compiled from both reference implementations at development
//! time. Only expand the variable-width paragraphs for the requested page.
use std::{
    collections::HashMap,
    env,
    io::{self, Write},
};

fn unpack(data: &[u8]) -> io::Result<Vec<u8>> {
    miniz_oxide::inflate::decompress_to_vec_zlib(data)
        .map_err(|_| io::Error::other("invalid help catalog"))
}

pub fn typescript(args: &[String]) -> io::Result<Option<i32>> {
    if let [help, cmd] = args {
        if help == "help" && crate::ts_help::show(cmd)? {
            return Ok(Some(0));
        }
    }
    if args.len() > 2 || (args.len() == 2 && !args[1].starts_with("--help")) {
        return Ok(None);
    }
    let bytes = unpack(include_bytes!("../ts-help.json.z"))?;
    let pages: HashMap<String, String> = serde_json::from_slice(&bytes)?;
    let key = if args.is_empty() {
        "help".to_owned()
    } else {
        args.join("\t")
    };
    if let Some(page) = pages.get(&key) {
        let mut out = io::stdout().lock();
        out.write_all(page.as_bytes())?;
        if command_page(args) {
            out.write_all(crate::jobs::HELP.as_bytes())?;
        }
        return Ok(Some(0));
    }
    Ok(None)
}

/// `recs CMD --help`, `recs CMD --help-all` and `recs help CMD` describe one
/// command's options. Those pages end with the native thread switch.
fn command_page(args: &[String]) -> bool {
    match args {
        [help, cmd] if help == "help" => !cmd.starts_with('-'),
        [cmd, flag] => !cmd.starts_with('-') && matches!(flag.as_str(), "--help" | "--help-all"),
        _ => false,
    }
}

type Pages = HashMap<String, (i32, String)>;
fn render(key: &str, width: usize) -> io::Result<Option<(i32, String)>> {
    let catalog = include_bytes!("../help.json.z");
    let n = u32::from_le_bytes(catalog[0..4].try_into().unwrap()) as usize;
    let (header, body) = catalog[4..].split_at(n);
    let (pages, offsets): (Pages, Vec<usize>) = serde_json::from_slice(&unpack(header)?)?;
    let Some((status, text)) = pages.get(key) else {
        return Ok(None);
    };
    let mut pieces = text.split('\x1e');
    let mut out = pieces.next().unwrap().to_string();
    for piece in pieces {
        let (id, rest) = piece.split_once('\x1f').unwrap();
        let index = id.parse::<usize>().unwrap();
        let variants: Vec<(usize, String)> =
            serde_json::from_slice(&unpack(&body[offsets[index]..offsets[index + 1]])?)?;
        let i = variants
            .partition_point(|(w, _)| *w <= width)
            .saturating_sub(1);
        out.push_str(&variants[i].1);
        out.push_str(rest);
    }
    Ok(Some((*status, out)))
}
/// Perl's version number followed by what this executable is. Perl prints
/// its packaging there, such as `(fatpacked)`. CI records the built commit.
pub fn version() -> String {
    let number = include_str!("../version.txt")
        .split_whitespace()
        .next()
        .unwrap_or("recs");
    let commit: String = option_env!("RECS_COMMIT")
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(12)
        .collect();
    if commit.is_empty() {
        format!("{number} (native, local build)\n")
    } else {
        format!("{number} (native, commit {commit})\n")
    }
}

pub fn show(args: &[String]) -> io::Result<Option<i32>> {
    let command = args[0].as_str();
    if !(matches!(
        command,
        "help"
            | "examples"
            | "story"
            | "--help"
            | "-h"
            | "--version"
            | "-l"
            | "--list-commands"
            | "--list"
            | "list"
            | "-V"
            | "-v"
    ) || args.get(1).is_some_and(|s| {
        s.starts_with("--help") || s.starts_with("--show-") || s.starts_with("--list")
    })) || args.iter().any(|s| s.contains('\t'))
    {
        return Ok(None);
    }
    if args.len() == 1 {
        // Getopt accepts -v and -V for --version. Under --ts, -V stays
        // the TypeScript version.
        let perl = !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default();
        if command == "--version" || (perl && matches!(command, "-V" | "-v")) {
            io::stdout().write_all(version().as_bytes())?;
            return Ok(Some(0));
        }
        if matches!(command, "-l" | "--list-commands") {
            let mut out = io::BufWriter::new(io::stdout().lock());
            let mut commands = include_str!("../options.tsv")
                .lines()
                .map(|row| row.split('\t').next().unwrap())
                .filter(|name| !name.starts_with("DBHandle/"))
                .chain(["fromarrow", "toarrow", "fromparquet", "toparquet"])
                .collect::<Vec<_>>();
            commands.sort_unstable();
            for name in commands {
                writeln!(out, "{name}")?;
            }
            out.flush()?;
            return Ok(Some(0));
        }
    }
    let width = env::var("COLUMNS")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|n| *n > 0)
        .unwrap_or(80);
    // Registry listings exit during initialization, before the command
    // opens any input files. Keep file operands out of the help lookup.
    let args = match args {
        [cmd, option, rest @ ..]
            if matches!(cmd.as_str(), "decollate" | "collate")
                && matches!(
                    option.as_str(),
                    "--list-deaggregators" | "--list-aggregators" | "--list-clumpers"
                )
                && rest.first().is_some_and(|s| !s.starts_with('-')) =>
        {
            &args[..2]
        }
        _ => args,
    };
    if let Some((code, page)) = render(&args.join("\t"), width)? {
        let mut out = io::stdout().lock();
        out.write_all(page.as_bytes())?;
        if command_page(args) {
            out.write_all(crate::jobs::HELP.as_bytes())?;
        }
        return Ok(Some(code));
    }
    // Registry detail requests with an unknown name use stdout and
    // exit one, just like a successful --show-* request.
    if let [cmd, option, name] = args {
        if matches!(
            (cmd.as_str(), option.as_str()),
            ("collate", "--show-aggregator" | "--show-clumper")
                | ("decollate", "--show-deaggregator")
        ) {
            writeln!(io::stdout(), "Bad {}: {name}", &option[7..])?;
            return Ok(Some(1));
        }
    }
    typescript(args)
}
