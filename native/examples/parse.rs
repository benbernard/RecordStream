//! Linux, run with native/bench/json_stream.py. Same modules and features
//! as the CLI. Include the borrowed fast path in the stream control.
#![allow(dead_code)]
#[cfg(target_os = "linux")]
#[path = "../bench/parsers/driver.rs"]
mod driver;
#[path = "../src/expr.rs"]
mod expr;
#[path = "../src/flat.rs"]
mod flat;
#[path = "../src/json.rs"]
mod json;
#[path = "../src/value.rs"]
mod value;

#[cfg(target_os = "linux")]
fn main() {
    let owned = |line: &[u8]| {
        let row = json::decode(line, false).unwrap();
        row["value"].num().integral().unwrap() as u64
    };
    let mut cache = flat::Cache::default();
    match std::env::args().nth(1).unwrap().as_str() {
        "owned" => driver::run(owned),
        "stream" => driver::run(|line| {
            if let Some(row) = cache.parse(line, false) {
                row.get("value").unwrap().num().integral().unwrap() as u64
            } else if let Some(row) = cache.compact(line, false) {
                row.get("value").unwrap().num().integral().unwrap() as u64
            } else {
                owned(line)
            }
        }),
        _ => panic!("expected stream or owned"),
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("The pinned process CPU benchmark needs Linux.");
}
