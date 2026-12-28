# Native recs performance

> **Work in progress.** The 0.606 s result below was for wide, integer-only
> JSON records. At `0e770d5`, even a single decimal could send a whole stream
> through Perl. That result does not predict performance on mixed records.
> The comparison and coverage figures below describe the earlier prototype.
> Native option coverage, standalone tests and new measurements are in progress.

[Startup and throughput tables](results/tables.md) · [All measurements](results/measurements.csv) · [Parser research](parsing.md)

On a six-core CPU set, the median empty `grep 1` was 1.025 ms. Filtering
4,780,000 wide JSONL records took 0.606 s native, 8.58 s in the compiled
TypeScript CLI and 35.19 s in Perl. These are mostly cached reads with
output discarded. The native cold-cache time was 2.94 s. Forcing the 5 GB
of selected output to storage after a cold read brought it to 7.63 s.
Short, nested, highly escaped or high-cardinality records stress different
parts of the implementation.

The [dispatch probe](results/dispatch.csv) separately measures a bare launch,
`--help`, `--version` and `-l` after the shortcut for static metadata.
One warmup precedes 21 measured launches including output to temporary files.
The bare invocation took 0.962 ms in Rust, 44.27 ms in Perl and 100.76 ms in
TS. Both Perl and Rust return 2 and print usage on stderr. TypeScript returns
0 and prints a command list on stdout. Version and list requests took 1.04
and 1.05 ms in Rust.

## Reproduce

Run at the repository root on a quiet Linux host. The full suite needs Rust,
Bun, Python 3, Perl with Cpanel::JSON::XS and Text::CSV_XS, GNU coreutils,
taskset and enough free space for a 10 GB input and 5 GB output. Set the
CPU list to physical cores on the machine. The TS 10 GB CSV probe uses
a separate resident-memory guard. Lower `CSV_GIB` when RAM is limited.
The measurements below used 26 GiB for that probe.

```sh
bash native/bench/all.sh 2,3,4,5,6,7 .cache/measurements
```

For a quick sample after building the release binaries, run
`python3 native/bench/run.py --cpus 2,3,4,5,6,7 --sizes empty,one,ten,short --cases grep,xform,eval,fromcsv`.
The script accepts a subset of cases, engines, sizes and a trial count.
The parser-only study has a separate build and run command in
[parsing.md](parsing.md).

## What was measured

* Collected 2026-12-28 on AMD Ryzen 7 5800X, 8 physical cores, 16 logical
  CPUs, 62.7 GiB RAM, Linux 7.0.0-43-generic x86-64, powersave governor,
  boost enabled. The main suite restricted all processes to CPUs 2–7.
  The assembly probes used one CPU. The single-worker control uses
  `RAYON_NUM_THREADS=1`. No machine-wide cache flush or frequency changes.
* Perl 5.40.1 runs the repository's fatpacked recs with Cpanel::JSON::XS
  4.40 and Text::CSV_XS 1.61. `HARNESS_ACTIVE=1` requests deterministic
  JSON as in Perl's tests. The TS baseline is the compiled Bun executable
  with update checks suppressed. Rust release builds use the checked-in
  Cargo lockfile. Baselines were collected before optimizing the hot paths.
  Native end-to-end measurements cover commit `e4acd7b`, and the separate
  storage experiment used the earlier parallel-read build. These measurements
  are tied to those implementations, including their dispatch choices.
* A Python driver times the whole child process with a monotonic clock.
  Empty, one-row and ten-row inputs use a warmup and 11 measured launches.
  File workloads use three measured passes. The CSV records the median wall
  time, population standard deviation, median user plus system CPU, largest
  wait4 peak RSS in KiB and input records per median second. Pipe CPU is
  summed and peak RSS is the larger child high-water mark. A fork can inherit
  the parent's high-water floor, visible around 18 MiB for native startup.
  Independent GNU time runs from a shell measured 4,620 KiB for empty grep,
  4,712 KiB for xform and 5,124 KiB for sort on that build.
* The generator repeats a deterministic 1,000-row block with 16 groups,
  100 numeric values and an ASCII payload of 24 or 2,048 bytes. Sizes are
  decimal and rounded up to a block. The 10 GB JSON file is 10,000,534,360
  bytes. Grep selects half of the input. Sort orders numeric values. Collate
  groups by team and computes count, sum and maximum. Join has a 16-row
  lookup. Multiplex runs a single global count. The array test has 31,000
  elements. The tables include actual command lines and every measured size.
* Generated inputs are removed after each group. Array and whole-dataset
  baselines have smaller test sizes to keep the working set bounded. The
  10 GB subset covers JSONL, CSV and split text. TypeScript loads CSV into
  one JS string and materializes rows. The [10 GB TS test](results/ts-csv.txt)
  exited 1 with an out-of-memory diagnostic at 19,685,324 KiB, below the
  guard. Its missing table cell has no throughput value. CPU time, wall
  time and RSS for the failed attempt are recorded separately.
* The storage test issues `POSIX_FADV_DONTNEED` only on its own clean file,
  checks residency via mincore, and measures wall time, CPU and time through
  fsync. A warmup read sometimes left only 43% resident for the read-only
  control. Check [the individual trials](results/storage.csv) before comparing
  runs. In particular the first 10 GB identity and CSV passes crossed cache transitions,
  with standard deviations of 1.19 and 1.18 s across three trials. No claim of sustained
  disk bandwidth follows from the fastest cached rate.

## Rust and assembly

The [first probe](results/probe-initial.txt) and [repeat](results/probe.txt)
use 200,000 short JSON records, one warmup and nine measured passes.
The initial newline scan took 0.319 ms with memchr and 0.334 ms with
handwritten AVX2. The repeat was 0.251 and 0.197 ms. The repeat's entire
scan is under 1% of the 29.15 ms sonic-rs parse-and-filter time. The manual
AVX2 string writer took 1.39 ms against 1.41 ms for Rust intrinsics initially,
then 1.24 against 1.33 ms. Both outputs were checked against serde_json.
These small, workload-specific wins do not justify an architecture-specific
runtime. The shipped code uses Rust, vectorized library routines, borrowed
fields and independent line ranges. Assembly is confined to the probe.

On the repeat, a serde_json parse took 47.85 ms, parse plus serialization
62.00 ms and parse plus stable sort 218.76 ms. Sonic-rs lazy filtering took
23.98 ms. Full parsing and writing took 39.60 ms. Validating and emitting
flat records in input order took 37.39 ms versus 38.28 ms with sorted keys,
about 2.4% for deterministic output in this four-key case. The measured
single-worker warm grep took 1.90 s against 0.73 s with six CPUs. Cold
storage narrowed the gap to 3.32 versus 2.94 s.

## Snippets

[Measured invocations](results/snippets.csv) include engine startup and verify
every selected value before timing. For one record, explicit fast mode took
0.986 ms and the equivalent automatically recognized Perl expression 0.970 ms.
Wrapping the predicate in a Perl block took 51.04 ms. JS took 104.44 ms,
the Python SDK 132.77 ms and the Perl SDK 119.93 ms. At 1,000 records the
same six paths took 1.18, 1.18, 51.92, 105.52, 149.90 and 171.82 ms
respectively. These timings include the TS host for explicit SDK languages.
