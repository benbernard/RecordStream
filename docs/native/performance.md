# Native recs performance

The [full comparison](results/tables.md) covers 15 operations and
[224 measured rows](results/measurements.csv). Rust completed the
10 GB mixed filter in **10.054 seconds** at **3,936,036 records/s**.
That is 31.6× the throughput of Perl XS and 8.5× that of the
compiled TS command on this corpus.

| Engine | Bare launch | 1 GB mixed grep | 10 GB mixed grep |
|---|---:|---:|---:|
| perl | 44.957 ms | 32.435 s (122,116/s) | 317.267 s (124,726/s) |
| ts | 100.885 ms | 8.317 s (476,237/s) | 85.177 s (464,580/s) |
| rust | 1.976 ms | 0.949 s (4,172,969/s) | 10.054 s (3,936,036/s) |

The filter is `grep '{{value}} > 49'`. The 10 GB file contains
39,571,456 rows, with floating-point numbers, nested objects, arrays,
non-ASCII strings, missing fields and numeric strings. Peak Rust RSS was
29,004 KiB. A separate 10 GB integer control has only
4,780,000 rows with long repeated strings. That took
0.554 seconds in Rust. The previous 0.606 s result used that wide
layout and an older executable that could hand off a complete stream on
the first decimal. Do not extrapolate it to short mixed records.

The gap depends on the operation. The 1 GB mixed sort took 9.034 s in
Rust, 15.781 s in TS and 409.693 s in Perl. Peak RSS was 81.5 MiB,
5,352.0 MiB and 8,761.9 MiB respectively. For 10 GB grouped by team
with count, sum and max, the times were 37.499 s in Rust, 54.599 s in TS
and 584.318 s in Perl. On the 1 GB input, 1.232 s for the in-process
chain compares with 5.659 s for the OS pipe. Those trials read the same
rows, but the pipe also writes and re-parses each matching row.

The [dispatch probe](results/dispatch.csv) times bare invocations, help,
version and command listing, with one warmup and 21 launches per cell.
For a bare invocation Perl and Rust print usage to stderr and return 2.
TS returns 0 and writes to stdout. The 15-command matrix also times
empty, one-record and ten-record inputs, including real work and exit.

## Reproduce

On Linux, build from a clean checkout with Rust, a C toolchain, Bun, Node,
Python 3, Perl, Cpanel::JSON::XS, Text::CSV_XS and taskset. Allow at least
25 GB of scratch storage for the generated data and room for temporary
runs. Use an empty output directory.

```sh
bash native/bench/all.sh 0,1,2,3,4,5,6,7 .cache/measurements
```

