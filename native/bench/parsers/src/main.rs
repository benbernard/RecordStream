//! Single-core parser comparison. Each parser consumes the same in-memory
//! slices and each writer starts with its own already-parsed representation.
use jiter::{Jiter, JsonValue as J, NumberInt};
use sonic_rs::JsonValueTrait;
use std::{hint::black_box, time::Instant};
struct Test {
    shape: String,
    bytes: usize,
}
impl Test {
    fn bench(&self, name: &str, op: &str, mut run: impl FnMut() -> usize) {
        let expected = black_box(run());
        let mut times = [0f64; 9];
        for t in &mut times {
            let start = Instant::now();
            assert_eq!(expected, black_box(run()));
            *t = start.elapsed().as_secs_f64();
        }
        times.sort_by(f64::total_cmp);
        let speed = |i: usize| self.bytes as f64 / times[i] / 1e6;
        println!(
            "{},{name},{op},{},{expected},{:.2},{:.2},{:.2}",
            self.shape,
            self.bytes,
            speed(4),
            speed(8),
            speed(0)
        );
    }
}
fn main() {
    let mut args = std::env::args().skip(1);
    let shape = args.next().unwrap();
    let text = std::fs::read_to_string(args.next().unwrap()).unwrap();
    let lines: Vec<_> = text.lines().map(str::as_bytes).collect();
    let mut t = Test {
        shape,
        bytes: text.len() - lines.len(),
    };
    if t.shape.starts_with("csv") {
        t.bytes = text.len();
        let records: Vec<_> = csv::ReaderBuilder::new()
            .has_headers(false)
            .from_reader(text.as_bytes())
            .byte_records()
            .map(Result::unwrap)
            .collect();
        macro_rules! csv_test {
            ($lib:ident) => {
                t.bench(stringify!($lib), "parse", || {
                    let mut r = $lib::ReaderBuilder::new()
                        .has_headers(false)
                        .from_reader(text.as_bytes());
                    let mut row = $lib::ByteRecord::new();
                    let mut sum = 0;
                    while r.read_byte_record(&mut row).unwrap() {
                        sum += black_box(&row).len();
                    }
                    sum
                });
                t.bench(stringify!($lib), "write", || {
                    let mut w = $lib::Writer::from_writer(Vec::new());
                    for row in &records {
                        w.write_record(row.iter()).unwrap();
                    }
                    black_box(w.into_inner().unwrap()).len()
                });
            };
        }
        csv_test!(csv);
        csv_test!(simd_csv);
        return;
    }
    let serde = |s: &[u8]| serde_json::from_slice::<serde_json::Value>(s).unwrap();
    let sonic = |s: &[u8]| sonic_rs::from_slice::<sonic_rs::Value>(s).unwrap();
    t.bench("serde_json", "parse", || {
        lines
            .iter()
            .map(|s| serde(s)["value"].as_u64().unwrap() as usize)
            .sum()
    });
    t.bench("sonic-rs", "parse", || {
        lines
            .iter()
            .map(|s| sonic(s)["value"].as_u64().unwrap() as usize)
            .sum()
    });
    t.bench("sonic-rs", "project", || {
        lines
            .iter()
            .map(|s| sonic_rs::get(*s, &["value"]).unwrap().as_u64().unwrap() as usize)
            .sum()
    });
    t.bench("jiter", "parse", || {
        lines
            .iter()
            .map(|s| {
                let J::Object(o) = J::parse(s, false).unwrap() else {
                    panic!()
                };
                let J::Int(n) = &o.iter().find(|(k, _)| k == "value").unwrap().1 else {
                    panic!()
                };
                *n as usize
            })
            .sum()
    });
    t.bench("jiter", "project", || {
        lines
            .iter()
            .map(|s| {
                let mut p = Jiter::new(s);
                let mut k = p.next_object().unwrap();
                while k != Some("value") {
                    p.next_skip().unwrap();
                    k = p.next_key().unwrap();
                }
                let NumberInt::Int(n) = p.next_int().unwrap() else {
                    panic!()
                };
                n as usize
            })
            .sum()
    });
    // simd-json needs mutable storage, reset it inside the timed operation.
    let mut scratch = Vec::new();
    t.bench("simd-json", "parse", || {
        lines
            .iter()
            .map(|s| {
                use simd_json::prelude::*;
                scratch.clear();
                scratch.extend_from_slice(s);
                simd_json::to_borrowed_value(&mut scratch).unwrap()["value"]
                    .as_u64()
                    .unwrap() as usize
            })
            .sum()
    });
    let v: Vec<_> = lines.iter().map(|s| serde(s)).collect();
    t.bench("serde_json", "write", || {
        v.iter()
            .map(|v| black_box(serde_json::to_vec(v).unwrap()).len())
            .sum()
    });
    drop(v);
    let v: Vec<_> = lines.iter().map(|s| sonic(s)).collect();
    t.bench("sonic-rs", "write", || {
        v.iter()
            .map(|v| black_box(sonic_rs::to_vec(v).unwrap()).len())
            .sum()
    });
    drop(v);
    let v: Vec<_> = lines.iter().map(|s| J::parse(s, false).unwrap()).collect();
    t.bench("jiter", "write", || {
        v.iter().map(|v| black_box(v.to_json()).len()).sum()
    });
    drop(v);
    let mut data = text.into_bytes();
    let v: Vec<_> = data
        .split_mut(|&b| b == 10)
        .filter(|s| !s.is_empty())
        .map(|s| simd_json::to_borrowed_value(s).unwrap())
        .collect();
    t.bench("simd-json", "write", || {
        v.iter()
            .map(|v| black_box(simd_json::to_vec(v).unwrap()).len())
            .sum()
    });
}
