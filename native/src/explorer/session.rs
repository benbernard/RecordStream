//! Explorer session files are shared with the TS edition. Never take a path
//! from a saved manifest as authority to overwrite or delete arbitrary files.
use super::model::*;
use serde_json::{json, Value as V};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub fn directory(base: &Path, s: &V) -> io::Result<PathBuf> {
    safe(base, text(&s["sessionId"]))
}

pub fn cache_dir(dir: &Path) -> io::Result<PathBuf> {
    let cache = safe(dir, "cache")?;
    fs::create_dir_all(&cache)?;
    Ok(cache)
}

// A generated basename, never a path read from a manifest. We do not trust
// the serialized "file" field, including on cache eviction and Save As.
pub fn artifact(dir: &Path, token: &str) -> io::Result<PathBuf> {
    if !token.starts_with("data-") || !token.ends_with(".jsonl") {
        return Err(io::Error::other("invalid Explorer cache file"));
    }
    safe(&safe(dir, "cache")?, token)
}

/// Only collect our own unpublished files, never arbitrary manifest paths,
/// legacy caches or the working files of an active Explorer.
#[cfg(target_os = "linux")]
pub fn clean_interrupted(dir: &Path, live: &std::collections::HashSet<String>) {
    if !Path::new("/proc/self").is_dir() {
        return;
    }
    let Ok(entries) = safe(dir, "cache").and_then(fs::read_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some((pid, nonce)) = name
            .strip_prefix("data-worker-")
            .and_then(|v| v.strip_suffix(".jsonl"))
            .and_then(|v| v.split_once('-'))
        else {
            continue;
        };
        let Ok(pid) = pid.parse::<u32>() else {
            continue;
        };
        if nonce.len() != 6
            || !nonce.bytes().all(|b| b.is_ascii_alphanumeric())
            || live.contains(&name)
            || !matches!(
                Path::new("/proc").join(pid.to_string()).try_exists(),
                Ok(false)
            )
        {
            continue;
        }
        if let Ok(file) = artifact(dir, &name) {
            let _ = fs::remove_file(file);
        }
    }
}

pub fn absolute(file: &str) -> PathBuf {
    let path = Path::new(file);
    path.canonicalize()
        .unwrap_or_else(|_| env::current_dir().unwrap_or_default().join(path))
}

pub fn matches(base: &Path, path: &str) -> Vec<V> {
    let key = absolute(path);
    sessions(base)
        .into_iter()
        .filter(|meta| {
            list(&meta["inputPaths"])
                .iter()
                .any(|v| absolute(text(v)) == key)
        })
        .collect()
}

pub fn resolve(base: &Path, query: &str) -> io::Result<String> {
    if query.is_empty() {
        return Err(io::Error::other("Missing session ID or name"));
    }
    if safe(base, query).is_ok_and(|p| p.is_dir()) {
        return Ok(query.into());
    }
    let matching = sessions(base);
    let mut names = matching.iter().filter(|m| m["name"] == query);
    let Some(hit) = names.next() else {
        return Err(io::Error::other(format!(
            "No session '{query}'. Run recs explorer --list"
        )));
    };
    if names.next().is_some() {
        return Err(io::Error::other(format!(
            "Ambiguous session '{query}'. Choose an ID from recs explorer --list"
        )));
    }
    Ok(text(&hit["sessionId"]).into())
}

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

