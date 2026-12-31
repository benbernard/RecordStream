//! A single SQLite transaction with no-clobber publication for new indexes.
use rusqlite::{params, Connection, OpenFlags, TransactionBehavior};
use serde_json::{value::RawValue, Value};
use std::collections::HashMap;
use std::{
    fs,
    io::{self, BufRead},
    path::Path,
};

fn invalid(message: &str) -> io::Error {
    io::Error::other(format!("toindex: {message}"))
}

fn sql(error: rusqlite::Error) -> io::Error {
    io::Error::other(format!("toindex: {error}"))
}

// A fraction may round to an integer in binary64. Check its decimal
// token as well, without constructing an arbitrarily large power of ten.
fn integral(token: &str) -> bool {
    let (mantissa, exp) = token.split_once(['e', 'E']).unwrap_or((token, "0"));
    let scale = mantissa.split_once('.').map_or(0, |(_, s)| s.len() as i64);
    let digits = mantissa.trim_start_matches('-').replace('.', "");
    if digits.bytes().all(|b| b == b'0') {
        return true;
    }
    let zeros = digits.len() - digits.trim_end_matches('0').len();
    exp.parse::<i64>().is_ok_and(|e| e >= scale - zeros as i64)
}

/// The parser keeps every numeral as written. One that overflows a double,
/// such as `1e400`, has no value in any engine and is invalid input.
pub(crate) fn in_range(value: &Value) -> bool {
    match value {
        Value::Number(n) => n.as_f64().is_some(),
        Value::Array(items) => items.iter().all(in_range),
        Value::Object(fields) => fields.values().all(in_range),
        _ => true,
    }
}

fn identity(line: &str, spec: &str) -> io::Result<(&'static str, String)> {
    // Validate UTF-8 escapes and nesting first. All three decoders use
    // the final occurrence of a repeated JSON field.
    let row: Value = serde_json::from_str(line).map_err(io::Error::other)?;
    if !row.is_object() {
        return Err(invalid("expected an object"));
    }
    if !in_range(&row) {
        return Err(invalid("number out of range"));
    }
    let mut value = &row;
    let mut raw = line;
    let missing = || invalid("missing index key");
    for part in spec.split('/') {
        if let Some(array) = value.as_array() {
            let index = part
                .strip_prefix('#')
                .filter(|v| v.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|v| v.parse::<usize>().ok())
                .ok_or_else(missing)?;
            value = array.get(index).ok_or_else(missing)?;
            let elements: Vec<&RawValue> = serde_json::from_str(raw).map_err(io::Error::other)?;
            raw = elements.get(index).ok_or_else(missing)?.get();
        } else {
            value = value.get(part).ok_or_else(missing)?;
            let fields: HashMap<String, &RawValue> =
                serde_json::from_str(raw).map_err(io::Error::other)?;
            raw = fields.get(part).ok_or_else(missing)?.get();
        }
    }
    match value {
        Value::String(s) if !s.is_empty() && !s.contains('\0') => Ok(("string", s.clone())),
        Value::Number(n) if integral(raw) => {
            let n = n.as_f64().ok_or_else(|| invalid("invalid number"))?;
            if n.abs() > 9_007_199_254_740_991.0 {
                return Err(invalid("expected a safe integer"));
            }
            Ok(("integer", (n as i64).to_string()))
        }
        _ => Err(invalid("expected a nonempty string or safe integer")),
    }
}

pub fn run(args: &[String]) -> io::Result<i32> {
    run_with(args, |emit| {
        for line in io::stdin().lock().lines() {
            emit(line?)?;
        }
        Ok(0)
    })
}

pub(crate) fn run_with(
    args: &[String],
    produce: impl FnOnce(&mut dyn FnMut(String) -> io::Result<()>) -> io::Result<i32>,
) -> io::Result<i32> {
    let usage = || invalid("expected -k KEY [--upsert] INDEX");
    let mut it = args.iter();
    let (mut spec, mut path, mut update) = (None, None, false);
    while let Some(arg) = it.next() {
        if path.is_some() {
            return Err(usage());
        }
        match arg.as_str() {
            "-k" | "--key" => spec = Some(it.next().ok_or_else(usage)?.as_str()),
            s if s.starts_with("--key=") => spec = Some(&s[6..]),
            "--upsert" => update = true,
            p if !p.starts_with('-')
                && !p.is_empty()
                && !p.ends_with(std::path::is_separator)
                && path.is_none() =>
            {
                path = Some(Path::new(p))
            }
            _ => return Err(usage()),
        }
    }
    let spec = spec
        .filter(|key| {
            !key.starts_with(['!', '@', '#'])
                && !key.contains('\\')
                && key.split('/').all(|part| !part.is_empty())
        })
        .ok_or_else(usage)?;
    let path = path.ok_or_else(usage)?;
    if path.as_os_str().to_string_lossy().contains(';') {
        return Err(invalid("unsupported database path"));
    }
    // Resolve the parent only. SQLite NOFOLLOW then protects the final
    // component without rejecting symlinked system directories like /tmp.
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    let path = &dir.join(path.file_name().ok_or_else(usage)?);
    if path.as_os_str().to_string_lossy().contains(';') {
        return Err(invalid("unsupported database path"));
    }
    let stage = if update {
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_file() {
            return Err(invalid("expected a regular index"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.nlink() != 1 {
                return Err(invalid("refusing a hard link"));
            }
        }
        None
    } else {
        if fs::symlink_metadata(path).is_ok() {
            return Err(invalid("index already exists"));
        }
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        Some(tempfile::NamedTempFile::new_in(dir)?)
    };
    let database = stage.as_ref().map_or(path.as_path(), |file| file.path());
    let mut db = Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(sql)?;
    db.execute_batch("PRAGMA trusted_schema=OFF").map_err(sql)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(sql)?;
    if update {
        let ok: bool = tx
            .query_row(
                "SELECT count(*) = 1 AND min(version) = 1 AND min(key_spec) = ? FROM recs_index",
                [spec],
                |row| row.get(0),
            )
            .map_err(sql)?;
        if !ok {
            return Err(invalid("incompatible index"));
        }
    } else {
        tx.execute_batch("CREATE TABLE recs_index(version INTEGER NOT NULL,key_spec TEXT NOT NULL);
            CREATE TABLE records(kind TEXT NOT NULL,key TEXT NOT NULL,record TEXT NOT NULL,PRIMARY KEY(kind,key)) WITHOUT ROWID;").map_err(sql)?;
        tx.execute("INSERT INTO recs_index VALUES(1,?)", [spec])
            .map_err(sql)?;
    }
    {
        let mut insert = tx.prepare(if update {
            "INSERT INTO records(kind,key,record) VALUES(?,?,?) ON CONFLICT(kind,key) DO UPDATE SET record=excluded.record"
        } else { "INSERT INTO records(kind,key,record) VALUES(?,?,?)" }).map_err(sql)?;
        let status = produce(&mut |line| {
            let (kind, key) = identity(&line, spec)?;
            insert.execute(params![kind, key, line]).map_err(sql)?;
            Ok(())
        })?;
        if status != 0 {
            return Ok(status);
        }
    }
    tx.commit().map_err(sql)?;
    db.close().map_err(|(_, e)| sql(e))?;
    if let Some(temp) = stage {
        temp.persist_noclobber(path).map_err(|e| e.error)?;
    }
    Ok(0)
}
