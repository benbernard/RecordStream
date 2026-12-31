"""Instrument a fresh, disposable post-PR 131 source copy. Linux only."""
from pathlib import Path
import shutil
import sys

dest = Path(sys.argv[1])
shutil.copytree("native", dest, ignore=shutil.ignore_patterns("target", ".git", "__pycache__"))
src = dest / "src"

# Stride coprime with the 4096-line fixture. Sample on the worker thread,
# excluding time blocked behind another stage. Charge the two clock reads
# conservatively by subtracting a separately measured empty interval.
meter = """
mod meter {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    static TOTAL: [AtomicU64; 2] = [const {AtomicU64::new(0)}; 2];
    thread_local! {
        static N: std::cell::Cell<[u64; 2]> = const {std::cell::Cell::new([0; 2])};
    }
    fn clock() -> u64 {
        let mut ts = libc::timespec {tv_sec: 0, tv_nsec: 0};
        // SAFETY: ts holds space for one initialized timespec.
        assert_eq!(unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) }, 0);
        ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
    }
    pub struct Sample(usize, u64, u64);
    pub fn start(kind: usize) -> Option<Sample> {
        let mut n = N.get();
        n[kind] += 1;
        N.set(n);
        if n[kind] % 127 != 0 {return None;}
        let a = clock();
        let b = clock();
        Some(Sample(kind,b,b-a))
    }
    impl Drop for Sample {
        fn drop(&mut self) {
            let elapsed = (clock() - self.1).saturating_sub(self.2);
            TOTAL[self.0].fetch_add(elapsed * 127, Relaxed);
        }
    }
    pub fn report() {
        eprintln!("{} parse_ns={} write_ns={}", std::env::args().nth(1).unwrap(),
            TOTAL[0].load(Relaxed), TOTAL[1].load(Relaxed));
    }
}
"""
main = src / "main.rs"
main.write_text(main.read_text().replace("std::process::exit(snippets::end_status().unwrap_or(status));",
                                          "meter::report(); std::process::exit(snippets::end_status().unwrap_or(status));") + meter)
for name, key, kind in [
        ("json", "pub fn decode(", 0),
        ("flat", "fn read(line:", 0),
        ("flat/shape", "pub fn parse<'a>(", 0),
        ("flat/layout", "pub fn write(", 1),
        ("flat", "pub fn write(", 1),
        ("stream", "fn json(", 1),
        ("stream", "    out.push(b'{');", 1),
]:
    f = src / (name + ".rs")
    if not f.exists():
        continue
    text = f.read_text()
    assert text.count(key) == 1
    at = text.index(key)
    if "fn " in key:
        at = text.index("{", at) + 1
    f.write_text(text[:at] + f"\nlet _sample = crate::meter::start({kind});\n" + text[at:])
