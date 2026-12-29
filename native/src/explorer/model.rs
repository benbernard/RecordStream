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
        "inputs":{},"activeInputId":id(),"activeForkId":main,"cursorStageId":null,"focusedPanel":"pipeline","cache":{},"failures":{},
        "cacheConfig":{"maxMemoryBytes":536870912,"cachePolicy":"all","pinnedStageIds":[]},
        "inspector":{"viewMode":"table","scrollOffset":0,"searchQuery":null,"highlightedColumn":null},
        "executing":false,"lastError":null,"undoStack":[],"redoStack":[],"sessionId":id(),"sessionDir":"","createdAt":now()})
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
// Execution outcomes belong to a particular input and stage. Keep stopped
// stages separate from reusable data so neither cache policy nor switching
// inputs can cause a failed or cancelled command to be started a second time.
pub fn remember_failure(s: &mut V, stage: &str, message: &str, cancelled: bool) {
    let input = text(&s["activeInputId"]);
    let key = format!("{input}:{stage}");
    let error = json!({"inputId":input,"stageId":stage,"message":message,"cancelled":cancelled});
    s["failures"][key] = error.clone();
    s["lastError"] = error;
}

pub fn recall_failure(s: &mut V) {
    let input = text(&s["activeInputId"]);
    let lookup = |id: &str| {
        s["failures"]
            .get(format!("{input}:{id}"))
            .filter(|v| v.is_object())
    };
    let error = if path(s).is_empty() {
        lookup("")
    } else {
        path(s).iter().find_map(|id| lookup(text(id)))
    };
    s["lastError"] = error.cloned().unwrap_or_default();
}

pub fn clear_input_results(s: &mut V, input: &str) {
    for section in ["cache", "failures"] {
        if let Some(results) = s[section].as_object_mut() {
            results.retain(|_, item| item["inputId"] != input);
        }
    }
}

fn invalidate(s: &mut V, ids: &[V], input: Option<&str>) {
    for section in ["cache", "failures"] {
        if let Some(map) = s[section].as_object_mut() {
            map.retain(|k, _| {
                let Some((source, stage)) = k.split_once(':') else {
                    return true;
                };
                input.is_some_and(|id| id != source) || !ids.iter().any(|id| id == stage)
            });
        }
    }
    if ids.contains(&s["lastError"]["stageId"]) {
        s["lastError"] = V::Null;
    }
}

// A v1 fork owns the stages *after* its branch point. A builder branch also
// needs editable stages before that point. Give it independent IDs and reuse
// the immutable cache files. No records are copied, even for very large inputs.
pub fn inherit_prefix(s: &mut V, fork: &str) {
    let branch = &s["forks"][fork];
    let parent = text(&branch["parentForkId"]);
    if parent.is_empty() || branch["includesPrefix"] == true {
        return;
    }
    let parent_ids = list(&s["forks"][parent]["stageIds"]);
    let Some(end) = index(parent_ids, &branch["forkPointStageId"]) else {
        return;
    };
    let prefix = parent_ids[..=end].to_vec();
    let suffix = list(&branch["stageIds"]).to_vec();
    let mut ids = Vec::with_capacity(prefix.len() + suffix.len());
    for old in prefix {
        let mut stage = s["stages"][text(&old)].clone();
        if !stage.is_object() {
            continue;
        }
        let next = id();
        stage["id"] = json!(next);
        stage["forkId"] = json!(fork);
        s["stages"][&next] = stage;
        for section in ["cache", "failures"] {
            let Some(cache) = s[section].as_object_mut() else {
                continue;
            };
            let shared: Vec<_> = cache
                .values()
                .filter(|v| v["stageId"] == old)
                .cloned()
                .collect();
            for mut meta in shared {
                let key = format!("{}:{next}", text(&meta["inputId"]));
                meta["key"] = json!(key);
                meta["stageId"] = json!(next);
                cache.insert(key, meta);
            }
        }
        if let Some(pins) = s["cacheConfig"]["pinnedStageIds"].as_array_mut() {
            if pins.contains(&old) {
                pins.push(json!(next));
            }
        }
        if s["activeForkId"] == fork && s["cursorStageId"] == old {
            s["cursorStageId"] = json!(next);
        }
        ids.push(json!(next));
    }
    ids.extend(suffix);
    rebuild(s, fork, ids);
    s["forks"][fork]["includesPrefix"] = true.into();
}

