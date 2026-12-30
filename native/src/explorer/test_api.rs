//! Entry points for the upstream library assertions in the Cargo test executable.
use super::{executor, model::*, search, session};
use serde_json::{json, Value as V};

pub fn query(method: &str, q: &V) -> V {
    let s = &q[0];
    let id = text(&q[1]);
    match method {
        "schema" => super::inspect::schema(s).into(),
        "inferType" => json!(super::inspect::type_name(s)),
        "widths" => json!(super::inspect::widths(list(s), list(&q[1]))),
        "tree" => {
            super::inspect::tree(s, &list(&q[1]).iter().map(|x| text(x).to_owned()).collect())
                .into()
        }
        m if m.starts_with("cache.") => super::cache::api(&m[6..], q),
        m if m.starts_with("vim.") => super::vim::api(&m[4..], q),
        "constants" => json!([HISTORY, EDITS]),
        "initial" => initial(),
        "reduce" => {
            let mut state = s.clone();
            if reduce(&mut state, &q[1]) {
                state
            } else {
                V::Null
            }
        }
        "snapshot" => snapshot(s),
        "describe" => describe(s).into(),
        "path" => json!(path(s)),
        "getDownstreamStages" => {
            let ids = path(s);
            let pos = ids
                .iter()
                .position(|x| x == id)
                .map_or(ids.len(), |i| i + 1);
            json!(&ids[pos..])
        }
        "isDownstreamOfError" => {
            let pos = |v: &V| path(s).iter().position(|x| x == v);
            json!(pos(&s["lastError"]["stageId"])
                .zip(pos(&q[1]))
                .is_some_and(|(i, j)| j > i))
        }
        "output" => output(s, id).clone(),
        "kind" => json!(kind(text(s))),
        "delta" => delta(s, id),
        "total" => json!(s["cache"]
            .as_object()
            .unwrap()
            .values()
            .filter_map(|v| v["sizeBytes"].as_u64())
            .sum::<u64>()),
        "escape" => json!(escape(text(s))),
        "export" => json!(export(s, &q[1], text(&q[2]))),
        "detect" => search::detect(text(s)),
        "match" => json!(search::score(text(s), id)),
        "rank" => {
            let mut ranks: Vec<_> = list(&q[1])
                .iter()
                .enumerate()
                .map(|(i, p)| (i, search::rank(text(s), text(&p[0]), text(&p[1]))))
                .collect();
            ranks.sort_by_key(|r| std::cmp::Reverse(r.1));
            json!(ranks
                .into_iter()
                .filter(|r| r.1 > 0 && r.1 >= q[2].as_u64().unwrap_or_default() as u32)
                .map(|r| r.0)
                .collect::<Vec<_>>())
        }
        "ancestors" => json!(executor::ancestors(s, id)),
        "loadInput" => json!(executor::load(s).unwrap()),
        "intercept" => {
            executor::result(list(s).to_vec(), vec![], "", "", std::time::Instant::now())
        }
        "execute" => {
            let mut state = s.clone();
            match executor::execute(&mut state, id) {
                Ok(r) => json!({"result":r,"cache":state["cache"]}),
                Err(e) => json!({"error":e.to_string()}),
            }
        }
        m if m.starts_with("session.") => match session::api(&m[8..], q) {
            Ok(r) => r,
            Err(e) => json!({"error":e.to_string()}),
        },
        _ => panic!("Unknown Explorer method {method}"),
    }
}
