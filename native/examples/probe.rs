//! Compare equivalent newline scans, then estimate their share of JSONL work.
//! cargo run --release --example probe
#[allow(dead_code)]
#[path = "../src/expr.rs"]
mod expr;
#[allow(dead_code)]
#[path = "../src/flat.rs"]
mod flat;
#[allow(dead_code)]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "../src/value.rs"]
mod value;
use serde_json::Value;
use std::{hint::black_box, time::Instant};

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,popcnt")]
unsafe fn newline_avx2(bytes: &[u8]) -> usize {
    let mut count = 0;
    let (blocks, tail) = bytes.as_chunks::<32>();
    for block in blocks {
        let hits: usize;
        // Each load is exactly one complete 32-byte block. The tail is scalar.
        std::arch::asm!(
            "vpcmpeqb {mask}, {nl}, ymmword ptr [{src}]",
            "vpmovmskb {n:e}, {mask}",
            "popcnt {n:e}, {n:e}",
            nl = in(ymm_reg) std::arch::x86_64::_mm256_set1_epi8(10),
            mask = out(ymm_reg) _,
            src = in(reg) block.as_ptr(),
            n = lateout(reg) hits,
            options(nostack, readonly, pure)
        );
        count += hits;
    }
    count + tail.iter().filter(|&&x| x == 10).count()
}

fn bench(label: &str, bytes: usize, mut run: impl FnMut() -> usize) -> usize {
    let answer = run();
    let mut timings = [0f64; 9];
    for t in &mut timings {
        let start = Instant::now();
        assert_eq!(black_box(run()), answer);
        *t = start.elapsed().as_secs_f64();
    }
    timings.sort_by(f64::total_cmp);
    println!(
        "{label:<24} {:8.3} ms {:8.1} MB/s",
        timings[4] * 1e3,
        bytes as f64 / timings[4] / 1e6
    );
    answer
}

fn main() {
    let mut data = String::new();
    for i in 0..200_000 {
        data.push_str(&format!(
            "{{\"id\":{i},\"team\":\"t{}\",\"value\":{},\"text\":\"abcdefghijklmnopqrstuvwx\"}}\n",
            i % 16,
            i * 37 % 100
        ));
    }
    let bytes = data.len();
    let lines = bench("memchr", bytes, || {
        memchr::memchr_iter(10, black_box(data.as_bytes())).count()
    });
    assert_eq!(lines, 200_000);
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("popcnt") {
        assert_eq!(
            bench("AVX2 assembly", bytes, || unsafe {
                newline_avx2(black_box(data.as_bytes()))
            }),
            lines
        );
    }
    let parse = |line: &str| serde_json::from_str::<Value>(line).unwrap();
    bench("parse", bytes, || {
        data.lines()
            .map(|l| black_box(parse(l)).as_object().unwrap().len())
            .sum()
    });
    bench("parse + filter", bytes, || {
        data.lines()
            .filter(|l| parse(l)["value"].as_i64().unwrap() > 49)
            .count()
    });
    let mut buf = Vec::new();
    bench("parse + serialize", bytes, || {
        data.lines()
            .map(|l| {
                buf.clear();
                serde_json::to_writer(&mut buf, &parse(l)).unwrap();
                black_box(&buf).len()
            })
            .sum()
    });
    use sonic_rs::JsonValueTrait;
    let n = bench("sonic lazy filter", bytes, || {
        data.lines()
            .filter(|l| sonic_rs::get(*l, &["value"]).unwrap().as_i64().unwrap() > 49)
            .count()
    });
    assert_eq!(n, 100000);
    let mut cache = flat::Cache::default();
    let selected = bench("learned layout filter", bytes, || {
        data.lines()
            .filter(|s| {
                let line = s.as_bytes();
                let value = match cache.parse(line, false) {
                    Some(row) => row.get("value").unwrap(),
                    None => flat::Flat::parse(line).unwrap().get("value").unwrap(),
                };
                value.num().integral().unwrap() > 49
            })
            .count()
    });
    assert_eq!(selected, n);
    let sonic = |s: &str| sonic_rs::from_str::<sonic_rs::Value>(s).unwrap();
    bench("sonic parse + filter", bytes, || {
        data.lines()
            .filter(|l| sonic(l)["value"].as_i64().unwrap() > 49)
            .count()
    });
    bench("sonic parse + serialize", bytes, || {
        data.lines()
            .map(|l| {
                buf.clear();
                sonic_rs::to_writer(&mut buf, &sonic(l)).unwrap();
                black_box(&buf).len()
            })
            .sum()
    });
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        let strings: Vec<_> = (0..8192)
            .map(|i| "a".repeat(2048) + if i % 13 == 0 { "\n" } else { "" })
            .collect();
        let mut reference = Vec::new();
        for s in &strings {
            serde_json::to_writer(&mut reference, s).unwrap();
        }
        for asm in [false, true] {
            bench(
                if asm {
                    "asm JSON strings"
                } else {
                    "Rust SIMD JSON strings"
                },
                reference.len(),
                || unsafe {
                    if asm {
                        encode::<true>(&strings, &mut buf)
                    } else {
                        encode::<false>(&strings, &mut buf)
                    }
                },
            );
            assert_eq!(buf, reference);
        }
    }
    for sorted in [false, true] {
        bench(
            if sorted {
                "flat sorted keys"
            } else {
                "flat input order"
            },
            bytes,
            || {
                data.lines()
                    .map(|s| {
                        buf.clear();
                        let flat = flat::Flat::parse(s.as_bytes()).unwrap();
                        if sorted {
                            flat.encode::<true>(&mut buf, None)
                        } else {
                            flat.encode::<false>(&mut buf, None)
                        }
                        .unwrap();
                        black_box(&buf).len()
                    })
                    .sum()
            },
        );
    }
    bench("parse + stable sort", bytes, || {
        let mut records: Vec<_> = data.lines().map(parse).collect();
        records.sort_by_cached_key(|r| r["value"].as_i64());
        black_box(records).len()
    });
}

