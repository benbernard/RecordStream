//! Time just the per-record work. Framing, input and warmup are outside
//! both clocks. Read bounded batches from the producer, never a GB file.
use rustix::time::{clock_gettime, ClockId};
use std::{
    hint::black_box,
    io::{self, BufRead, Read},
    time::Instant,
};

fn cpu() -> i64 {
    let t = clock_gettime(ClockId::ProcessCPUTime);
    t.tv_sec * 1_000_000_000 + t.tv_nsec as i64
}

// Give Callgrind one stable collection boundary, excluding I/O, LF
// splitting, clock calls, the allocator's setup and the warmup.
#[inline(never)]
fn measure(lines: &[&[u8]], parse: &mut impl FnMut(&[u8]) -> u64) -> u64 {
    let mut sum = 0;
    for line in lines {
        sum += parse(line);
    }
    sum
}

pub fn run(mut parse: impl FnMut(&[u8]) -> u64) {
    let mut input = io::stdin().lock();
    let mut data = Vec::new();
    let (mut nanos, mut wall, mut rows, mut sum) = (0, 0, 0, 0);
    loop {
        data.clear();
        input
            .by_ref()
            .take(32_000_000)
            .read_to_end(&mut data)
            .unwrap();
        if data.is_empty() {
            break;
        }
        if data.last() != Some(&10) {
            input.read_until(10, &mut data).unwrap();
        }
        let lines: Vec<_> = data.split(|&b| b == 10).filter(|s| !s.is_empty()).collect();
        if rows == 0 {
            for line in lines.iter().take(128) {
                black_box(parse(line));
            }
        }
        rows += lines.len();
        let start = Instant::now();
        let before = cpu();
        sum += measure(&lines, &mut parse);
        nanos += cpu() - before;
        wall += start.elapsed().as_nanos();
    }
    assert!(rows != 0);
    println!("{nanos} {wall} {rows} {sum}");
}
