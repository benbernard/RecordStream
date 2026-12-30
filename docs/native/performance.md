# Native recs performance

The [full comparison](results/tables.md) covers 15 operations and
[224 measured rows](results/measurements.csv). Rust used eight physical
cores for `grep '{{value}} > 49'` on 10 GB of mixed JSONL. It took
**10.274 s** at **3,851,605 records/s**.
The wall-time ratios were 30.9× versus Perl XS and
8.3× versus compiled TS. CPU-time ratios were
4.6× and 1.3× respectively.

| Engine | Bare launch | 1 GB mixed grep | 10 GB mixed grep | 10 GB CPU |
|---|---:|---:|---:|---:|
| perl | 44.573 ms | 32.435 s (122,116/s) | 317.267 s (124,726/s) | 316.717 s |
| ts | 101.231 ms | 8.317 s (476,237/s) | 85.177 s (464,580/s) | 88.241 s |
| rust | 2.017 ms | 0.980 s (4,040,209/s) | 10.274 s (3,851,605/s) | 69.047 s |

The timed Rust source is `55a07a4`. The large Perl baselines ran in
concurrent pinned lanes. Rust and TS ran separately on CPUs 0–7.
The table reuses earlier Perl and TS throughput samples on the same
machine. It excludes interpreter-backed snippets. On a separate 100,000-row
test, the same filter inside a Perl `do` block took **705.122 ms**
through the Rust host and **441.805 ms** in the original Perl CLI.

The 10 GB file contains 39,571,456 rows with floating-point numbers,
nested objects, arrays, non-ASCII strings, missing fields and numeric strings.
Peak Rust RSS was 28,792 KiB. The 10 GB integer control has only
4,780,000 rows with long repeated strings. That took 0.610 seconds in
Rust. The previous 0.606 s result used that wide layout and an older
executable that could hand off a complete stream on the first decimal.
Do not extrapolate it to short mixed records.

The gap depends on the operation. The 1 GB mixed sort took 9.491 s in
Rust, 15.781 s in TS and 409.693 s in Perl. Peak RSS was 82.5 MiB,
5,352.0 MiB and 8,761.9 MiB respectively. For 10 GB grouped by team
with count, sum and max, the times were 35.466 s in Rust, 54.599 s in TS
and 584.318 s in Perl. On the 1 GB input, 1.058 s for the in-process
chain compares with 5.911 s for the OS pipe. Those trials read the same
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
  suppressed. Rust uses the locked release build at `55a07a4`. The harness
  also checks the worker trace for each of the six snippet modes.
  A later compatibility fix adds an opt-in encoding for assigned booleans
  with Cpanel::JSON::XS 4.37. The matrix used 4.40 and contains no
  assignment of a comparison result. These timings describe the named
  build, including its binary size.