// Reuse precisely the unchanged prefix of each branch across undo/redo.
// The IDs alone are insufficient: updating an operation preserves its ID.
fn restore(s: &mut V, snapshot: &V) {
    let mut keep = std::collections::HashSet::new();
    if let Some(forks) = snapshot["forks"].as_object() {
        for (k, f) in forks {
            for (a, b) in list(&f["stageIds"])
                .iter()
                .zip(list(&s["forks"][k]["stageIds"]))
            {
                if a != b || snapshot["stages"][text(a)]["config"] != s["stages"][text(b)]["config"]
                {
                    break;
                }
                keep.insert(text(a));
            }
        }
    }
    for section in ["cache", "failures"] {
        let Some(cache) = s[section].as_object_mut() else {
            continue;
        };
        cache.retain(|_, v| {
            let input = text(&v["inputId"]);
            let stage = text(&v["stageId"]);
            (snapshot["inputs"].get(input).is_some() || snapshot["activeInputId"] == input)
                && (stage.is_empty() || keep.contains(stage))
        });
    }
    if s["activeInputId"] != snapshot["activeInputId"]
        || !keep.contains(text(&s["lastError"]["stageId"]))
    {
        s["lastError"] = V::Null;
    }
    for &k in FIELDS {
        s[k] = snapshot[k].clone();
    }
}

pub fn remember_cursor(s: &mut V) {
    let fork = text(&s["activeForkId"]).to_owned();
    s["forks"][fork]["cursor"] = s["cursorStageId"].clone();
}

