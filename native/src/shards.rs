//! A manifest rename commits the whole batch. Never open an existing shard
//! for writing, even when recovering after a failed or interrupted run.
use flate2::{write::GzEncoder, Compression};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufWriter, Write},
    path::{Path, PathBuf},
};

struct Pending {
    lock: PathBuf,
    shards: Vec<PathBuf>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        for path in &self.shards {
            let _ = fs::remove_file(path);
        }
        let _ = fs::remove_file(&self.lock);
    }
}

enum Output {
    Plain(BufWriter<File>),
    Gzip(GzEncoder<BufWriter<File>>),
}
impl Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self {
            Self::Plain(file) => file.write_all(bytes),
            Self::Gzip(file) => file.write_all(bytes),
        }
    }
    fn finish(self) -> io::Result<()> {
        match self {
            Self::Plain(mut file) => file.flush(),
            Self::Gzip(file) => file.finish()?.flush(),
        }
    }
}

fn valid_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn invalid() -> io::Error {
    io::Error::other("invalid tojsonl manifest")
}

fn read_manifest(path: &Path) -> io::Result<Value> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(json!({"version":1,"batches":[]})),
        Err(e) => Err(e),
        Ok(meta) if meta.is_file() => Ok(serde_json::from_reader(File::open(path)?)?),
        _ => Err(invalid()),
    }
}

pub fn run(args: &[String]) -> io::Result<i32> {
    run_with(args, |emit| {
        let mut input = io::stdin().lock();
        let mut line = Vec::new();
        loop {
            line.clear();
            if input.read_until(b'\n', &mut line)? == 0 {
                break;
            }
            emit(std::mem::take(&mut line))?;
        }
        Ok(0)
    })
}

pub(crate) fn run_with(
    args: &[String],
    produce: impl FnOnce(&mut dyn FnMut(Vec<u8>) -> io::Result<()>) -> io::Result<i32>,
) -> io::Result<i32> {
    let usage =
        || io::Error::other("usage: recs tojsonl [--rows N] [--gzip] [--batch-id ID] DIRECTORY");
    if args.iter().any(|arg| arg.starts_with("--gzip=")) {
        return Err(usage());
    }
    let args = crate::ordered::options(args);
    let (mut limit, mut gzip, mut id, mut dir) = (100_000u64, false, None, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--rows" => {
                let n = it.next().ok_or_else(usage)?;
                limit = n
                    .parse()
                    .ok()
                    .filter(|v| {
                        (1..=2_147_483_647).contains(v) && n.bytes().all(|b| b.is_ascii_digit())
                    })
                    .ok_or_else(usage)?;
            }
            "--gzip" => gzip = true,
            "--batch-id" => id = Some(it.next().filter(|s| valid_id(s)).ok_or_else(usage)?),
            name if !name.starts_with('-') && dir.is_none() => dir = Some(Path::new(name)),
            _ => return Err(usage()),
        }
    }
    let dir = dir.ok_or_else(usage)?;
    // A trailing separator makes lstat follow the final symlink on Unix.
    let normalized: PathBuf = dir.components().collect();
    let dir = &normalized;
    fs::create_dir_all(dir)?;
    if !fs::symlink_metadata(dir)?.is_dir() {
        return Err(io::Error::other("expected a real directory"));
    }
    let lock = dir.join(".recs-lock");
    File::create_new(&lock)?;
    let mut pending = Pending {
        lock,
        shards: vec![],
    };
    let path = dir.join("manifest.json");
    let mut manifest = read_manifest(&path)?;
    if manifest["version"] != 1 {
        return Err(invalid());
    }
    let batches = manifest
        .get_mut("batches")
        .and_then(Value::as_array_mut)
        .ok_or_else(invalid)?;
    let mut index = 0usize;
    let mut previous = None;
    let mut seen = std::collections::HashSet::new();
    for batch in batches.iter() {
        let digest = batch["sha256"]
            .as_str()
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(invalid)?;
        if !batch.get("id").ok_or_else(invalid)?.is_null() {
            let name = batch["id"]
                .as_str()
                .filter(|s| valid_id(s) && seen.insert(*s))
                .ok_or_else(invalid)?;
            if id.map(String::as_str) == Some(name) {
                previous = Some(digest);
            }
        }
        for shard in batch["shards"].as_array().ok_or_else(invalid)? {
            index += 1;
            let name = shard["name"].as_str().ok_or_else(invalid)?;
            if (name != format!("{index:04}.jsonl") && name != format!("{index:04}.jsonl.gz"))
                || !shard["rows"].as_u64().is_some_and(|n| n > 0)
                || !fs::symlink_metadata(dir.join(name))?.is_file()
            {
                return Err(invalid());
            }
        }
    }
    let mut shards = Vec::new();
    let mut hash = Sha256::new();
    let mut output: Option<Output> = None;
    let mut rows = 0u64;
    let status = produce(&mut |mut line| {
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        if !serde_json::from_slice::<Value>(&line)
            .is_ok_and(|v| v.is_object() && crate::toindex::in_range(&v))
        {
            return Err(io::Error::other(format!(
                "expected a JSON object on row {}",
                rows + 1
            )));
        }
        line.push(b'\n');
        hash.update(&line);
        if previous.is_none() {
            if rows % limit == 0 {
                if let Some(file) = output.take() {
                    file.finish()?;
                }
                index += 1;
                let name = format!("{index:04}.jsonl{}", if gzip { ".gz" } else { "" });
                let file = dir.join(&name);
                let mut options = File::options();
                options.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                let writer = BufWriter::new(options.open(&file)?);
                pending.shards.push(file);
                output = Some(if gzip {
                    Output::Gzip(GzEncoder::new(writer, Compression::default()))
                } else {
                    Output::Plain(writer)
                });
                shards.push(json!({"name":name,"rows":0}));
            }
            output.as_mut().unwrap().write(&line)?;
            shards.last_mut().unwrap()["rows"] = (rows % limit + 1).into();
        }
        rows += 1;
        Ok(())
    })?;
    if status != 0 {
        return Ok(status);
    }
    if let Some(file) = output {
        file.finish()?;
    }
    let digest = format!("{:x}", hash.finalize());
    if let Some(old) = previous {
        if old != digest {
            return Err(io::Error::other("batch ID reused with different data"));
        }
        return Ok(0);
    }
    if rows != 0 || id.is_some() {
        batches.push(json!({"id":id,"sha256":digest,"shards":shards}));
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut tmp, &manifest)?;
        writeln!(tmp)?;
        tmp.persist(path)?;
        pending.shards.clear();
    }
    Ok(0)
}
