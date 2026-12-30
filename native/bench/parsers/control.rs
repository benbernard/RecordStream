//! Copied into the unmodified control sources by control.sh on Linux.
#![allow(dead_code)]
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

fn main() {
    let owned = |line: &[u8]| {
        let row = json::decode(line, false).unwrap();
        row["value"].num().integral().unwrap() as u64
    };
    match std::env::args().nth(1).unwrap().as_str() {
        "owned" => driver::run(owned),
        "stream" => driver::run(|line| {
            if let Some(row) = flat::Flat::parse(line) {
                row.get("value").unwrap().num().integral().unwrap() as u64
            } else {
                owned(line)
            }
        }),
        _ => panic!("expected stream or owned"),
    }
}
