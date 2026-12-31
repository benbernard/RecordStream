//! Route each record to a safe leaf under one trusted local directory.
use crate::{
    expr::lookup,
    json::decode,
    value::{write_row, Value},
};
use linked_hash_map::LinkedHashMap;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
};

fn invalid() -> io::Error {
    io::Error::other("tofiles: missing or unsafe filename key")
}

fn filename(key: &Value) -> io::Result<(String, bool)> {
    let (name, numeric) = match key {
        Value::String(s) => (s.clone(), false),
        Value::Number(_) | Value::Literal(_) => {
            let n = key.num().float();
            if n.fract() != 0.0 || n.abs() > 9_007_199_254_740_991.0 {
                return Err(invalid());
            }
            ((n as i64).to_string(), true)
        }
        _ => return Err(invalid()),
    };
    let upper = name.to_ascii_uppercase();
    if name.len() > 120
        || !name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        || matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(
            upper.as_bytes(),
            [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9']
        )
    {
        return Err(invalid());
    }
    Ok((name, numeric))
}

fn check_file(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
        Ok(meta) => {
            if !meta.is_file() {
                return Err(io::Error::other("tofiles: expected a regular file"));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if meta.nlink() != 1 {
                    return Err(io::Error::other("tofiles: refusing hard link"));
                }
            }
            Ok(())
        }
    }
}

fn finite(value: &Value) -> bool {
    match value {
        Value::Number(_) | Value::Literal(_) => value.num().float().is_finite(),
        Value::Object(row) => row.values().all(finite),
        Value::Array(items) => items.iter().all(finite),
        _ => true,
    }
}

pub fn run(args: &[String]) -> io::Result<i32> {
    run_with(args, |emit| {
        for line in io::stdin().lock().split(b'\n') {
            let row = decode(&line?, true)
                .ok_or_else(|| io::Error::other("tofiles: expected a JSON object"))?;
            emit(row)?;
        }
        Ok(0)
    })
}

pub(crate) fn run_with(
    args: &[String],
    produce: impl FnOnce(&mut dyn FnMut(crate::value::Row) -> io::Result<()>) -> io::Result<i32>,
) -> io::Result<i32> {
    let usage = || {
        io::Error::other(
            "usage: recs tofiles --by KEY [--max-open N] [--replace-document] DIRECTORY",
        )
    };
    let (mut key, mut limit, mut replace, mut dir) = (None, 32usize, false, None);
    let args = crate::ordered::options(args);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-k" | "--by" | "--key" => key = it.next(),
            "--max-open" => {
                let n = it.next().ok_or_else(usage)?;
                limit = n
                    .parse()
                    .ok()
                    .filter(|n| (1..=65536).contains(n))
                    .filter(|_| n.bytes().all(|c| c.is_ascii_digit()))
                    .ok_or_else(usage)?;
            }
            "--replace-document" => replace = true,
            path if !path.starts_with('-') && !path.is_empty() && dir.is_none() => {
                dir = Some(Path::new(path))
            }
            _ => return Err(usage()),
        }
    }
    let key = key
        .filter(|k| !k.is_empty() && !k.starts_with(['@', '!']))
        .ok_or_else(usage)?;
    let dir: PathBuf = dir.ok_or_else(usage)?.components().collect();
    fs::create_dir_all(&dir)?;
    if !fs::symlink_metadata(&dir)?.is_dir() {
        return Err(io::Error::other("tofiles: expected a real directory"));
    }
    let mut names = HashMap::new();
    let mut handles = LinkedHashMap::<PathBuf, File>::new();
    let mut bytes = Vec::new();
    let status = produce(&mut |row| {
        if !row.values().all(finite) {
            return Err(io::Error::other("Number out of range"));
        }
        let identity = filename(lookup(&row, key).ok_or_else(invalid)?)?;
        if names
            .entry(identity.0.to_ascii_lowercase())
            .or_insert_with(|| identity.clone())
            != &identity
        {
            return Err(io::Error::other("tofiles: filename collision"));
        }
        let path = dir.join(format!(
            "{}.{}",
            identity.0,
            if replace { "json" } else { "jsonl" }
        ));
        check_file(&path)?;
        bytes.clear();
        write_row(&mut bytes, &row)?;
        bytes.push(b'\n');
        if replace {
            let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
            temp.write_all(&bytes)?;
            temp.persist(path)?;
        } else {
            if !handles.contains_key(&path) {
                if handles.len() == limit {
                    handles.pop_front();
                }
                let mut options = File::options();
                options.create(true).append(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                    #[cfg(target_os = "linux")]
                    options.custom_flags(libc::O_NOFOLLOW);
                }
                handles.insert(path.clone(), options.open(&path)?);
            }
            handles.get_refresh(&path).unwrap().write_all(&bytes)?;
        }
        Ok(())
    })?;
    if status != 0 {
        return Ok(status);
    }
    Ok(0)
}