* The large Perl trials ran in seven pinned lanes sharing the same input.
  Six use one physical core each. One uses two for the OS pipe and also
  runs sort and the JSON array case. CPU and memory contention may affect
  the Perl numbers. TS and native run one case at a time on CPUs 0–7.
  The integer control runs one engine at a time. The original Perl and TS
  throughput trials were reused for the final native measurement, on the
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
  31,079,016 bytes. See [database costs](results/database.csv)
  for 51 interleaved startup trials with and without server drivers,
  and [driver reproduction instructions](databases.md#reproduce-the-checks).

## Snippet overhead

The [paired test](results/snippets.csv) first checks the selected records,
then times nine invocations per cell. Each predicate selects 50,000 of
100,000 short records here. The [full table](results/tables.md#snippet-overhead)
also gives times at one row and 1,000 rows, CPU, RSS and variation. The
[script](../../native/bench/snippets.py) lists the exact arguments.

| Predicate | Rust host ms | Original Perl ms | Original TS ms | Worker started by Rust |
|---|---:|---:|---:|---|
| automatic | 5.808 | 440.319 | 188.258 | none |
| fast | 5.806 | — | — | none |
| Perl expression | 705.122 | 441.805 | — | perl |
| JS | 440.276 | — | 186.422 | node |
| Python SDK | 808.277 | — | ENOBUFS | python3 |
| Perl SDK | 662.741 | — | ENOBUFS | perl |

The automatic predicate is `{{value}} > 49`. Its native path needs no
interpreter. Wrapping the comparison in `do { ... }` selects a persistent
Perl process. The older reviewed build exchanged a complete request and
response for every record with the pure Perl codec. The revised host can
send up to 32 buffered requests together and select an installed XS codec.
The interpreter still executes the user program in order. Startup,
translation of records and pipe traffic remain measurable. On this input
the block took 1.6× the original Perl time. The fast predicate took
5.806 ms. That is a 121.4× wall-time ratio
against the interpreted block on this particular workload. TS-specific
SDK examples use the TS CLI as their reference.

With 100,000 rows, the TS CLI exited 1 while collecting the Python and
Perl SDK responses. Both reported `spawnSync ENOBUFS`. The status
column records the failure. The Rust host produced all 50,000 expected
matches in both cases. For the smaller, passing 1,000-row comparison,
the Python SDK took 32.431 ms through the Rust host
and 147.633 ms through TS. The Perl SDK took
26.492 ms and 176.775 ms respectively.

### Retesting the independent reviewer's snippets

The [replay script](../../native/bench/review_snippets.py) regenerates the
reviewer's seed-3 stream of integers, fractions, quoted numbers, exponents,
negative values and nulls. It checks parsed records against the appropriate
CLI before timing each command with a file argument. The table gives
seven-run medians in milliseconds at `ddb3cdb`, pinned to the same eight
physical cores as the throughput matrix. See [traces, CPU, peak RSS and
dispersion](results/review-snippets.csv). As with the matrix, the Python
parent sets a floor on reported RSS.

| Command | Rust engine | 20k Rust | 20k reference | 100k Rust | 100k reference |
|---|---|---:|---:|---:|---:|
| `grep '{{x}} > 2'` | Rust | 5.439 | 139.830 Perl | 15.159 | 510.166 Perl |
| `grep '{{x}} > 2 and 1'` | Rust | 5.609 | 136.795 Perl | 15.319 | 513.599 Perl |
| `grep '1; {{x}} > 2'` | Rust | 5.501 | 141.038 Perl | 14.928 | 514.204 Perl |
| `xform '{{q}} = 1; 1'` | Rust | 5.445 | 165.748 Perl | 15.445 | 646.083 Perl |
| `xform --lang js 'r.q = 1'` | Rust + Node | 243.006 | 130.935 TS | 902.911 | 213.103 TS |

For the `and` test with JSON::PP at 20,000 records, Rust took 6.293 ms
versus Perl's 788.788 ms. The first four commands no longer launch an
interpreter. The explicit JS assignment still took **1.86×** the TS time
at 20,000 rows and **4.24×** at 100,000. The JS filter above took **2.36×**
the TS time. The larger 100,000-row JS assignment exchanges complete
records with Node over pipes. Do not generalize the compiled filter
speedup to arbitrary user programs.

```sh
python3 native/bench/review_snippets.py --output review-snippets.csv
```

### Follow-up measurements

The following repeat covers [`1bdac93`](https://github.com/benbernard/RecordStream/tree/1bdac93c610c9951a6e253b93571094cd4186c13)
on the same eight physical cores on 2026-12-29. This is the executable
tested in [review 57](review.md#fifty-seventh-independent-review). The
original matrix above was measured separately. In 21 [bare launches per
engine](results/review-dispatch.csv), median wall time was 1.92 ms for
Rust, 45.071 ms for Perl and 102.348 ms for TypeScript.

The [mixed-input runs](results/review-throughput.csv) use the
same generator and `grep '{{value}} > 49'`. Each median covers three
trials, including process startup. An interpreter or a missing engine trace
fails the run.

| Size | Engine | Rows | Seconds | SD (s) | Records/s | CPU (s) | Peak KiB |
|---|---|---:|---:|---:|---:|---:|---:|
| 1GB | Rust | 3,960,832 | 1.035 | 0.053 | 3,825,642 | 6.924 | 28,596 |
| 10GB | Rust | 39,571,456 | 10.694 | 1.298 | 3,700,208 | 70.879 | 28,972 |

The three 10 GB wall times were 13.365, 10.534 and 10.694 seconds.
CPU time varied less, from 70.273 to 71.599 seconds. The table retains
the slower first run when computing dispersion. On the short 100,000-row
filter, automatic Perl syntax took 6.309 ms and the equivalent fast
expression took 6.341 ms. Neither started a worker.

These [predicates](results/review-predicates.csv) use nine runs. The
[reviewer's commands](results/review-commands.csv) use seven. Each time
is the median wall time in milliseconds. Both files also include CPU
time, memory, variance information and the observed engine. The difference
column compares the whole commands, including startup, conversion,
interpreter work and communication. A positive number means Rust took
longer. A failed reference has no timing.

| Interpreter case | Rows | Rust and worker (ms) | Reference (ms) | Extra ms | Ratio |
|---|---:|---:|---:|---:|---:|
| Perl expression filter | 1 | 23.065 | Perl 46.393 | -23.328 | 0.50× |
| JS filter | 1 | 30.655 | TS 101.858 | -71.203 | 0.30× |
| Python SDK filter | 1 | 24.106 | TS 135.929 | -111.823 | 0.18× |
| Perl SDK filter | 1 | 22.622 | TS 120.289 | -97.667 | 0.19× |
| Perl expression filter | 1,000 | 40.918 | Perl 50.324 | -9.406 | 0.81× |
| JS filter | 1,000 | 39.390 | TS 106.311 | -66.921 | 0.37× |
| Python SDK filter | 1,000 | 32.135 | TS 146.848 | -114.713 | 0.22× |
| Perl SDK filter | 1,000 | 36.288 | TS 171.176 | -134.888 | 0.21× |
| Perl expression filter | 100,000 | 1715.169 | Perl 445.292 | +1269.877 | 3.85× |
| JS filter | 100,000 | 425.368 | TS 193.376 | +231.992 | 2.20× |
| Python SDK filter | 100,000 | 811.237 | TS ENOBUFS | — | — |
| Perl SDK filter | 100,000 | 1147.174 | TS ENOBUFS | — | — |
| JS assignment | 20,000 | 271.097 | TS 127.593 | +143.504 | 2.12× |
| JS assignment | 100,000 | 983.751 | TS 214.665 | +769.086 | 4.58× |

The automatic predicate, the fast language and the four non-JS review
commands ran inside Rust. The explicit language cases above kept one
worker process for each invocation. A worker still adds substantial cost,
even when it stays open for every record.

```sh
python3 native/bench/dispatch.py --cpus 0,1,2,3,4,5,6,7 --output review-dispatch.csv
python3 native/bench/run.py --cpus 0,1,2,3,4,5,6,7 --require-native --engines rust --sizes 1GB,10GB --cases grep --output review-throughput.csv
python3 native/bench/snippets.py --cpus 0,1,2,3,4,5,6,7 --output review-predicates.csv
python3 native/bench/review_snippets.py --output review-commands.csv
```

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

## Streaming statistics

I compared local release builds before (`1fe49876`) and after the
[round 58 corrections](review.md#fifty-eighth-independent-review).
The [benchmark](../../native/bench/moments.py) interleaves builds, swaps
their order on each pair and discards a warm-up pair. Each command saw
300,000 JSON records grouped by six offsets from −1.7 billion to +1.7
billion. The two fields vary in eighths and quarters, and their offsets
have opposite signs. All executions traced only Rust.

The table uses records per **CPU second** from the median of 11 runs on
logical CPU 3 of a six-core Intel Core i5-9500, Linux x86-64. The machine
was shared, so elapsed time includes unrelated scheduling delays. The
[CSV](results/moments.csv) includes elapsed time, CPU deviations and
peak RSS. The five individual rates and the combined rate were all
within the 5% regression budget. Small positive changes may be noise.

| Aggregate | Before | After | Change |
|---|---:|---:|---:|
| var | 1,049,869 | 1,068,110 | +1.7% |
| stddev | 1,058,011 | 1,068,087 | +1.0% |
| cov | 1,023,842 | 1,036,062 | +1.2% |
| corr | 1,008,583 | 1,033,656 | +2.5% |
| linreg | 1,019,226 | 1,025,946 | +0.7% |
| all | 749,635 | 767,831 | +2.4% |

To reproduce, save the first release executable as `before`, build the
second from the same locked dependencies and run

```sh
python3 native/bench/moments.py ./before native/target/release/recs --cpu 3 --runs 11
```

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
