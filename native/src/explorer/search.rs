//! Operation search and import suggestions shared by the editor and its tests.
use serde_json::{json, Value as V};

pub fn detect(path: &str) -> V {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "csv" => json!({"operationName":"fromcsv","args":["--header"],"enabled":true}),
        "tsv" => {
            json!({"operationName":"fromcsv","args":["--header","--delim","\t"],"enabled":true})
        }
        "xml" => json!({"operationName":"fromxml","args":[],"enabled":true}),
        "jsonl" | "json" | "ndjson" => json!(true),
        _ => V::Null,
    }
}
pub fn score(query: &str, target: &str) -> u32 {
    if query.is_empty() {
        return 1;
    }
    let query = query.to_lowercase();
    let target = target.to_lowercase();
    if let Some(i) = target.find(&query) {
        return if i == 0 || target[..i].ends_with([' ', '-']) {
            100
        } else {
            80
        };
    }
    let mut q = query.encode_utf16().peekable();
    let (mut score, mut prev) = (0, None);
    for (i, t) in target.encode_utf16().enumerate() {
        if q.peek() == Some(&t) {
            score += if prev == Some(i) { 5 } else { 1 };
            if i < 5 {
                score += 2;
            }
            q.next();
            prev = Some(i + 1);
            if q.peek().is_none() {
                return score;
            }
        }
    }
    0
}
pub fn rank(query: &str, name: &str, description: &str) -> u32 {
    let n = score(query, name);
    if !query.is_empty() && n > 0 {
        n + 200
            + (50. * query.encode_utf16().count() as f64 / name.encode_utf16().count() as f64)
                .round() as u32
    } else {
        score(query, description)
    }
}
