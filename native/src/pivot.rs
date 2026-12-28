//! Two-dimensional pivot, with first-encounter order on each axis.
use crate::value::Value;
use crate::{
    expr::{key, scalar, Row},
    ordered::{json, Flow, Operation},
    stream::decode,
};
use std::{collections::HashMap, io::Write};
use unicode_width::UnicodeWidthStr;

#[derive(Default)]
struct Axis {
    name: String,
    values: Vec<(String, Value)>,
    index: HashMap<String, usize>,
}
impl Axis {
    fn add(&mut self, value: Value) -> Option<usize> {
        let label = scalar(&value)?;
        Some(*self.index.entry(label.clone()).or_insert_with(|| {
            let n = self.values.len();
            self.values.push((label, value));
            n
        }))
    }
    fn order(&self, orders: &HashMap<String, String>) -> Option<Vec<usize>> {
        let mut indices = (0..self.values.len()).collect::<Vec<_>>();
        if let Some(order) = orders.get(&self.name) {
            match order.as_str() {
                "n" | "num" | "numeric" => {
                    // Parse every label before sorting. Preserve integer precision
                    // and let Perl handle values requiring nonnumeric coercion.
                    let integers: Option<Vec<i64>> = self
                        .values
                        .iter()
                        .map(|(s, _)| s.trim().parse().ok())
                        .collect();
                    if let Some(values) = integers {
                        indices.sort_by_key(|&i| values[i]);
                    } else {
                        let values: Vec<f64> =
                            self.values
                                .iter()
                                .map(|(s, _)| {
                                    s.trim().parse().ok().filter(|x: &f64| {
                                        x.is_finite() && x.abs() < 9007199254740992.0
                                    })
                                })
                                .collect::<Option<_>>()?;
                        indices.sort_by(|&i, &j| values[i].partial_cmp(&values[j]).unwrap());
                    }
                }
                "l" | "lex" | "lexical" => indices.sort_by_key(|&i| &self.values[i].0),
                _ => return None,
            }
        }
        Some(indices)
    }
}
pub fn parse(args: &[String]) -> Option<Operation> {
    let (mut x, mut y) = (Axis::default(), Axis::default());
    let (mut field, mut pins, mut orders) = (String::new(), HashMap::new(), HashMap::new());
    let (mut headers, mut records) = (true, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-x" | "--x" | "--x-field" if x.name.is_empty() => x.name = it.next()?.clone(),
            "-y" | "--y" | "--y-field" if y.name.is_empty() => y.name = it.next()?.clone(),
            "-v" | "--v" | "--v-field" if field.is_empty() => field = it.next()?.clone(),
            "--noheaders" => headers = false,
            "--records" | "--recs" => records = true,
            "--pin" | "--sort" => {
                for p in it.next()?.split(',') {
                    let (k, v) = p.split_once('=')?;
                    if !key(k) {
                        return None;
                    }
                    if a == "--pin" {
                        pins.insert(k.to_owned(), v.to_owned());
                    } else {
                        orders.insert(k.to_owned(), v.to_owned());
                    }
                }
            }
            _ => return None,
        }
    }
    if !key(&x.name) || !key(&y.name) || !key(&field) || x.name == "FIELD" || y.name == "FIELD" {
        return None;
    }
    let mut cells = HashMap::new();
    Some(Box::new(move |data, out| {
        if let Some(line) = data {
            let row = decode(line, false)?;
            for (k, v) in &pins {
                if (if k == "FIELD" {
                    field.clone()
                } else {
                    scalar(row.get(k).unwrap_or(&Value::Null))?
                }) != *v
                {
                    return Some(Flow::Next);
                }
            }
            if let Some(value) = row.get(&field) {
                let i = x.add(row.get(&x.name).cloned().unwrap_or_else(|| "".into()))?;
                let j = y.add(row.get(&y.name).cloned().unwrap_or_else(|| "".into()))?;
                cells.insert((i, j), value.clone());
            }
            return Some(Flow::Next);
        }
        let xs = x.order(&orders)?;
        let ys = y.order(&orders)?;
        if records {
            for j in ys {
                let mut values = Row::new();
                for &i in &xs {
                    values.insert(
                        x.values[i].0.clone(),
                        cells.remove(&(i, j)).unwrap_or_else(|| "".into()),
                    );
                }
                let mut row = Row::new();
                row.insert(y.name.clone(), y.values[j].1.clone());
                row.insert(x.name.clone(), Value::Object(values));
                json(out, &row)?;
            }
            return Some(Flow::Next);
        }
        let offset = 1 + usize::from(headers);
        let mut widths = vec![0; xs.len() + offset];
        if headers {
            widths[0] = y.name.width();
            widths[1] = x.name.width();
        }
        for (k, &i) in xs.iter().enumerate() {
            widths[k + offset] = x.values[i].0.width();
        }
        for &j in &ys {
            widths[0] = widths[0].max(y.values[j].0.width());
        }
        for (n, &i) in xs.iter().enumerate() {
            for &j in &ys {
                if let Some(v) = cells.get(&(i, j)) {
                    widths[n + offset] = widths[n + offset].max(scalar(v)?.width());
                }
            }
        }
        let mut rule = String::from("+");
        for w in &widths {
            rule.push_str(&"-".repeat(*w));
            rule.push('+');
        }
        for j in 0..ys.len() + offset {
            writeln!(out, "{rule}").ok()?;
            out.push(b'|');
            for (i, w) in widths.iter().enumerate() {
                let text = match (i, j) {
                    (1, 0) if headers => x.name.clone(),
                    (0, 1) if headers => y.name.clone(),
                    (i, 0) if i >= offset => x.values[xs[i - offset]].0.clone(),
                    (0, j) if j >= offset => y.values[ys[j - offset]].0.clone(),
                    (i, j) if i >= offset && j >= offset => scalar(
                        cells
                            .get(&(xs[i - offset], ys[j - offset]))
                            .unwrap_or(&Value::Null),
                    )?,
                    _ => String::new(),
                };
                write!(out, "{text}{:pad$}|", "", pad = w - text.width()).ok()?;
            }
            out.push(10);
        }
        writeln!(out, "{rule}").ok()?;
        Some(Flow::Next)
    }))
}
