//! The catalog is produced by native/generate_help.py. Only inspect it for
//! documentation requests. Dynamic widths and custom site libraries can use
//! the original formatter.
use std::{
    collections::HashMap,
    env,
    io::{self, Write},
};

pub fn show(args: &[String]) -> io::Result<Option<i32>> {
    let command = args[0].as_str();
    if !(matches!(
        command,
        "help" | "examples" | "story" | "--help" | "-h" | "--version" | "-l" | "--list-commands"
    ) || args.get(1).is_some_and(|s| {
        s.starts_with("--help") || s.starts_with("--show-") || s.starts_with("--list")
    })) || args.iter().any(|s| s.contains('\t'))
        || env::var_os("RECS_SITELIB").is_some()
    {
        return Ok(None);
    }
    // Keep the common metadata requests independent of the full catalog.
    if args.len() == 1 {
        if command == "--version" {
            io::stdout().write_all(include_bytes!("../version.txt"))?;
            return Ok(Some(0));
        }
        if matches!(command, "-l" | "--list-commands") {
            let mut out = io::BufWriter::new(io::stdout().lock());
            for row in include_str!("../options.tsv").lines() {
                let name = row.split('\t').next().unwrap();
                if !name.starts_with("DBHandle/") {
                    writeln!(out, "{name}")?;
                }
            }
            out.flush()?;
            return Ok(Some(0));
        }
    }
    let width = env::var("COLUMNS").unwrap_or_else(|_| "80".into());
    if !matches!(width.as_str(), "80" | "100") {
        return Ok(None);
    }
    let bytes = miniz_oxide::inflate::decompress_to_vec_zlib(include_bytes!("../help.json.z"))
        .map_err(|_| io::Error::other("invalid help catalog"))?;
    let pages: HashMap<String, HashMap<String, (i32, String)>> = serde_json::from_slice(&bytes)?;
    if let Some((code, page)) = pages[&width].get(&args.join("\t")) {
        io::stdout().lock().write_all(page.as_bytes())?;
        return Ok(Some(*code));
    }
    Ok(None)
}
