//! Time just the per-record work. Input, framing and warmup are outside both clocks.
use rustix::time::{clock_gettime, ClockId};
use std::{hint::black_box, time::Instant};

fn cpu() -> i64 {
    let t = clock_gettime(ClockId::ProcessCPUTime);
    t.tv_sec * 1_000_000_000 + t.tv_nsec as i64
}

pub fn run(mut parse: impl FnMut(&[u8]) -> u64) {
    let mut args = std::env::args().skip(2);
    let data = std::fs::read(args.next().unwrap()).unwrap();
    let runs = args.next().unwrap().parse::<usize>().unwrap();
    let copies = args.next().unwrap().parse::<usize>().unwrap();
    let lines: Vec<_> = data.split(|&b| b == 10).filter(|s| !s.is_empty()).collect();
    assert!(!lines.is_empty());
    for line in lines.iter().take(128) {
        black_box(parse(line));
    }
    for _ in 0..runs {
        let start = Instant::now();
        let before = cpu();
        let mut sum = 0;
        for _ in 0..copies {
            for line in &lines {
                sum += parse(line);
            }
        }
        let nanos = cpu() - before;
        let wall = start.elapsed().as_nanos();
        println!("{nanos} {wall} {} {sum}", lines.len() * copies);
    }
}
