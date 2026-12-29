//! Production stores paged results on disk. The in-memory LRU and spill
//! helpers below run the original library compatibility tests.
use super::model::*;
use serde_json::Value as V;
#[cfg(test)]
use serde_json::{json, Map};
#[cfg(test)]
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
#[cfg(test)]
const SPILL: u64 = 50 * 1024 * 1024;
pub fn retain(config: &V, stage: &V) -> bool {
    match text(&config["cachePolicy"]) {
        "none" => false,
        "selective" => list(&config["pinnedStageIds"]).contains(stage),
        _ => true,
    }
}
#[cfg(test)]
fn size(item: &V) -> u64 {
    if item["spillFile"].is_string() {
        0
    } else {
        item["sizeBytes"].as_u64().unwrap_or_default()
    }
}
#[cfg(test)]
fn remove(entries: &mut Map<String, V>, dir: Option<&Path>, key: &str) {
    if let Some(item) = entries.shift_remove(key) {
        if let (Some(root), Some(file)) = (dir, item["spillFile"].as_str()) {
            let path = Path::new(file);
            if path.parent() == Some(root)
                && path
                    .file_name()
                    .is_some_and(|s| s.to_string_lossy().starts_with("recs-cache-"))
            {
                let _ = fs::remove_file(path);
            }
        }
    }
}
#[cfg(test)]
fn spill(item: &V, dir: &Path) -> io::Result<V> {
    fs::create_dir_all(dir)?;
    let mut f = tempfile::Builder::new()
        .prefix("recs-cache-")
        .tempfile_in(dir)?;
    for r in list(&item["records"]) {
        serde_json::to_writer(&mut f, r)?;
        f.write_all(b"\n")?;
    }
    let (_, path) = f.keep()?;
    Ok(json!(path))
}
#[cfg(test)]
pub fn put(entries: &mut Map<String, V>, config: &V, mut item: V, dir: Option<&Path>) {
    let pinned = list(&config["pinnedStageIds"]);
    if !retain(config, &item["stageId"]) {
        return;
    }
    let key = format!("{}:{}", text(&item["inputId"]), text(&item["stageId"]));
    remove(entries, dir, &key);
    if let Some(dir) = dir.filter(|_| size(&item) > SPILL) {
        if let Ok(path) = spill(&item, dir) {
            item["spillFile"] = path;
            item["records"] = json!([]);
        }
    }
    let limit = config["maxMemoryBytes"]
        .as_u64()
        .filter(|n| *n > 0)
        .unwrap_or(512 * 1024 * 1024);
    let mut total = entries
        .values()
        .fold(size(&item), |n, v| n.saturating_add(size(v)));
    while total > limit {
        let Some((old, value)) = entries
            .iter()
            .find(|(_, v)| !pinned.contains(&v["stageId"]))
            .or_else(|| entries.iter().next())
        else {
            break;
        };
        let old = old.clone();
        total = total.saturating_sub(size(value));
        remove(entries, dir, &old);
    }
    entries.insert(key, item);
}

// The original CacheManager library also exposes these methods separately.
// Its stage fingerprint is distinct from the input:stage session map key.
#[cfg(test)]
pub fn api(method: &str, q: &V) -> V {
    use sha2::{Digest, Sha256};
    let mut entries = q[0].as_object().unwrap().clone();
    let cfg = &q[1];
    let dir = q[2].as_str().map(Path::new);
    let args = &q[3];
    let a = &args[0];
    let b = &args[1];
    let key = format!("{}:{}", text(a), text(b));
    let mut result = V::Null;
    match method {
        "threshold" => result = SPILL.into(),
        "size" => result = entries.len().into(),
        "memory" => result = entries.values().map(size).sum::<u64>().into(),
        "has" => result = entries.contains_key(&key).into(),
        "get" => {
            if let Some(mut item) = entries.shift_remove(&key) {
                if let Some(path) = item["spillFile"].as_str() {
                    if let Ok(data) = fs::read_to_string(path) {
                        let rows: Vec<V> = data
                            .lines()
                            .filter_map(|l| serde_json::from_str(l).ok())
                            .collect();
                        item["records"] = rows.into();
                    } else {
                        return json!([entries, null]);
                    }
                }
                result = item.clone();
                entries.insert(key, item);
            }
        }
        "put" => put(&mut entries, cfg, a.clone(), dir),
        "clear" | "fromMap" | "updateConfig" => {
            if method != "updateConfig" || cfg["cachePolicy"] == "none" {
                for key in entries.keys().cloned().collect::<Vec<_>>() {
                    remove(&mut entries, dir, &key);
                }
            }
            if method == "fromMap" {
                for v in a.as_object().unwrap().values() {
                    put(&mut entries, cfg, v.clone(), dir);
                }
            }
        }
        "invalidateStage" | "invalidateCascade" => {
            let ids = if method == "invalidateStage" {
                std::slice::from_ref(a)
            } else {
                let stage = &args[2][text(a)];
                let ids = list(&b[text(&stage["forkId"])]["stageIds"]);
                &ids[ids.iter().position(|v| v == a).unwrap_or(ids.len())..]
            };
            for key in entries
                .iter()
                .filter(|(_, v)| ids.contains(&v["stageId"]))
                .map(|(k, _)| k.clone())
                .collect::<Vec<_>>()
            {
                remove(&mut entries, dir, &key);
            }
        }
        "key" => {
            let mut parent = text(a).to_owned();
            for stage in list(b).iter().take(args[2].as_u64().unwrap() as usize + 1) {
                let c = &stage["config"];
                let material = format!(
                    "{parent}|{}|{}|{}",
                    text(&c["operationName"]),
                    c["args"],
                    c["enabled"]
                );
                parent = format!("{:x}", Sha256::digest(material))[..16].to_owned();
            }
            result = parent.into();
        }
        _ => panic!("unknown cache method {method}"),
    }
    json!([entries, result])
}