The command builds the binaries, generates the files, checks engine
traces, runs the trials, validates the matrix and writes `tables.md`.
The scripts delete their generated input files. The command list and
TS argument adaptations are at the [end of the tables](results/tables.md#command-lines).
Adjust the CPU assignments in [lanes.sh](../../native/bench/lanes.sh)
for a different topology. The heavy matrix runs outside CI. To run a
short sample after building both executables use

```sh
python3 native/bench/run.py --cpus 0,1,2,3,4,5,6,7 --sizes empty,one,ten,short --cases grep,xform,eval,sort,collate,fromcsv --require-native
```

## Machine and method

* AMD Ryzen 7 5800X, eight physical cores, sixteen hardware threads,
  62.7 GiB RAM, Linux 7.0.0-43-generic x86-64, powersave governor, boost
  enabled. Measurements collected on 2026-12-28. No machine-wide frequency
  or cache settings were changed.
* The Perl baseline uses Perl 5.40.1 with the fatpacked CLI, Cpanel::JSON::XS
  4.40 and Text::CSV_XS 1.61. HARNESS_ACTIVE requests the same deterministic
  JSON as in the Perl tests. TS runs the compiled Bun CLI with its updater
  suppressed. Rust uses the locked release build at `5d6e809`. Later commits
  add pipe, key group and process-table fixes. This is a measured snapshot.
* The large Perl trials ran in seven pinned lanes sharing the same input.
  Six use one physical core each. One uses two for the OS pipe and also
  runs sort and the JSON array case. CPU and memory contention may affect
  the Perl numbers. TS and native run one case at a time on CPUs 0–7.
  The integer control runs one engine at a time. The original Perl and TS
  throughput trials were reused for the second native measurement, on the
  same machine with the same commands, generator and record counts.
* Python times complete processes using the monotonic clock and wait4.
  Input comes from a generated local file redirected to stdin. Output
  goes to the null device, except for the explicit OS pipe. Files are
  typically cached. These trials do not include a durable output write.
  Startup uses a warmup and eleven measured runs per cell. Throughput
  uses three. The CSV includes median wall time, population standard
  deviation, median user plus system time, maximum reported RSS in KiB
  and input rows per median second. For pipes, CPU is the sum and RSS is
  the larger individual high-water mark. Forked processes can inherit
  the Python launcher's RSS floor, particularly on small inputs.
* Each invocation enables backend tracing. For legacy programs the engine
  label comes from launching the Perl or TS executable directly. Each
  native process must emit its Rust dispatch marker, including both ends
  of a pipe. The main matrix rejects an interpreter marker or a missing
  trace. Snippet timings below record the specific evaluator.
* The generator uses seed 7 and repeats a block of 4,096 mixed records
  to the first complete block over the decimal byte target. Some values
  are quoted decimal strings or integers. Optional fields vary between
  rows. CSV and split use id, team, value and text. The integer control
  repeats 1,000 flat records with a 2,048-character payload. The array
  trial uses one 64 MB JSON array. It tests array decoding separately from
  the large JSONL streams.
* The 1 GB tests include sort, join, multiplex, both pipelines and table
  output. The 10 GB comparison covers the seven operations listed in
  [run.py](../../native/bench/run.py) as STREAM. There is no 10 GB sort,
  join, pivot, multiplex, chain or table timing. TS fromcsv reads the
  whole input. Its [separate 10 GB trial](results/ts-csv.txt) exceeded
  the 16 GiB memory guard after 8.783 s. It produced no usable throughput
  measurement. The other 224 engine/size/command combinations completed.
* The release binary with all database clients is
  31,032,016 bytes. See [database costs](results/database.csv)
  for 51 interleaved startup trials with and without server drivers,
  and [driver reproduction instructions](databases.md#reproduce-the-checks).

## Snippet overhead

[The six-mode test](results/snippets.csv) verifies the selected records
before timing. With 100,000 short integer inputs and 50,000 matches the
explicit fast predicate took 5.866 ms, the equivalent
automatically recognized Perl expression 6.121 ms,
a Perl block 7753.305 ms, JS
1512.788 ms, Python 1670.168 ms and the Perl
SDK 7728.524 ms. Those medians include process launch, the
persistent interpreter where needed, per-record communication and output.
One-record timings in the table separate much of the launch cost. Simple
comparisons do not need a new syntax to stay in Rust.

## Arithmetic and parser experiments

[Seven interleaved trials](results/arithmetic.csv) on the same 1 GB input
compared the earlier history-dependent implementation at `dca4182` to
`332208b`. Median time fell from 1.163 to 1.077 s for grep, 1.601 to
1.528 s for xform and 1.190 to 0.940 s for eval. The run-to-run spread is
large enough that the small differences should not be read as guaranteed
speedups. The experiment found no evidence of a slowdown. See
[the arithmetic harness](../../native/bench/arithmetic.py) to repeat this
comparison with two locally built executables.

Separately, the original regression was reproduced on two development
fixtures of 709,430 rows each. Both contained floating-point values,
arrays and nested objects. One also had non-ASCII names. With
`grep '{{value}} > 990'` all six executions (two files, each as an
argument, redirected input and a pipe) traced only the Rust engine and
produced the same 7,205 lines byte for byte as Perl XS. These were
correctness checks on a separate machine, excluded from the timed tables.

The [parser study](parsing.md) includes a wider set of input shapes.
The following probes and [cold storage trials](results/storage.csv) are
historical component measurements from the earlier six-core build.
The cold trial used a private test file and checked page residency with
mincore after POSIX_FADV_DONTNEED. Its 10 GB integer control took 2.94 s
for a cold read and 7.63 s including synchronization of the 5 GB output.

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
