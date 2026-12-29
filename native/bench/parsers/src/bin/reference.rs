//! Reference DOMs, independent of CLI dependency features. See json_stream.py.
#[path = "../../driver.rs"]
mod driver;

fn main() {
    match std::env::args().nth(1).unwrap().as_str() {
        "serde_json" => driver::run(|s| {
            serde_json::from_slice::<serde_json::Value>(s).unwrap()["value"]
                .as_u64()
                .unwrap()
        }),
        "sonic-rs" => driver::run(|s| {
            use sonic_rs::JsonValueTrait;
            sonic_rs::from_slice::<sonic_rs::Value>(s).unwrap()["value"]
                .as_u64()
                .unwrap()
        }),
        "simd-json" => {
            let mut scratch = Vec::new();
            let mut buffers = simd_json::Buffers::default();
            driver::run(|s| {
                use simd_json::prelude::*;
                scratch.clear();
                scratch.extend_from_slice(s);
                simd_json::to_borrowed_value_with_buffers(&mut scratch, &mut buffers).unwrap()
                    ["value"]
                    .as_u64()
                    .unwrap()
            })
        }
        _ => panic!("expected serde_json, simd-json or sonic-rs"),
    }
}
