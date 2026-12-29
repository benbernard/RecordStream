use super::model::*;
use serde_json::{json, Value as V};
use std::collections::HashSet;
use unicode_width::UnicodeWidthStr;

pub fn type_name(v: &V) -> &'static str {
    match v {
        V::Null => "null",
        V::Array(_) => "array",
        V::Bool(_) => "boolean",
        V::String(_) => "string",
        V::Object(_) => "object",
        V::Number(_) => "number",
    }
}
pub fn display(v: &V) -> String {
    match v {
        V::Null => String::new(),
        V::String(s) => s.clone(),
        _ => v.to_string(),
    }
}
#[cfg(test)]
pub fn schema(data: &V) -> Vec<V> {
    use std::collections::BTreeSet;
    let rows = list(&data["records"]);
    if rows.is_empty() {
        return vec![];
    }
    list(&data["fieldNames"]).iter().map(|k|{
        let mut types=BTreeSet::new();
        let mut samples=vec![];
        let mut count=0;
        for row in rows{
            let value=&row[text(k)];
            types.insert(type_name(value));
            if !value.is_null(){
                count+=1;
                if samples.len()<3{
                    let mut sample=display(value);
                    if sample.chars().count()>25{sample=sample.chars().take(22).collect();sample.push_str("...");}
                    if !samples.contains(&sample){samples.push(sample);}
                }
            }
        }
        json!({"name":k,"types":types,"sampleValues":samples,"populatedPct":(100*count+rows.len()/2)/rows.len()})
    }).collect()
}
pub fn widths(fields: &[V], rows: &[V]) -> Vec<usize> {
    fields
        .iter()
        .map(|key| {
            let width = |v: &V| {
                v.as_str()
                    .map_or_else(|| display(v).width(), UnicodeWidthStr::width)
            };
            let widest = rows
                .iter()
                .map(|row| width(&row[text(key)]))
                .max()
                .unwrap_or(0);
            width(key).max(widest).clamp(4, 20)
        })
        .collect()
}
pub fn tree(record: &V, collapsed: &HashSet<String>) -> Vec<V> {
    fn visit(
        rows: &mut Vec<V>,
        item: &V,
        collapsed: &HashSet<String>,
        prefix: &str,
        label: &str,
        depth: usize,
    ) {
        let path = if prefix.is_empty() {
            label.to_owned()
        } else {
            format!("{prefix}.{label}")
        };
        let count = item
            .as_object()
            .map(|o| o.len())
            .or_else(|| item.as_array().map(Vec::len));
        rows.push(json!({"label":label,"path":path,"depth":depth,"value":item,"isContainer":count.is_some(),"childCount":count.unwrap_or_default()}));
        if collapsed.contains(&path) {
            return;
        }
        if let Some(obj) = item.as_object() {
            for (k, v) in obj {
                visit(rows, v, collapsed, &path, k, depth + 1);
            }
        } else if let Some(items) = item.as_array() {
            for (i, v) in items.iter().enumerate() {
                visit(rows, v, collapsed, &path, &format!("[{i}]"), depth + 1);
            }
        }
    }
    let mut rows = vec![];
    if let Some(obj) = record.as_object() {
        for (k, v) in obj {
            visit(&mut rows, v, collapsed, "", k, 0)
        }
    }
    rows
}