/// Hold a stable file open across atomic session.json replacements. The OS
/// releases the lock on exit, including when the terminal dies mid-save.
pub fn writer(dir: &Path) -> io::Result<fs::File> {
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(safe(dir, "session.lock")?)?;
    file.try_lock().map_err(|e| match e {
        fs::TryLockError::WouldBlock => io::Error::new(
            io::ErrorKind::WouldBlock,
            "Session already open in another terminal. Close it there and try again.",
        ),
        fs::TryLockError::Error(e) => e,
    })?;
    Ok(file)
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
    Ok(crate::extensions::json_value(&fs::read(path)?)?)
}
fn write(path: &Path, data: &V) -> io::Result<()> {
    put(path, &serde_json::to_vec(data)?)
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
            let summary = safe(&e.path(), "meta.json").ok()?;
            let session = safe(&e.path(), "session.json").ok()?;
            let modified = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
            let mut meta = (modified(&summary) >= modified(&session))
                .then(|| read(&summary).ok())
                .flatten()
                .filter(V::is_object)
                .or_else(|| {
                    // The process may have stopped after the atomic session
                    // rename but before replacing its picker summary.
                    let data = read(&session).ok()?;
                    if data["version"] != 1
                        || data["sessionId"] != e.file_name().to_str()?
                        || !data["pipeline"].is_object()
                    {
                        return None;
                    }
                    let state = hydrate(base, &data).ok()?;
                    validate(&state).ok()?;
                    Some(metadata(&state, &data))
                })?;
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
            let _guard = match writer(&dir) {
                Ok(guard) => guard,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::NotFound
                    ) =>
                {
                    continue
                }
                Err(e) => return Err(e),
            };
            // A writer may have finished between listing and locking.
            if read(&safe(&dir, "meta.json")?)
                .is_ok_and(|v| v["lastAccessedAt"] != m["lastAccessedAt"])
            {
                continue;
            }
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
        if e["snapshot"].is_object() {
            maps(&mut e["snapshot"], encode);
        }
    }
    entries.into()
}
fn cache_path(dir: &Path, input: &str, stage: &str) -> io::Result<PathBuf> {
    safe(&safe(dir, "cache")?, &format!("{input}-{stage}.jsonl"))
}
pub fn cache_write(dir: &Path, item: &V) -> io::Result<V> {
    if item["paged"] == true || item["legacy"] == true {
        return Ok(item.clone());
    }
    let file = cache_path(dir, text(&item["inputId"]), text(&item["stageId"]))?;
    let mut bytes = vec![];
    for record in list(&item["records"]) {
        serde_json::to_writer(&mut bytes, record)?;
        bytes.push(10)
    }
    put(&file, &bytes)?;
    let mut m = json!({"cacheKey":item["key"],"file":format!("cache/{}",file.file_name().unwrap().to_string_lossy())});
    if !list(&item["lines"]).is_empty() {
        m["lines"] = item["lines"].clone();
    }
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
#[cfg(test)]
pub fn cache_all(dir: &Path, cache: &V) -> io::Result<Vec<V>> {
    cache
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .map(|item| cache_write(dir, item))
        .collect()
}
pub fn cache_read(dir: &Path, entry: &V) -> io::Result<V> {
    if entry["paged"] == true {
        if let Some(token) = entry["token"].as_str() {
            let stat = fs::metadata(artifact(dir, token)?)?;
            if !stat.is_file() || Some(stat.len()) != entry["sizeBytes"].as_u64() {
                return Err(io::Error::other("incomplete Explorer cache"));
            }
        } else if entry["direct"] != true {
            return Err(io::Error::other("missing Explorer cache"));
        }
        return Ok(entry.clone());
    }
    let key = text(&entry["key"]);
    let (input, stage) = key.split_once(':').unwrap_or((key, key));
    let file = cache_path(dir, input, stage)?;
    let rows: Vec<V> = fs::read_to_string(file)?
        .lines()
        .filter_map(|s| crate::extensions::json_value(s.as_bytes()).ok())
        .collect();
    let mut item = json!({"key":key,"inputId":input,"stageId":stage,"records":rows,"lines":[],"spillFile":null});
    if entry["lines"].is_array() {
        item["lines"] = entry["lines"].clone();
    }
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
    let mut paths: Vec<_> = s["inputs"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter(|v| v["source"]["kind"] == "file")
        .filter_map(|v| v["source"]["path"].as_str())
        .collect();
    // Welcome shows the first filename. Match every input when reopening
    // a file, but show which one the selected session will actually open.
    let active = s["inputs"][text(&s["activeInputId"])]["source"]["path"].as_str();
    paths.sort_by_key(|p| Some(*p) != active);
    paths
}
fn metadata(s: &V, session: &V) -> V {
    let mut meta = json!({"sessionId":session["sessionId"],"createdAt":session["createdAt"],"lastAccessedAt":session["lastAccessedAt"]});
    if session["name"].is_string() {
        meta["name"] = session["name"].clone();
    }
    let size = list(&session["cacheManifest"])
        .iter()
        .map(|x| x["sizeBytes"].as_u64().unwrap_or_default())
        .fold(0u64, u64::saturating_add);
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
    meta
}

pub fn save(base: &Path, s: &V) -> io::Result<()> {
    let dir = directory(base, s)?;
    let mut cache = Vec::new();
    for item in s["cache"].as_object().into_iter().flat_map(|m| m.values()) {
        if item["paged"] != true || super::cache::retain(&s["cacheConfig"], &item["stageId"]) {
            cache.push(cache_write(&dir, item)?);
        }
    }
    let mut pipeline = snapshot(s);
    maps(&mut pipeline, true);
    let mut session = json!({"sessionId":s["sessionId"],"createdAt":s["createdAt"].as_i64().unwrap_or_else(now),"lastAccessedAt":now()});
    if s["sessionName"].is_string() {
        session["name"] = s["sessionName"].clone();
    }
    session["version"] = 1.into();
    session["pipeline"] = pipeline;
    for k in ["focusedPanel", "inspector", "lastError", "failures"] {
        session[k] = s[k].clone();
    }
    session["cacheConfig"] = s["cacheConfig"].clone();
    session["cacheManifest"] = cache.into();
    for k in ["undoStack", "redoStack"] {
        session[k] = history(&s[k], true);
    }
    let meta = metadata(s, &session);
    write(&dir.join("session.json"), &session)?;
    write(&dir.join("meta.json"), &meta)
}
fn read_session(base: &Path, key: &str) -> io::Result<V> {
    let dir = safe(base, key)?;
    let file = safe(&dir, "session.json")?;
    let data = read(&file)?;
    if data["version"] != 1 || data["sessionId"] != key || !data["pipeline"].is_object() {
        return Err(io::Error::other("invalid Explorer session"));
    }
    Ok(data)
}
// The standalone v1 session API updates the access timestamp on load. The
// interactive UI saves both files together after validating the recovered
// state, so an invalid or half-updated session is never touched on open.
#[cfg(test)]
fn load(base: &Path, key: &str) -> io::Result<V> {
    let dir = safe(base, key)?;
    let file = safe(&dir, "session.json")?;
    let mut data = read_session(base, key)?;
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
    s["createdAt"] = data["createdAt"].clone();
    if data["focusedPanel"] == "inspector" {
        s["focusedPanel"] = "inspector".into();
    }
    if data["inspector"].is_object() {
        s["inspector"] = data["inspector"].clone();
    }
    if data["lastError"].is_object() {
        s["lastError"] = data["lastError"].clone();
    }
    if data["failures"].is_object() {
        s["failures"] = data["failures"].clone();
    } else if data["lastError"].is_object() && data["lastError"]["sourceUnavailable"] != true {
        let error = &data["lastError"];
        remember_failure(
            &mut s,
            text(&error["stageId"]),
            text(&error["message"]),
            error["cancelled"] == true,
        );
    }
    if data["name"].is_string() {
        s["sessionName"] = data["name"].clone();
    }
    if data["cacheConfig"].is_object() {
        s["cacheConfig"] = data["cacheConfig"].clone();
    }
    Ok(s)
}

fn validate(s: &V) -> io::Result<()> {
    let invalid = || io::Error::other("Invalid Explorer pipeline in saved session");
    let forks = s["forks"].as_object().ok_or_else(invalid)?;
    if !forks.contains_key(text(&s["activeForkId"])) {
        return Err(invalid());
    }
    for (id, f) in forks {
        if f["id"] != *id || !f["stageIds"].is_array() {
            return Err(invalid());
        }
        for sid in list(&f["stageIds"]) {
            let stage = &s["stages"][text(sid)];
            let cfg = &stage["config"];
            if !sid.is_string()
                || stage["id"] != *sid
                || !cfg["args"].is_array()
                || !list(&cfg["args"]).iter().all(V::is_string)
                || !cfg["operationName"].is_string()
                || !(cfg["enabled"].is_null() || cfg["enabled"].is_boolean())
                || !(cfg["external"].is_null() || cfg["external"].is_boolean())
            {
                return Err(invalid());
            }
        }
    }
    for input in s["inputs"].as_object().ok_or_else(invalid)?.values() {
        if !input["source"].is_object() {
            return Err(invalid());
        }
    }
    Ok(())
}

fn upgrade_branches(s: &mut V) {
    // Configuration checks, the saved-command guard and execution must all
    // agree about whether an older stage without the optional flag runs.
    for stage in s["stages"].as_object_mut().unwrap().values_mut() {
        if stage["config"].is_object() && stage["config"]["enabled"].is_null() {
            stage["config"]["enabled"] = true.into();
        }
    }
    // v1 stored paths relative to the launch directory. Keep them usable
    // when the upgraded session is subsequently opened from elsewhere.
    for input in s["inputs"].as_object_mut().unwrap().values_mut() {
        if let Some(p) = input["source"]["path"].as_str() {
            if Path::new(p).is_relative() {
                input["source"]["path"] = json!(absolute(p));
            }
        }
    }
    let names = s["forks"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    for f in names {
        inherit_prefix(s, &f);
    }
    if !path(s).contains(&s["cursorStageId"]) {
        recall_cursor(s);
    }
}

pub fn restore(base: &Path, query: &str) -> io::Result<(V, fs::File)> {
    let key = resolve(base, query)?;
    let guard = writer(&safe(base, &key)?)?;
    let data = read_session(base, &key)?;
    let mut s = hydrate(base, &data)?;
    validate(&s)?;
    let dir = directory(base, &s)?;
    for k in ["undoStack", "redoStack"] {
        for entry in s[k].as_array_mut().unwrap() {
            validate(&entry["snapshot"])?;
            upgrade_branches(&mut entry["snapshot"]);
        }
    }
    for m in list(&data["cacheManifest"]) {
        let Some((input, stage)) = text(&m["key"]).split_once(':') else {
            continue;
        };
        if !stage.is_empty() && s["stages"].get(stage).is_none() {
            continue;
        }
        if m["paged"] == true {
            if m["stageId"] != stage || m["inputId"] != input {
                continue;
            }
            if let Ok(item) = cache_read(&dir, m) {
                s["cache"][text(&m["key"])] = item;
            }
        } else if !super::command::text_output(&s["stages"][stage]["config"]) {
            // v1 TS and the first native release stored JSONL with no index.
            // A zero-row formatter cache cannot be recovered from those files.
            let original = m["legacyStage"].as_str().unwrap_or(stage);
            if let Ok(path) = cache_path(&dir, input, original) {
                if path.is_file() && fs::metadata(&path)?.len() == 0 && m["recordCount"] != 0 {
                    continue;
                }
                if path.is_file() {
                    let mut entry = m.clone();
                    entry["legacy"] = true.into();
                    entry["legacyStage"] = json!(original);
                    entry["inputId"] = json!(input);
                    entry["stageId"] = json!(stage);
                    s["cache"][text(&m["key"])] = entry;
                }
            }
        }
    }
    upgrade_branches(&mut s);
    Ok((s, guard))
}

pub fn legacy_file(dir: &Path, item: &V) -> io::Result<PathBuf> {
    cache_path(dir, text(&item["inputId"]), text(&item["legacyStage"]))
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
