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

// Examples in the picker must work as a single stage. Some TS examples
// contain shell redirection, elided commands or a second input file where
// Explorer already supplies one. JS snippets need the native Record API.
fn stage_examples(name: &str) -> &'static [&'static str] {
    match name {
        "fromapache" => &["recs fromapache", "recs fromapache --woothee"],
        "fromjsonarray" => &["recs fromjsonarray", "recs fromjsonarray -k name,age"],
        "fromkv" => &["recs fromkv", "recs fromkv --kv-delim '='"],
        "fromtcpdump" => &["recs fromtcpdump", "recs fromtcpdump --data"],
        "fromxferlog" => &["recs fromxferlog"],
        "fromxls" => &[
            "recs fromxls",
            "recs fromxls --sheet People --no-header -k name,role",
        ],
        "fromxml" => &[
            "recs fromxml --element item",
            "recs fromxml --element item --nested",
        ],
        "decollate" => &[
            "recs decollate --deaggregator 'split,hosts,;,host'",
            "recs decollate -d unarray,items,item",
        ],
        "multiplex" => &["recs multiplex -k thread recs-topn -n 1"],
        "join" => &["recs join city city locations.jsonl"],
        "topn" => &["recs topn -n 5", "recs topn -n 1 -k host"],
        "tocsv" => &["recs tocsv", "recs tocsv -k name,price"],
        "tojsonarray" => &["recs tojsonarray"],
        "toprettyprint" => &["recs toprettyprint", "recs toprettyprint --one"],
        "toptable" => &[
            "recs toptable -x state -y priority -v count",
            "recs toptable -x state -y priority -v count --records",
        ],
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
                let synopsis = match name.as_str() {
                    "multiplex" => "recs multiplex [options] recs-OPERATION [arguments]",
                    "fromxls" => "recs fromxls [options] (uses the selected workbook)",
                    "fromtcpdump" => "recs fromtcpdump [options] (uses the selected capture)",
                    _ => text(&d["synopsis"]),
                };
                let mut help = vec![synopsis.into(), summary.clone()];
                if matches!(name.as_str(), "grep" | "eval" | "xform") {
                    help.push(
                        "--lang fast for native expressions, js (default) or python for snippets"
                            .into(),
                    );
                }
                let examples = stage_examples(&name);
                if examples.is_empty() {
                    for ex in list(&d["examples"]).iter().take(2) {
                        help.push(format!("$ {}", text(&ex["command"])));
                    }
                } else {
                    help.extend(examples.iter().map(|example| format!("$ {example}")));
                }
                for opt in list(&d["options"]) {
                    // These TS-only switches fail in the native parser.
                    if matches!(
                        (name.as_str(), text(&opt["flags"][0])),
                        ("multiplex", "--output-file-key" | "--output-file-eval")
                            | ("decollate", "--only")
                            | ("collate", "--perfect")
                    ) {
                        continue;
                    }
                    let flags = list(&opt["flags"])
                        .iter()
                        .map(text)
                        .filter(|flag| name != "decollate" || *flag != "-D")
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

#[test]
fn picker_examples_are_single_explorer_stages() {
    for item in catalog() {
        for example in item.help.iter().filter_map(|line| line.strip_prefix("$ ")) {
            let stages =
                super::command::parse(example).unwrap_or_else(|e| panic!("{example}: {e}"));
            assert_eq!(stages.len(), 1, "{example}");
            assert_eq!(stages[0]["operationName"], item.name, "{example}");
            assert!(
                !example.contains("...") && !example.contains("$("),
                "{example}"
            );
        }
    }
}
