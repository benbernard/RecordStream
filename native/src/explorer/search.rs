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
        "xml" => {
            let args =
                xml_child(path).map_or_else(Vec::new, |name| vec!["--element".to_owned(), name]);
            json!({"operationName":"fromxml","args":args,"enabled":true})
        }
        "jsonl" | "json" | "ndjson" => json!(true),
        _ => V::Null,
    }
}

// Native fromxml needs a selector. Suggest the first direct child and
// expose it as an ordinary editable argument. Bound the probe even on a
// malformed document or a very long preamble.
fn xml_child(path: &str) -> Option<String> {
    use quick_xml::{events::Event, Reader};
    use std::io::{BufReader, Read};
    if !std::path::Path::new(path).is_file() {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let mut reader = Reader::from_reader(BufReader::new(file.take(128 * 1024)));
    let mut root = false;
    let mut buf = vec![];
    loop {
        match reader.read_event_into(&mut buf).ok()? {
            Event::Start(e) | Event::Empty(e) if root => {
                return Some(e.name().as_ref().to_owned());
            }
            Event::Start(_) => root = true,
            Event::End(_) | Event::Eof => return None,
            _ => {}
        }
        buf.clear();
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

pub struct Operation {
    pub name: String,
    pub group: String,
    pub summary: String,
    pub help: Vec<String>,
}

// The embedded TS examples use direct properties on a JavaScript record.
// Native snippets expose a Record with get/set methods. Keep the examples
// usable in a shell too, where the default snippet language can differ.
fn snippet_examples(name: &str) -> &'static [&'static str] {
    match name {
        "grep" => &[
            r#"recs grep --lang js 'r.get("name") === "John"'"#,
            "recs grep --lang fast '{{price}} >= 10'",
        ],
        "xform" => &[
            r#"recs xform --lang js 'r.set("buyer", r.get("name"))'"#,
            r#"recs xform --lang js 'r.rename("old", "new")'"#,
        ],
        "eval" => &[r#"recs eval --lang js 'r.get("name")'"#],
        "assert" => &[r#"recs assert --lang js 'r.get("price") > 0'"#],
        "annotate" => &[r#"recs annotate --lang js -k id 'r.set("buyer", r.get("name"))'"#],
        "generate" => &[r#"recs generate --lang js '[{buyer: r.get("name")}]'"#],
        "substream" => {
            &[r#"recs substream --lang js -b 'r.get("id") === 1' -e 'r.get("id") === 2'"#]
        }
        _ => &[],
    }
}

// Reuse the help embedded in the native executable. Never spawn a shell or
// query plugins on each keystroke in the picker.
pub fn catalog() -> &'static [Operation] {
    static CATALOG: std::sync::OnceLock<Vec<Operation>> = std::sync::OnceLock::new();
    CATALOG.get_or_init(|| {
        let bytes =
            miniz_oxide::inflate::decompress_to_vec_zlib(include_bytes!("../../ts-docs.json.z"))
                .expect("embedded command docs");
        let docs: Vec<V> = serde_json::from_slice(&bytes).expect("command docs JSON");
        use super::model::{list, text};
        docs.iter()
            .filter(|d| d["name"] != "chain")
            .map(|d| {
                let name = text(&d["name"]).to_owned();
                let summary = text(&d["description"]).replace(
                    " and line set to the current line number (starting at 1)",
                    "",
                );
                let mut help = vec![text(&d["synopsis"]).into(), summary.clone()];
                if matches!(name.as_str(), "grep" | "eval" | "xform") {
                    help.push(
                        "--lang fast for native expressions, js (default) or python for snippets"
                            .into(),
                    );
                }
                let examples = snippet_examples(&name);
                if examples.is_empty() {
                    for ex in list(&d["examples"]).iter().take(2) {
                        help.push(format!("$ {}", text(&ex["command"])));
                    }
                } else {
                    help.extend(examples.iter().map(|example| format!("$ {example}")));
                }
                for opt in list(&d["options"]) {
                    let flags = list(&opt["flags"])
                        .iter()
                        .map(text)
                        .collect::<Vec<_>>()
                        .join(", ");
                    help.push(format!("{flags}  {}", text(&opt["description"])));
                }
                Operation {
                    name,
                    group: text(&d["category"]).into(),
                    summary,
                    help,
                }
            })
            .collect()
    })
}

pub fn matches(query: &str) -> Vec<&'static Operation> {
    let mut choices: Vec<_> = catalog()
        .iter()
        .filter_map(|doc| {
            let score = rank(query, &doc.name, &doc.summary);
            (score > 0).then_some((score, doc))
        })
        .collect();
    choices.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    choices.into_iter().map(|(_, d)| d).collect()
}
