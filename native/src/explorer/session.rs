//! Explorer session files are shared with the TS edition. Never take a path
//! from a saved manifest as authority to overwrite or delete arbitrary files.
use super::model::*;
use serde_json::{json, Value as V};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub fn base() -> io::Result<PathBuf> {
    let home = env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .ok_or_else(|| io::Error::other("no home directory"))?;
    Ok(PathBuf::from(home).join(".config/recs-explorer/sessions"))
}
fn safe(dir: &Path, key: &str) -> io::Result<PathBuf> {
    if key.is_empty() || key.starts_with('.') || key.contains(['/', '\\', ':']) {
        return Err(io::Error::other("invalid Explorer session identifier"));
    }
    let path = dir.join(key);
    if path.is_symlink() {
        return Err(io::Error::other("symlink in Explorer session"));
    }
    Ok(path)
}
fn put(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.persist(path)?;
    Ok(())
}
fn read(path: &Path) -> io::Result<V> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
fn write(path: &Path, data: &V) -> io::Result<()> {
    put(path, &serde_json::to_vec_pretty(data)?)
}

pub fn sessions(base: &Path) -> Vec<V> {
    let mut all: Vec<_> = fs::read_dir(base)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            if !e.file_type().ok()?.is_dir() {
                return None;
            }
            let mut meta = read(&safe(&e.path(), "meta.json").ok()?).ok()?;
            if !meta.is_object() {
                return None;
            }
            meta["sessionId"] = json!(e.file_name().to_str()?);
            Some(meta)
        })
        .collect();
    all.sort_by_key(|m| std::cmp::Reverse(m["lastAccessedAt"].as_i64()));
    all
}
pub fn clean(base: &Path, age: i64) -> io::Result<usize> {
    let mut removed = 0;
    for m in sessions(base) {
        if m["lastAccessedAt"]
            .as_i64()
            .is_some_and(|t| now().saturating_sub(t) > age)
        {
            let dir = safe(base, text(&m["sessionId"]))?;
            fs::remove_dir_all(dir)?;
            removed += 1;
        }
    }
    Ok(removed)
}
fn maps(s: &mut V, encode: bool) {
    for k in ["inputs", "stages", "forks"] {
        if encode {
            if let Some(obj) = s[k].as_object() {
                s[k] = json!(obj.iter().collect::<Vec<_>>());
            }
        } else if !s[k].is_object() {
            s[k] = list(&s[k])
                .iter()
                .filter_map(|pair| Some((pair[0].as_str()?.into(), pair[1].clone())))
                .collect::<serde_json::Map<_, _>>()
                .into();
        }
    }
}
fn history(stack: &V, encode: bool) -> V {
    let mut entries = list(stack).to_vec();
    for e in &mut entries {
        maps(&mut e["snapshot"], encode);
    }
    entries.into()
}
fn cache_path(dir: &Path, input: &str, stage: &str) -> io::Result<PathBuf> {
    safe(&safe(dir, "cache")?, &format!("{input}-{stage}.jsonl"))
}
pub fn cache_write(dir: &Path, item: &V) -> io::Result<V> {
    let file = cache_path(dir, text(&item["inputId"]), text(&item["stageId"]))?;
    let mut bytes = vec![];
    for record in list(&item["records"]) {
        serde_json::to_writer(&mut bytes, record)?;
        bytes.push(10)
    }
    put(&file, &bytes)?;
    let mut m = json!({"cacheKey":item["key"],"file":format!("cache/{}",file.file_name().unwrap().to_string_lossy())});
    for key in [
        "key",
        "recordCount",
        "fieldNames",
        "sizeBytes",
        "computedAt",
        "computeTimeMs",
    ] {
        m[key] = item[key].clone()
    }
    Ok(m)
}
pub fn cache_all(dir: &Path, cache: &V) -> io::Result<Vec<V>> {
    cache
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .map(|item| cache_write(dir, item))
        .collect()
}
pub fn cache_read(dir: &Path, entry: &V) -> io::Result<V> {
    let key = text(&entry["key"]);
    let (input, stage) = key.split_once(':').unwrap_or((key, key));
    let file = cache_path(dir, input, stage)?;
    let rows: Vec<V> = fs::read_to_string(file)?
        .lines()
        .filter_map(|s| serde_json::from_str(s).ok())
        .collect();
    let mut item = json!({"key":key,"inputId":input,"stageId":stage,"records":rows,"lines":[],"spillFile":null});
    for k in [
        "recordCount",
        "fieldNames",
        "sizeBytes",
        "computedAt",
        "computeTimeMs",
    ] {
        item[k] = entry[k].clone();
    }
    Ok(item)
}
fn file_paths(s: &V) -> Vec<&str> {
    s["inputs"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter(|v| v["source"]["kind"] == "file")
        .filter_map(|v| v["source"]["path"].as_str())
        .collect()
}
pub fn save(base: &Path, s: &V) -> io::Result<()> {
    let dir = safe(base, text(&s["sessionId"]))?;
    let cache = cache_all(&dir, &s["cache"])?;
    let size = cache
        .iter()
        .map(|x| x["sizeBytes"].as_u64().unwrap_or_default())
        .sum::<u64>();
    let mut pipeline = snapshot(s);
    maps(&mut pipeline, true);
    let mut session = json!({"sessionId":s["sessionId"],"createdAt":now(),"lastAccessedAt":now()});
    if s["sessionName"].is_string() {
        session["name"] = s["sessionName"].clone();
    }
    let mut meta = session.clone();
    session["version"] = 1.into();
    session["pipeline"] = pipeline;
    session["cacheConfig"] = s["cacheConfig"].clone();
    session["cacheManifest"] = cache.into();
    for k in ["undoStack", "redoStack"] {
        session[k] = history(&s[k], true);
    }
    let ids = path(s);
    let mut summary = ids
        .iter()
        .take(5)
        .map(|id| text(&s["stages"][text(id)]["config"]["operationName"]))
        .collect::<Vec<_>>()
        .join(" | ");
    if ids.len() > 5 {
        summary.push_str(&format!(" (+{} more)", ids.len() - 5));
    }
    if ids.is_empty() {
        summary = "empty pipeline".into();
    }
    meta["pipelineSummary"] = summary.into();
    meta["stageCount"] = ids.len().into();
    meta["inputPaths"] = json!(file_paths(s));
    meta["cacheSizeBytes"] = size.into();
    write(&dir.join("session.json"), &session)?;
    write(&dir.join("meta.json"), &meta)
}
pub fn load(base: &Path, key: &str) -> io::Result<V> {
    let dir = safe(base, key)?;
    let file = safe(&dir, "session.json")?;
    let mut data = read(&file)?;
    if data["version"] != 1 || data["sessionId"] != key || !data["pipeline"].is_object() {
        return Err(io::Error::other("invalid Explorer session"));
    }
    data["lastAccessedAt"] = now().into();
    write(&file, &data)?;
    let meta = safe(&dir, "meta.json")?;
    if let Ok(mut m) = read(&meta) {
        if m.is_object() {
            m["lastAccessedAt"] = data["lastAccessedAt"].clone();
            write(&meta, &m)?;
        }
    }
    Ok(data)
}
pub fn hydrate(base: &Path, data: &V) -> io::Result<V> {
    let mut s = initial();
    let dir = safe(base, text(&data["sessionId"]))?;
    for &k in FIELDS {
        s[k] = data["pipeline"][k].clone();
    }
    maps(&mut s, false);
    for k in ["undoStack", "redoStack"] {
        s[k] = history(&data[k], false)
    }
    s["sessionDir"] = json!(dir);
    s["sessionId"] = data["sessionId"].clone();
    if data["name"].is_string() {
        s["sessionName"] = data["name"].clone();
    }
    if data["cacheConfig"].is_object() {
        s["cacheConfig"] = data["cacheConfig"].clone();
    }
    Ok(s)
}
#[cfg(test)]
pub fn api(method: &str, q: &V) -> io::Result<V> {
    let dir = Path::new(text(&q[0]));
    let key = text(&q[1]);
    let file = || safe(dir, key);
    match method {
        "save" => save(dir, &q[1])?,
        "saveAs" => {
            let mut s = q[1].clone();
            s["sessionId"] = id().into();
            s["sessionName"] = q[2].clone();
            save(dir, &s)?;
            return Ok(s["sessionId"].clone());
        }
        "rename" => {
            for name in ["meta.json", "session.json"] {
                let f = safe(&file()?, name)?;
                if let Ok(mut data) = read(&f) {
                    data["name"] = q[2].clone();
                    write(&f, &data)?;
                }
            }
        }
        "load" => return load(dir, key),
        "hydrate" => return hydrate(dir, &q[1]),
        "list" => return Ok(sessions(dir).into()),
        "clean" => return Ok(clean(dir, q[1].as_i64().unwrap_or(604800000))?.into()),
        "delete" => {
            if file()?.exists() {
                fs::remove_dir_all(file()?)?
            }
        }
        "verifyInputFiles" => {
            return Ok(json!(file_paths(&hydrate(dir, &q[1])?)
                .into_iter()
                .filter(|p| !Path::new(p).exists())
                .collect::<Vec<_>>()))
        }
        "findByInputPath" => {
            return Ok(sessions(dir)
                .into_iter()
                .find(|m| {
                    list(&m["inputPaths"])
                        .iter()
                        .any(|p| Path::new(text(p)).file_name() == Path::new(key).file_name())
                })
                .unwrap_or_default())
        }
        "writeCache" => return cache_write(dir, &q[1]),
        "readCache" => return cache_read(dir, &q[1]),
        "writeAllCaches" => return Ok(cache_all(dir, &q[1])?.into()),
        "removeCache" => {
            let _ = fs::remove_file(cache_path(dir, key, text(&q[2]))?);
        }
        "clearAll" => {
            let _ = fs::remove_dir_all(safe(dir, "cache")?);
        }
        "init" => fs::create_dir_all(safe(dir, "cache")?)?,
        _ => panic!("missing session method {method}"),
    }
    Ok(V::Null)
}
