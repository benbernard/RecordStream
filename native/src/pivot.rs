//! One encounter-ordered tree per pivot axis. Only observed tuples exist.
//! The last observation at an intersection supplies its displayed value.
use crate::{
    expr::{lookup, Row},
    ordered::{json, Flow, Operation},
    stream::decode,
    value::{Number, Value},
};
use linked_hash_map::LinkedHashMap;
use std::{collections::HashMap, io::Write};
use unicode_width::UnicodeWidthStr;

#[derive(Default)]
struct Node {
    children: LinkedHashMap<String, (Value, Node)>,
    index: Option<usize>,
}
#[derive(Default)]
struct Axis {
    tree: Node,
    names: Vec<String>,
    length: usize,
}
impl Axis {
    fn touch(&mut self, row: &Row, field: &str) -> usize {
        let mut node = &mut self.tree;
        for k in &self.names {
            let v = if k == "FIELD" {
                field.into()
            } else {
                if !crate::groups::container_exists(row, k).unwrap_or(true) {
                    "".into()
                } else {
                    lookup(row, k).cloned().unwrap_or_default()
                }
            };
            if v.is_null() {
                eprintln!("Use of uninitialized value $key in hash element");
            }
            // The cloned value lives in the same stack slot on each call.
            // Take a reference's identity from the original retained row.
            let key = if v.is_container() {
                lookup(row, k).unwrap().text()
            } else {
                v.text()
            };
            node = &mut node
                .children
                .entry(key)
                .or_insert_with(|| (v, Node::default()))
                .1;
        }
        *node.index.get_or_insert_with(|| {
            self.length += 1;
            self.length - 1
        })
    }
    fn ordered(&self, sort: &HashMap<String, String>) -> Vec<(usize, Vec<Value>)> {
        fn visit(
            node: &Node,
            names: &[String],
            path: &mut Vec<Value>,
            sort: &HashMap<String, String>,
            out: &mut Vec<(usize, Vec<Value>)>,
        ) {
            let Some((name, tail)) = names.split_first() else {
                out.push((node.index.unwrap_or(0), path.clone()));
                return;
            };
            let mut values = node.children.iter().collect::<Vec<_>>();
            // Perl sorts synthetic records with a literal field name.
            // A nested key spec sees no parent in those records, hence a tie.
            if let Some(mode) = sort.get(name).filter(|_| !name.contains('/')) {
                values.sort_by(|(a, _), (b, _)| {
                    let order = if mode.ends_with('*') && (*a == "ALL" || *b == "ALL") {
                        (*a == "ALL").cmp(&(*b == "ALL"))
                    } else {
                        match mode
                            .trim_end_matches('*')
                            .trim_start_matches(['*', '+', '-'])
                        {
                            "n" | "num" | "numeric" => Number::coerce(a)
                                .sort_key()
                                .cmp(&Number::coerce(b).sort_key()),
                            "nat" | "natural" => crate::pivot::natural(a, b),
                            _ => a.cmp(b),
                        }
                    };
                    if mode.starts_with('-') {
                        order.reverse()
                    } else {
                        order
                    }
                })
            }
            for (_, (v, next)) in values {
                path.push(v.clone());
                visit(next, tail, path, sort, out);
                path.pop();
            }
        }
        let mut out = Vec::new();
        visit(&self.tree, &self.names, &mut vec![], sort, &mut out);
        out
    }
}
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    while !a.is_empty() && !b.is_empty() {
        if a[0].is_ascii_digit() && b[0].is_ascii_digit() {
            let i = a.iter().take_while(|x| x.is_ascii_digit()).count();
            let j = b.iter().take_while(|x| x.is_ascii_digit()).count();
            let c = i.cmp(&j).then(a[..i].cmp(&b[..j]));
            if !c.is_eq() {
                return c;
            }
            a = &a[i..];
            b = &b[j..];
        } else {
            let c = a[0].cmp(&b[0]);
            if !c.is_eq() {
                return c;
            }
            a = &a[1..];
            b = &b[1..];
        }
    }
    a.len().cmp(&b.len())
}
fn fields(specs: &[String], rows: &[Row]) -> std::io::Result<Vec<String>> {
    let mut names = vec![];
    for row in rows {
        for spec in specs {
            for name in crate::groups::available(spec, row)? {
                if !names.contains(&name) {
                    names.push(name)
                }
            }
        }
        if specs.iter().all(|s| !s.contains(['!', '@', '/'])) {
            break;
        }
    }
    Ok(names)
}
fn place(row: &mut Row, names: &[String], tuple: &[Value], value: Value) -> Option<()> {
    if let Some((k, tail)) = names.split_first() {
        let cells = row
            .entry(k.clone())
            .or_insert_with(|| Row::new().into())
            .as_object_mut()?;
        let label = tuple[0].text();
        if tail.is_empty() {
            cells.insert(label, value);
        } else {
            place(
                cells
                    .entry(label)
                    .or_insert_with(|| Row::new().into())
                    .as_object_mut()?,
                tail,
                &tuple[1..],
                value,
            )?
        }
    }
    Some(())
}
fn labels(axis: &[(usize, Vec<Value>)], n: usize, mut put: impl FnMut(usize, usize, String)) {
    let mut previous = vec![String::new(); n];
    for (i, (_, values)) in axis.iter().enumerate() {
        for (j, v) in values.iter().enumerate() {
            let s = v.text();
            // With a Cpanel::JSON::XS boolean on the right, Perl's
            // overloaded ne compares the truth of the previous label.
            if !*crate::value::PURE {
                if let Value::Bool(b) = v {
                    let truth = !previous[j].is_empty() && previous[j] != "0";
                    if *b == truth {
                        continue;
                    }
                }
            }
            if previous[j] != s {
                previous[j] = s.clone();
                previous[j + 1..].fill(String::new());
                put(i, j, s)
            }
        }
    }
}
pub fn parse(args: &[String]) -> Option<Operation> {
    let mut xs = vec![];
    let mut ys = vec![];
    let mut vs = vec![];
    let mut pins = HashMap::new();
    let mut orders = HashMap::new();
    let (mut headers, mut records, mut all) = (true, false, false);
    let mut it = args.iter();
    let mut files = vec![];
    while let Some(a) = it.next() {
        match a.as_str() {
            "-x" | "--x" | "--x-field" => xs.push(it.next()?.clone()),
            "-y" | "--y" | "--y-field" => ys.push(it.next()?.clone()),
            "-v" | "--v" | "--v-field" => vs.push(it.next()?.clone()),
            "--noheaders" => headers = false,
            "--records" | "--recs" => records = true,
            "--sort-all-to-end" | "--sa" => all = true,
            "--pin" | "--p" | "-p" | "--sort" => {
                for pair in it.next()?.split(',') {
                    let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                    if a == "--sort" {
                        orders.insert(k.to_owned(), v.to_owned());
                    } else {
                        pins.insert(k.to_owned(), v.to_owned());
                    }
                }
            }
            _ => files.push(a.clone()),
        }
    }
    if all && !orders.is_empty() {
        // A usage error must be reported before reading any records.
        return None;
    }
    let mut rows = vec![];
    let mut ids = vec![];
    Some(Box::new(move |data, out| {
        if let Some(line) = data {
            if files.is_empty() {
                if crate::json::is_internal() {
                    ids.push(crate::json::row_id(line));
                }
                rows.push(decode(line, false)?)
            }
            return Some(Flow::Next);
        }
        for path in &files {
            match std::fs::read(path) {
                Ok(bytes) => {
                    for line in bytes.split(|b| *b == 10).filter(|s| !s.is_empty()) {
                        rows.push(decode(line, false)?)
                    }
                }
                Err(e) => eprintln!("Can't open {path}: {e}"),
            }
        }
        if crate::snippets::has_revisions() {
            for (row, id) in rows.iter_mut().zip(ids.drain(..)) {
                crate::snippets::refresh_row(row, id);
            }
        }
        // A matching fuzzy key is bound once for the whole table. Regex
        // groups continue to discover columns on later records.
        let bindings = crate::groups::Bindings::default();
        let [x_names, y_names, v_names] = match bindings.with(|| -> std::io::Result<_> {
            Ok([
                fields(&xs, &rows)?,
                fields(&ys, &rows)?,
                fields(&vs, &rows)?,
            ])
        }) {
            Ok(names) => names,
            Err(error) => {
                eprintln!("{error}");
                return Some(Flow::Exit(255));
            }
        };
        let mut x = Axis {
            names: x_names,
            ..Default::default()
        };
        let mut y = Axis {
            names: y_names,
            ..Default::default()
        };
        if all {
            for k in x.names.iter().chain(&y.names) {
                writeln!(out, "creating comp for {k}").ok()?;
                orders.insert(k.clone(), "*".into());
            }
        }
        let values = if vs.is_empty() {
            let used = x
                .names
                .iter()
                .chain(&y.names)
                .chain(pins.keys())
                .map(|k| k.split('/').next().unwrap())
                .collect::<std::collections::HashSet<_>>();
            rows.iter()
                .flat_map(|r| r.keys())
                .filter(|k| {
                    !used.contains(k.as_str())
                        && (!k.contains('/')
                            || rows
                                .iter()
                                .any(|r| crate::groups::container_exists(r, k).unwrap_or(false)))
                })
                .cloned()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect()
        } else {
            v_names
        };
        let mut cells = HashMap::new();
        for row in rows.drain(..) {
            if pins.iter().any(|(k, v)| {
                if k == "FIELD" {
                    return false;
                }
                let value = lookup(&row, k);
                if value.is_none_or(Value::is_null)
                    && crate::groups::container_exists(&row, k).unwrap_or(false)
                {
                    eprintln!("Use of uninitialized value $v in string ne");
                }
                value.map(Value::text).unwrap_or_default() != *v
            }) {
                continue;
            }
            // A regex may discover a nested column only on a later row.
            // Check all rows under the final schema before rendering.
            for k in x.names.iter().chain(&y.names).chain(&values) {
                if let Err(error) = crate::groups::container_exists(&row, k) {
                    eprintln!("{error}");
                    return Some(Flow::Exit(255));
                }
            }
            for k in &values {
                if pins.get("FIELD").is_some_and(|v| v != k) {
                    continue;
                }
                // Field selection above scans the entire input. Once any
                // row binds the key, absent parents contribute a null
                // cell and still create the row and column coordinates.
                let v = lookup(&row, k).cloned().unwrap_or_default();
                cells.insert((x.touch(&row, k), y.touch(&row, k)), v);
            }
        }
        let cols = x.ordered(&orders);
        let lines = y.ordered(&orders);
        if records {
            for (j, tuple) in &lines {
                // Hash lookups stringify integer axis keys in PP and JSON::XS.
                let mut r: Row = y
                    .names
                    .iter()
                    .cloned()
                    .zip(tuple.iter().map(|v| {
                        if *crate::value::PURE && matches!(v, Value::Number(Number::Int(_))) {
                            Value::String(v.text())
                        } else {
                            v.clone()
                        }
                    }))
                    .collect();
                if x.names.is_empty() {
                    eprintln!("Use of uninitialized value $last_x_value in hash element");
                    r.insert(String::new(), "".into());
                }
                for (i, t) in &cols {
                    place(
                        &mut r,
                        &x.names,
                        t,
                        cells.remove(&(*i, *j)).unwrap_or_else(|| "".into()),
                    )?
                }
                json(out, &r)?;
            }
            return Some(Flow::Next);
        }
        let (left, top) = (
            y.names.len() + usize::from(headers),
            x.names.len() + usize::from(headers),
        );
        let mut table = vec![vec![String::new(); left + cols.len()]; top + lines.len()];
        if headers {
            for (i, k) in x.names.iter().enumerate() {
                table[i][left - 1] = k.clone()
            }
            for (i, k) in y.names.iter().enumerate() {
                table[top - 1][i] = k.clone()
            }
        }
        labels(&cols, x.names.len(), |i, j, s| table[j][left + i] = s);
        labels(&lines, y.names.len(), |i, j, s| table[top + i][j] = s);
        for (r, (j, _)) in lines.iter().enumerate() {
            for (c, (i, _)) in cols.iter().enumerate() {
                if let Some(v) = cells.get(&(*i, *j)) {
                    if v.is_null() {
                        eprintln!("Use of uninitialized value $l in numeric gt (>)");
                    }
                    table[top + r][left + c] = v.text()
                }
            }
        }
        let mut widths = vec![0; left + cols.len()];
        for row in &table {
            for (w, s) in widths.iter_mut().zip(row) {
                *w = (*w).max(s.width());
            }
        }
        let rule = widths
            .iter()
            .fold("+".to_owned(), |s, w| s + &"-".repeat(*w) + "+");
        for row in table {
            writeln!(out, "{rule}").ok()?;
            out.push(b'|');
            for (s, w) in row.iter().zip(&widths) {
                write!(out, "{s}{:pad$}|", "", pad = *w - s.width()).ok()?
            }
            out.push(10)
        }
        writeln!(out, "{rule}").ok()?;
        Some(Flow::Next)
    }))
}