pub fn recall_cursor(s: &mut V) {
    let cursor = &s["forks"][text(&s["activeForkId"])]["cursor"];
    let ids = path(s);
    s["cursorStageId"] = if ids.contains(cursor) {
        cursor.clone()
    } else {
        ids.last().cloned().unwrap_or_default()
    };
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
        restore(s, &entry["snapshot"]);
        return true;
    }
    let edit = EDITS.contains(&op).then(|| snapshot(s));
    if change(s, a).is_none() {
        return false;
    }
    // A pasted pipeline was checked as a whole before the first edit.
    // Keep one undo entry, including when replacing a stage in the middle.
    if matches!(
        op,
        "ADD_STAGE" | "INSERT_STAGE_BEFORE" | "UPDATE_STAGE_ARGS"
    ) {
        for cfg in list(&a["following"]) {
            let next = json!({"type":"ADD_STAGE","afterStageId":s["cursorStageId"],"config":cfg});
            change(s, &next);
        }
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
            invalidate(s, &ids[i..], None);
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
                    let mut cfg = stage["config"].clone();
                    if a["config"].is_object() {
                        cfg = a["config"].clone();
                        cfg["enabled"] = stage["config"]["enabled"].clone();
                    } else {
                        cfg["args"] = a["args"].clone();
                    }
                    if stage["config"] == cfg {
                        return (!list(&a["following"]).is_empty()).then_some(());
                    }
                    s["stages"][sid]["config"] = cfg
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
                    invalidate(s, &[a["stageId"].clone()], None);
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
            invalidate(s, &ids[start..], None);
            rebuild(s, &f, ids);
        }
        "CREATE_FORK" => {
            remember_cursor(s);
            let key = id();
            s["forks"][&key] = json!({"id":key,"name":a["name"],"forkPointStageId":a["atStageId"],"parentForkId":fork,"stageIds":[],"createdAt":now()});
            s["activeForkId"] = json!(key);
            if a["inherit"] == true {
                inherit_prefix(s, &key);
                recall_cursor(s);
            }
        }
        "DELETE_FORK" => {
            let key = text(&a["forkId"]);
            let parent = s["forks"][key]["parentForkId"].as_str()?.to_owned();
            let f = s["forks"].as_object_mut()?.shift_remove(key)?;
            for stage in list(&f["stageIds"]) {
                s["stages"].as_object_mut()?.shift_remove(text(stage));
            }
            invalidate(s, list(&f["stageIds"]), None);
            for child in s["forks"].as_object_mut()?.values_mut() {
                if child["parentForkId"] == key {
                    child["parentForkId"] = json!(parent);
                    child["forkPointStageId"] = V::Null;
                }
            }
            if key == fork {
                s["activeForkId"] = parent.into();
                s["cursorStageId"] = V::Null;
                if a["recall"] == true {
                    recall_cursor(s);
                }
            }
        }
        "SWITCH_FORK" => {
            s["forks"].get(text(&a["forkId"]))?;
            remember_cursor(s);
            s["activeForkId"] = a["forkId"].clone();
            s["cursorStageId"] = V::Null;
            if a["recall"] == true {
                recall_cursor(s);
            }
        }
        "ADD_INPUT" => {
            let key = id();
            s["inputs"][&key] = json!({"id":key,"source":a["source"],"label":a["label"]});
            s["activeInputId"] = key.into();
            s["lastError"] = V::Null;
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
                s["lastError"] = V::Null;
                s["activeInputId"] = next.into()
            }
            clear_input_results(s, key);
        }
        "SWITCH_INPUT" => {
            if s["activeInputId"] != a["inputId"] {
                s["lastError"] = V::Null;
                s["activeInputId"] = a["inputId"].clone();
            }
        }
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
        "INVALIDATE_STAGE" => {
            let ids = path(s);
            let start = index(ids, &a["stageId"])?;
            let suffix = ids[start..].to_vec();
            invalidate(s, &suffix, a["inputId"].as_str());
        }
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
            .all(|c| c.is_ascii_alphanumeric() || "_-.,/:=@+%^".contains(c))
    {
        return arg.into();
    }
    if !arg.contains(['\'', '\n', '\r', '\t']) {
        return format!("'{arg}'");
    }
    let escaped = arg
        .replace('\\', "\\\\")
        .replace('\'', "\\'")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t");
    format!("$'{escaped}'")
}
pub fn export(s: &V, input: &V, mode: &str) -> String {
    let input = if input.is_null() {
        &s["inputs"][text(&s["activeInputId"])]
    } else {
        input
    };
    let mut lines: Vec<String> = vec![];
    for id in path(s) {
        let cfg = &s["stages"][text(id)]["config"];
        if cfg["enabled"] != true {
            continue;
        }
        let name = text(&cfg["operationName"]);
        let mut args = vec![];
        if mode != "chain" && (known(name) || name == "explorer") && cfg["external"] != true {
            args.push("recs".into());
        }
        args.push(escape(name));
        for a in list(&cfg["args"]) {
            args.push(escape(text(a)));
        }
        if lines.is_empty() && input["source"]["kind"] == "file" {
            let path = text(&input["source"]["path"]);
            if input["source"]["redirect"] == true || mode == "chain" {
                args.push("<".into());
            }
            args.push(escape(path))
        }
        let line = args.join(" ");
        // A stage reading its own files won't consume a pipe. Finish the
        // previous section first to avoid SIGPIPE. A grep with no matches
        // returns 1, but must not suppress the next independent command.
        if let Some(previous) = lines.last_mut().filter(|_| cfg["discardPrevious"] == true) {
            previous.push_str(if mode == "script" {
                " > /dev/null\n"
            } else {
                " > /dev/null; "
            });
            previous.push_str(&line);
        } else {
            lines.push(line);
        }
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
#[cfg(test)]
pub fn kind(name: &str) -> &'static str {
    match name {
        "sort" => "reorder",
        "grep" => "filter",
        "collate" | "substream" => "aggregate",
        v if v.starts_with("from") => "input",
        _ => "transform",
    }
}
#[cfg(test)]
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

#[cfg(test)]
mod tests {
    use super::*;

    fn build() -> V {
        let mut s = initial();
        reduce(
            &mut s,
            &json!({"type":"ADD_INPUT","label":"orders","source":{"kind":"file","path":"orders.csv"}}),
        );
        for op in ["fromcsv", "sort", "totable"] {
            assert!(reduce(
                &mut s,
                &json!({"type":"ADD_STAGE","config":{"operationName":op,"args":[],"enabled":true}})
            ));
            let id = text(&s["cursorStageId"]);
            let input = text(&s["activeInputId"]);
            let key = format!("{input}:{id}");
            let meta = json!({"key":key,"inputId":input,"stageId":id,"token":id});
            s["cache"][key] = meta;
        }
        s
    }

    #[test]
    fn replace_reorder_and_undo_keep_the_common_input() {
        for change in [
            json!({"type":"UPDATE_STAGE_ARGS","config":{"operationName":"grep","args":["true"]}}),
            json!({"type":"TOGGLE_STAGE"}),
            json!({"type":"REORDER_STAGE","direction":"down"}),
            json!({"type":"DELETE_STAGE"}),
            json!({"type":"INSERT_STAGE_BEFORE","config":{"operationName":"sort","enabled":true,"args":[]}}),
        ] {
            let mut s = build();
            let ids = path(&s).to_vec();
            let mut action = change;
            action["stageId"] = ids[1].clone();
            action["beforeStageId"] = ids[1].clone();
            assert!(reduce(&mut s, &action));
            assert_eq!(s["cache"].as_object().unwrap().len(), 1);
            assert_eq!(output(&s, text(&ids[0]))["token"], ids[0]);
            assert!(reduce(&mut s, &json!({"type":"UNDO"})));
            assert_eq!(path(&s), ids);
            assert_eq!(output(&s, text(&ids[0]))["token"], ids[0]);
            assert!(reduce(&mut s, &json!({"type":"REDO"})));
            assert_eq!(output(&s, text(&ids[0]))["token"], ids[0]);
        }
    }

    #[test]
    fn pasting_after_an_unchanged_command_keeps_its_output_and_undoes_once() {
        let mut s = build();
        let ids = path(&s).to_vec();
        let before = list(&s["undoStack"]).len();
        s["cursorStageId"] = ids[1].clone();
        let paste = json!({
            "type": "UPDATE_STAGE_ARGS", "stageId": ids[1],
            "config": s["stages"][text(&ids[1])]["config"],
            "following":[
                {"operationName":"topn","args":["-n","1"],"enabled":true},
                {"operationName":"flatten","args":[],"enabled":true}
            ]
        });
        assert!(reduce(&mut s, &paste));
        let edited = path(&s).to_vec();
        assert_eq!(edited.len(), 5);
        assert_eq!(edited[4], ids[2]);
        assert_eq!(s["cursorStageId"], edited[3]);
        assert_eq!(
            s["stages"][text(&edited[2])]["config"]["operationName"],
            "topn"
        );
        assert_eq!(
            s["stages"][text(&edited[3])]["config"]["operationName"],
            "flatten"
        );
        assert_eq!(list(&s["undoStack"]).len(), before + 1);
        assert_eq!(output(&s, text(&ids[1]))["token"], ids[1]);
        assert!(output(&s, text(&ids[2])).is_null());
        assert!(reduce(&mut s, &json!({"type":"UNDO"})));
        assert_eq!(path(&s), ids);
        assert_eq!(s["cursorStageId"], ids[1]);
        assert!(reduce(&mut s, &json!({"type":"REDO"})));
        assert_eq!(path(&s), edited);
    }

    #[test]
    fn rerun_discards_every_dependent_result() {
        let mut s = build();
        let ids = path(&s).to_vec();
        reduce(&mut s, &json!({"type":"INVALIDATE_STAGE","stageId":ids[1]}));
        assert_eq!(s["cache"].as_object().unwrap().len(), 1);
        assert!(output(&s, text(&ids[2])).is_null());
    }

    #[test]
    fn stopped_stages_follow_their_input_and_unchanged_branch_prefix() {
        let mut s = build();
        let main = s["activeForkId"].clone();
        let ids = path(&s).to_vec();
        let input = s["activeInputId"].clone();
        reduce(&mut s, &json!({"type":"INVALIDATE_STAGE","stageId":ids[1]}));
        remember_failure(&mut s, text(&ids[1]), "bad flag", false);
        reduce(&mut s, &json!({"type":"TOGGLE_STAGE","stageId":ids[2]}));
        for op in ["UNDO", "REDO"] {
            assert!(reduce(&mut s, &json!({"type":op})));
            recall_failure(&mut s);
            assert_eq!(s["lastError"]["message"], "bad flag");
        }
        reduce(
            &mut s,
            &json!({"type":"ADD_INPUT","label":"stores","source":{"kind":"file","path":"stores.csv"}}),
        );
        let second = s["activeInputId"].clone();
        recall_failure(&mut s);
        assert!(s["lastError"].is_null());
        remember_failure(&mut s, text(&ids[1]), "cancelled", true);
        reduce(
            &mut s,
            &json!({"type":"CREATE_FORK","atStageId":ids[2],"name":"copy","inherit":true}),
        );
        recall_failure(&mut s);
        assert_eq!(s["lastError"]["cancelled"], true);
        assert_eq!(s["lastError"]["stageId"], path(&s)[1]);
        let stage = path(&s)[1].clone();
        reduce(
            &mut s,
            &json!({"type":"INVALIDATE_STAGE","stageId":stage,"inputId":second}),
        );
        recall_failure(&mut s);
        assert!(s["lastError"].is_null());
        reduce(&mut s, &json!({"type":"SWITCH_INPUT","inputId":input}));
        recall_failure(&mut s);
        assert_eq!(s["lastError"]["message"], "bad flag");
        reduce(&mut s, &json!({"type":"TOGGLE_STAGE","stageId":stage}));
        recall_failure(&mut s);
        assert!(s["lastError"].is_null());
        reduce(&mut s, &json!({"type":"SWITCH_FORK","forkId":main}));
        recall_failure(&mut s);
        assert_eq!(s["lastError"]["message"], "bad flag");
        assert_eq!(s["lastError"]["stageId"], ids[1]);
        clear_input_results(&mut s, text(&input));
        recall_failure(&mut s);
        assert!(s["lastError"].is_null());
    }

    #[test]
    fn branches_share_files_but_are_independently_editable() {
        let mut s = build();
        let main = s["activeForkId"].clone();
        let ids = path(&s).to_vec();
        s["cursorStageId"] = ids[1].clone();
        assert!(reduce(
            &mut s,
            &json!({"type":"CREATE_FORK","atStageId":ids[1],"name":"alternative","inherit":true})
        ));
        let other = s["activeForkId"].clone();
        let branch = path(&s).to_vec();
        assert_eq!(branch.len(), 2);
        assert_ne!(branch[1], ids[1]);
        assert_eq!(output(&s, text(&branch[1]))["token"], ids[1]);
        assert!(export(&s, &V::Null, "script").contains("fromcsv"));
        assert!(reduce(
            &mut s,
            &json!({"type":"UPDATE_STAGE_ARGS","stageId":branch[0],"args":["--header"]})
        ));
        assert_eq!(s["stages"][text(&ids[0])]["config"]["args"], json!([]));
        assert!(output(&s, text(&branch[1])).is_null());
        assert!(reduce(
            &mut s,
            &json!({"type":"SWITCH_FORK","forkId":main,"recall":true})
        ));
        assert_eq!(s["cursorStageId"], ids[1]);
        assert_eq!(output(&s, text(&ids[2]))["token"], ids[2]);
        assert!(reduce(
            &mut s,
            &json!({"type":"DELETE_FORK","forkId":other,"recall":true})
        ));
        assert_eq!(path(&s), ids);
        assert_eq!(s["cursorStageId"], ids[1]);
    }
}
