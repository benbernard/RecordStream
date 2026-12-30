//! Native formatting for the TS `help <command>` metadata. The operation's
//! own --help may have different sections and lives in the topic catalog.
use serde_json::Value;
use std::io::{self, Write};

fn docs() -> io::Result<Vec<Value>> {
    let bytes = miniz_oxide::inflate::decompress_to_vec_zlib(include_bytes!("../ts-docs.json.z"))
        .map_err(|_| io::Error::other("invalid command documentation"))?;
    Ok(serde_json::from_slice(&bytes)?)
}
fn wrap(text: &str, width: usize) -> String {
    // JS string lengths count UTF-16 code units.
    let mut result = String::new();
    let mut count = 0;
    for word in text.split_whitespace() {
        let len = word.encode_utf16().count();
        if count > 0 {
            if count + len + 1 > width {
                result.push('\n');
                count = 0
            } else {
                result.push(' ');
                count += 1
            }
        }
        result.push_str(word);
        count += len
    }
    result
}
fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn render(doc: &Value, width: usize) -> String {
    let text = |key: &str| doc[key].as_str().unwrap_or_default();
    let mut lines = vec![
        format!("Usage: {}", text("synopsis")),
        String::new(),
        wrap(text("description"), width),
        String::new(),
    ];
    if !list(&doc["options"]).is_empty() {
        lines.push("Options:".into());
        for opt in list(&doc["options"]) {
            let flags = list(&opt["flags"])
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            let arg = opt["argument"]
                .as_str()
                .filter(|a| !a.is_empty())
                .map(|s| format!(" {s}"))
                .unwrap_or_default();
            lines.push(format!("  {flags}{arg}"));
            lines.push(format!(
                "      {}",
                wrap(
                    opt["description"].as_str().unwrap_or_default(),
                    width.saturating_sub(6)
                )
            ));
        }
        lines.push(String::new())
    }
    if !list(&doc["examples"]).is_empty() {
        lines.push("Examples:".into());
        for ex in list(&doc["examples"]) {
            lines.push(format!(
                "  {}",
                ex["description"].as_str().unwrap_or_default()
            ));
            lines.push(format!(
                "    {}",
                ex["command"].as_str().unwrap_or_default()
            ));
            lines.push(String::new())
        }
    }
    if !list(&doc["seeAlso"]).is_empty() {
        let refs = list(&doc["seeAlso"])
            .iter()
            .filter_map(Value::as_str)
            .map(|s| format!("recs {s}"))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("See also: {refs}"));
    }
    lines.join("\n")
}
pub fn show(cmd: &str) -> io::Result<bool> {
    if let Some(doc) = docs()?.iter().find(|d| d["name"] == cmd) {
        let mut out = io::stdout().lock();
        writeln!(out, "{}", render(doc, 80))?;
        out.write_all(crate::jobs::HELP.as_bytes())?;
        return Ok(true);
    }
    Ok(false)
}
#[cfg(test)]
pub fn api(method: &str, params: &Value) -> Value {
    match method {
        "loadAllDocs" => Value::Array(docs().unwrap()),
        "loadDocForCommand" => docs()
            .unwrap()
            .into_iter()
            .find(|d| d["name"] == params[0])
            .unwrap_or_default(),
        "docToHelpText" => render(&params[0], params[1].as_u64().unwrap_or(80) as usize).into(),
        _ => panic!("unmapped documentation method"),
    }
}
