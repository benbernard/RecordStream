//! In-memory codec and projection controls. No experimental bytes on stdout.
#![allow(dead_code)]
#[path = "../src/expr.rs"]
mod expr;
#[allow(unused_imports)]
#[path = "../src/flat.rs"]
mod flat;
#[path = "../src/json.rs"]
mod json;
#[path = "../src/value.rs"]
mod value;
use std::{hint::black_box, time::Instant};
use value::{Number, Row, Value};

#[cfg(target_os = "linux")]
fn cpu() -> f64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: ts is a live timespec with the required alignment.
    assert_eq!(
        unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) },
        0
    );
    ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
}

fn bench(name: &str, run: impl Fn() -> usize) {
    let expected = run();
    for i in 0..5 {
        #[cfg(target_os = "linux")]
        let before = cpu();
        let start = Instant::now();
        assert_eq!(black_box(run()), expected);
        let elapsed = start.elapsed().as_secs_f64();
        #[cfg(target_os = "linux")]
        let used = cpu() - before;
        #[cfg(not(target_os = "linux"))]
        let used = f64::NAN;
        println!("{name},{i},{elapsed:.6},{used:.6},{expected}");
    }
}

// Deliberately narrow prototype for a known, fixed shape. The dictionary is
// established once. Keep the same owned Row and validate every received slot.
fn binary(row: &Row, shape: &[String], buf: &mut Vec<u8>) -> Option<Row> {
    buf.clear();
    for (key, v) in row {
        match v {
            Value::Number(Number::Int(i)) => buf.extend(u32::try_from(*i).ok()?.to_le_bytes()),
            Value::String(s) if key == "text" => {
                buf.extend(u16::try_from(s.len()).ok()?.to_le_bytes());
                buf.extend(s.as_bytes());
            }
            _ => return None,
        }
    }
    let mut input = black_box(buf.as_slice());
    let mut result = Row::new();
    for k in shape {
        let v = if k == "text" {
            let size = u16::from_le_bytes(input.split_off(..2)?.try_into().ok()?) as usize;
            Value::from(std::str::from_utf8(input.split_off(..size)?).ok()?)
        } else {
            let n = u32::from_le_bytes(input.split_off(..4)?.try_into().ok()?);
            Value::Number(Number::Int(n.into()))
        };
        result.insert(k.clone(), v);
    }
    input.is_empty().then_some(result)
}

fn main() {
    let lines: Vec<_> = (0..2048)
        .map(|i| {
            format!(
                r#"{{"id":{i},"team":{},"text":"GET /orders/{i}/東京","value":{}}}"#,
                i % 16,
                i * 37 % 100
            )
        })
        .collect();
    let rows: Vec<_> = lines
        .iter()
        .map(|s| json::decode(s.as_bytes(), false).unwrap())
        .collect();
    let shape: Vec<_> = rows[0].keys().cloned().collect();
    let predicate = expr::Expr::parse("{{value}} > 9", false).unwrap();
    let mut buf = Vec::new();
    for (line, row) in lines.iter().zip(&rows) {
        assert_eq!(binary(row, &shape, &mut buf).as_ref(), Some(row));
        buf.clear();
        flat::Flat::parse(line.as_bytes())
            .unwrap()
            .write(&mut buf, None)
            .unwrap();
        assert_eq!(buf.strip_suffix(b"\n"), Some(line.as_bytes()));
    }
    const COUNT: usize = 524288;
    for (label, packed) in [("json", false), ("binary", true)] {
        bench(label, || {
            let mut buf = vec![];
            let mut count = 0;
            for row in rows.iter().cycle().take(COUNT) {
                let next = if packed {
                    binary(row, &shape, &mut buf).unwrap()
                } else {
                    buf.clear();
                    value::write_row(&mut buf, row).unwrap();
                    json::decode(black_box(&buf), false).unwrap()
                };
                count += black_box(next).len();
            }
            count
        });
    }
    for (label, lazy) in [("owned", false), ("lazy", true)] {
        bench(label, || {
            let mut buf = vec![];
            let mut count = 0;
            for line in lines.iter().cycle().take(COUNT) {
                buf.clear();
                if lazy {
                    let row = flat::Flat::parse(line.as_bytes()).unwrap();
                    if expr::truth(&row.eval(&predicate).unwrap().value) {
                        row.write(&mut buf, None).unwrap();
                    }
                } else {
                    let mut row = json::decode(line.as_bytes(), false).unwrap();
                    if expr::truth(&predicate.run(&mut row).unwrap()) {
                        value::write_row(&mut buf, &row).unwrap();
                        buf.push(10);
                    }
                }
                count += black_box(&buf).len();
            }
            count
        });
    }
}