// Serializer fast path for unescaped UTF-8. Compare identical operations and
// tail handling with compiler-generated SIMD and explicitly scheduled assembly.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn clean<const ASM: bool>(input: &[u8]) -> bool {
    use std::arch::x86_64::*;
    let (blocks, tail) = input.as_chunks::<32>();
    let quote = _mm256_set1_epi8(34);
    let slash = _mm256_set1_epi8(92);
    let limit = _mm256_set1_epi8(31);
    for b in blocks {
        let mask: i32;
        // The source always contains 32 readable bytes. A byte is special
        // iff it equals quote, equals backslash or is <= 31 unsigned.
        if ASM {
            std::arch::asm!(
                "vmovdqu {v}, ymmword ptr [{ptr}]",
                "vpminub {lo}, {v}, {limit}",
                "vpcmpeqb {lo}, {lo}, {v}",
                "vpcmpeqb {q}, {v}, {quote}",
                "vpcmpeqb {v}, {v}, {slash}",
                "vpor {q}, {q}, {lo}",
                "vpor {q}, {q}, {v}",
                "vpmovmskb {result:e}, {q}",
                ptr=in(reg)b.as_ptr(), limit=in(ymm_reg)limit,
                quote=in(ymm_reg)quote, slash=in(ymm_reg)slash,
                v=out(ymm_reg)_, lo=out(ymm_reg)_, q=out(ymm_reg)_,
                result=lateout(reg)mask, options(pure,readonly,nostack)
            );
        } else {
            let v = _mm256_loadu_si256(b.as_ptr().cast());
            let lo = _mm256_cmpeq_epi8(_mm256_min_epu8(v, limit), v);
            let special = _mm256_or_si256(_mm256_cmpeq_epi8(v, quote), _mm256_cmpeq_epi8(v, slash));
            mask = _mm256_movemask_epi8(_mm256_or_si256(lo, special));
        }
        if mask != 0 {
            return false;
        }
    }
    tail.iter().all(|&x| x > 31 && x != 34 && x != 92)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn encode<const ASM: bool>(values: &[String], buf: &mut Vec<u8>) -> usize {
    buf.clear();
    for s in values {
        if clean::<ASM>(s.as_bytes()) {
            buf.push(34);
            buf.extend_from_slice(s.as_bytes());
            buf.push(34);
        } else {
            serde_json::to_writer(&mut *buf, s).unwrap();
        }
    }
    black_box(buf).len()
}
