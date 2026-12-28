//! Pipeline state uses the Explorer session schema. Maps are JSON objects in
//! memory and convert to ordered key/value pairs when saving sessions.
use serde_json::{json, Value as V};
use std::sync::atomic::{AtomicU64, Ordering};

pub const HISTORY: usize = 200;
pub const EDITS: &[&str] = &[
    "ADD_STAGE",
    "DELETE_STAGE",
    "UPDATE_STAGE_ARGS",
    "TOGGLE_STAGE",
    "INSERT_STAGE_BEFORE",
    "CREATE_FORK",
    "DELETE_FORK",
    "ADD_INPUT",
    "REMOVE_INPUT",
    "REORDER_STAGE",
];
pub const FIELDS: &[&str] = &[
    "stages",
    "forks",
    "inputs",
    "activeInputId",
    "activeForkId",
    "cursorStageId",
];
pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
pub fn id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "{:x}-{:x}-{:x}",
        now(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}
pub fn text(v: &V) -> &str {
    v.as_str().unwrap_or_default()
}
pub fn list(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub fn initial() -> V {
    let main = id();
    json!({"stages":{},"forks":{(main.clone()):{"id":main,"name":"main","forkPointStageId":null,"parentForkId":null,"stageIds":[],"createdAt":now()}},
        "inputs":{},"activeInputId":id(),"activeForkId":main,"cursorStageId":null,"focusedPanel":"pipeline","cache":{},
        "cacheConfig":{"maxMemoryBytes":536870912,"cachePolicy":"all","pinnedStageIds":[]},
        "inspector":{"viewMode":"table","scrollOffset":0,"searchQuery":null,"highlightedColumn":null},
        "executing":false,"lastError":null,"undoStack":[],"redoStack":[],"sessionId":id(),"sessionDir":""})
}
pub fn snapshot(state: &V) -> V {
    FIELDS
        .iter()
        .map(|&k| (k.into(), state[k].clone()))
        .collect::<serde_json::Map<_, _>>()
        .into()
}
pub fn describe(a: &V) -> String {
    let op = text(&a["config"]["operationName"]);
    match text(&a["type"]) {
        "ADD_STAGE" => format!("Add {op} stage"),
        "INSERT_STAGE_BEFORE" => format!("Insert {op} stage"),
        "DELETE_STAGE" => "Delete stage".into(),
        "UPDATE_STAGE_ARGS" => "Update stage arguments".into(),
        "TOGGLE_STAGE" => "Toggle stage enabled".into(),
        "CREATE_FORK" => format!("Create fork {}", a["name"]),
        "DELETE_FORK" => "Delete fork".into(),
        "ADD_INPUT" => format!("Add input {}", a["label"]),
        "REMOVE_INPUT" => "Remove input".into(),
        "REORDER_STAGE" => format!("Move stage {}", text(&a["direction"])),
        name => name.into(),
    }
}
pub fn path(s: &V) -> &[V] {
    list(&s["forks"][text(&s["activeForkId"])]["stageIds"])
}
fn index(ids: &[V], id: &V) -> Option<usize> {
    ids.iter().position(|v| v == id)
}
fn rebuild(s: &mut V, fork: &str, ids: Vec<V>) {
    for (i, id) in ids.iter().enumerate() {
        let stage = &mut s["stages"][text(id)];
        stage["position"] = i.into();
        stage["parentId"] = if i == 0 { V::Null } else { ids[i - 1].clone() };
        stage["childIds"] = json!(ids.get(i + 1).into_iter().collect::<Vec<_>>());
    }
    s["forks"][fork]["stageIds"] = ids.into();
}
fn invalidate(s: &mut V, ids: &[V]) {
    if let Some(map) = s["cache"].as_object_mut() {
        map.retain(|k, _| !ids.iter().any(|id| k.ends_with(&format!(":{}", text(id)))));
    }
}
fn move_pos(old: Option<usize>, up: bool, n: usize) -> Option<usize> {
    if n == 0 {
        return None;
    }
    Some(match old {
        None => 0,
        Some(i) if up => i.saturating_sub(1),
        Some(i) => (i + 1).min(n - 1),
    })
}
pub fn reduce(s: &mut V, a: &V) -> bool {
    let op = text(&a["type"]);
    if matches!(op, "UNDO" | "REDO") {
        let (from, to) = if op == "UNDO" {
            ("undoStack", "redoStack")
        } else {
            ("redoStack", "undoStack")
        };
        let Some(entry) = s[from].as_array_mut().and_then(Vec::pop) else {
            return false;
        };
        let save = json!({"label":entry["label"],"snapshot":snapshot(s),"timestamp":now()});
        s[to].as_array_mut().unwrap().push(save);
        for &k in FIELDS {
            s[k] = entry["snapshot"][k].clone();
        }
        s["cache"] = json!({});
        s["lastError"] = V::Null;
        return true;
    }
    let edit = EDITS.contains(&op).then(|| snapshot(s));
    if change(s, a).is_none() {
        return false;
    }
    if let Some(previous) = edit {
        let stack = s["undoStack"].as_array_mut().unwrap();
        stack.push(json!({"snapshot":previous,"label":describe(a),"timestamp":now()}));
        if stack.len() > HISTORY {
            stack.drain(..stack.len() - HISTORY);
        }
        s["redoStack"] = json!([]);
    }
    true
}
fn change(s: &mut V, a: &V) -> Option<()> {
    let op = text(&a["type"]);
    let sid = text(&a["stageId"]);
    let fork = text(&s["activeForkId"]).to_owned();
    match op {
        "ADD_STAGE" | "INSERT_STAGE_BEFORE" => {
            let mut ids = s["forks"][&fork]["stageIds"].as_array()?.clone();
            let i = if op == "ADD_STAGE" {
                index(&ids, &a["afterStageId"])
                    .map(|i| i + 1)
                    .unwrap_or(ids.len())
            } else {
                index(&ids, &a["beforeStageId"])?
            };
            let key = id();
            ids.insert(i, json!(key));
            s["stages"][&key] = json!({"id":key,"config":a["config"],"forkId":fork});
            invalidate(s, &ids[i..]);
            rebuild(s, &fork, ids);
            s["cursorStageId"] = key.into();
        }
        "DELETE_STAGE" | "UPDATE_STAGE_ARGS" | "TOGGLE_STAGE" | "REORDER_STAGE" => {
            let stage = &s["stages"][sid];
            let f = stage["forkId"].as_str()?.to_owned();
            let mut ids = s["forks"][&f]["stageIds"].as_array()?.clone();
            let i = index(&ids, &a["stageId"])?;
            let mut start = i;
            match op {
                "UPDATE_STAGE_ARGS" => {
                    if stage["config"]["args"] == a["args"] {
                        return None;
                    }
                    s["stages"][sid]["config"]["args"] = a["args"].clone()
                }
                "TOGGLE_STAGE" => {
                    s["stages"][sid]["config"]["enabled"] =
                        json!(stage["config"]["enabled"] != true)
                }
                "DELETE_STAGE" => {
                    s["stages"].as_object_mut()?.shift_remove(sid);
                    ids.remove(i);
                    s["cursorStageId"] = ids
                        .get(i)
                        .or_else(|| ids.last())
                        .cloned()
                        .unwrap_or_default();
                    if s["lastError"]["stageId"] == sid {
                        s["lastError"] = V::Null;
                    }
                    invalidate(s, &[a["stageId"].clone()]);
                }
                _ => {
                    let other = move_pos(Some(i), a["direction"] == "up", ids.len())?;
                    if other == i {
                        return None;
                    }
                    start = start.min(other);
                    ids.swap(i, other)
                }
            }
            invalidate(s, &ids[start..]);
            rebuild(s, &f, ids);
        }
        "CREATE_FORK" => {
            let key = id();
            s["forks"][&key] = json!({"id":key,"name":a["name"],"forkPointStageId":a["atStageId"],"parentForkId":fork,"stageIds":[],"createdAt":now()});
            s["activeForkId"] = key.into();
        }
        "DELETE_FORK" => {
            let key = text(&a["forkId"]);
            let parent = s["forks"][key]["parentForkId"].as_str()?.to_owned();
            let f = s["forks"].as_object_mut()?.shift_remove(key)?;
            for stage in list(&f["stageIds"]) {
                s["stages"].as_object_mut()?.shift_remove(text(stage));
            }
            invalidate(s, list(&f["stageIds"]));
            s["activeForkId"] = parent.into();
            s["cursorStageId"] = V::Null;
        }
        "SWITCH_FORK" => {
            s["activeForkId"] = a["forkId"].clone();
            s["cursorStageId"] = V::Null;
        }
        "ADD_INPUT" => {
            let key = id();
            s["inputs"][&key] = json!({"id":key,"source":a["source"],"label":a["label"]});
            s["activeInputId"] = key.into();
        }
        "REMOVE_INPUT" => {
            let key = text(&a["inputId"]);
            let inputs = s["inputs"].as_object_mut()?;
            if inputs.len() < 2 {
                return None;
            }
            inputs.shift_remove(key)?;
            let next = inputs.keys().next()?.clone();
            if s["activeInputId"] == key {
                s["activeInputId"] = next.into()
            }
        }
        "SWITCH_INPUT" => s["activeInputId"] = a["inputId"].clone(),
        "MOVE_CURSOR" => {
            let ids = path(s);
            s["cursorStageId"] = ids[move_pos(
                index(ids, &s["cursorStageId"]),
                a["direction"] == "up",
                ids.len(),
            )?]
            .clone();
        }
        "SET_CURSOR" => s["cursorStageId"] = a["stageId"].clone(),
        "CACHE_RESULT" => {
            s["cache"][format!("{}:{sid}", text(&a["inputId"]))] = a["result"].clone()
        }
        "INVALIDATE_STAGE" => invalidate(s, &[a["stageId"].clone()]),
        "PIN_STAGE" => {
            let ids = s["cacheConfig"]["pinnedStageIds"].as_array_mut()?;
            if let Some(i) = index(ids, &a["stageId"]) {
                ids.remove(i);
            } else {
                ids.push(a["stageId"].clone());
            }
        }
        "SET_CACHE_POLICY" => s["cacheConfig"]["cachePolicy"] = a["policy"].clone(),
        "SET_ERROR" => s["lastError"] = json!({"stageId":sid,"message":a["message"]}),
        "CLEAR_ERROR" => s["lastError"] = V::Null,
        "SET_EXECUTING" => s["executing"] = a["executing"].clone(),
        "TOGGLE_FOCUS" => {
            s["focusedPanel"] = if s["focusedPanel"] == "pipeline" {
                "inspector"
            } else {
                "pipeline"
            }
            .into()
        }
        "MOVE_COLUMN_HIGHLIGHT" => {
            let n = a["fieldCount"].as_u64()? as usize;
            let left = a["direction"] == "left";
            let current = s["inspector"]["highlightedColumn"]
                .as_u64()
                .map(|n| n as usize);
            let new = if current.is_none() && left {
                n.checked_sub(1)?
            } else {
                move_pos(current, left, n)?
            };
            s["inspector"]["highlightedColumn"] = new.into();
        }
        "CLEAR_COLUMN_HIGHLIGHT" => s["inspector"]["highlightedColumn"] = V::Null,
        "SET_VIEW_MODE" => s["inspector"]["viewMode"] = a["viewMode"].clone(),
        "SET_SESSION_NAME" => s["sessionName"] = a["name"].clone(),
        _ => return None,
    }
    Some(())
}

pub fn known(name: &str) -> bool {
    matches!(name, "tochart" | "parsedate" | "fromxls" | "expandjson")
        || include_str!("../../options.tsv")
            .lines()
            .any(|l| l.split('\t').next() == Some(name))
}
pub fn escape(arg: &str) -> String {
    if !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.,/:=@+%^~".contains(c))
    {
        return arg.into();
    }
    if !arg.contains('\'') {
        return format!("'{arg}'");
    }
    format!("$'{}'", arg.replace('\\', "\\\\").replace('\'', "\\'"))
}
pub fn export(s: &V, input: &V, mode: &str) -> String {
    let input = if input.is_null() {
        &s["inputs"][text(&s["activeInputId"])]
    } else {
        input
    };
    let mut lines = vec![];
    for id in path(s) {
        let cfg = &s["stages"][text(id)]["config"];
        if cfg["enabled"] != true {
            continue;
        }
        let name = text(&cfg["operationName"]);
        let mut args = vec![];
        if mode != "chain" && known(name) {
            args.push("recs".into());
        }
        args.push(name.to_owned());
        for a in list(&cfg["args"]) {
            args.push(escape(text(a)));
        }
        if mode != "chain" && lines.is_empty() && input["source"]["kind"] == "file" {
            args.push(escape(text(&input["source"]["path"])))
        }
        lines.push(args.join(" "));
    }
    match mode {
        "chain" if lines.is_empty() => "recs chain".into(),
        "chain" => format!("recs chain {}", lines.join(" \\| ")),
        "script" if lines.is_empty() => "#!/usr/bin/env bash\n".into(),
        "script" => format!("#!/usr/bin/env bash\n{}\n", lines.join(" \\\n  | ")),
        _ => lines.join(" | "),
    }
}
pub fn output<'a>(s: &'a V, id: &str) -> &'a V {
    &s["cache"][format!("{}:{id}", text(&s["activeInputId"]))]
}
pub fn kind(name: &str) -> &'static str {
    match name {
        "sort" => "reorder",
        "grep" => "filter",
        "collate" | "substream" => "aggregate",
        v if v.starts_with("from") => "input",
        _ => "transform",
    }
}
pub fn delta(s: &V, id: &str) -> V {
    let curr = output(s, id);
    let stage = &s["stages"][id];
    if curr.is_null() || stage.is_null() {
        return V::Null;
    }
    let parent = output(s, text(&stage["parentId"]));
    let fields = |a: &V, b: &V| {
        if parent.is_null() {
            0
        } else {
            list(&a["fieldNames"])
                .iter()
                .filter(|f| !list(&b["fieldNames"]).contains(f))
                .count()
        }
    };
    let is_text = list(&curr["records"]).is_empty() && !list(&curr["lines"]).is_empty();
    json!({"kind":kind(text(&stage["config"]["operationName"])),"parentCount":parent["recordCount"],
        "outputCount":if is_text{list(&curr["lines"]).len().into()}else{curr["recordCount"].clone()},
        "fieldsAdded":fields(curr,parent),"fieldsRemoved":fields(parent,curr),"isTextOutput":is_text})
}
