# Streaming JSON records in native recs

The parser learns the field names, order and punctuation of recurring
records. It validates the entire next record into typed byte ranges,
then reads the fields the command uses. A new shape goes through the usual
parsers. All paths keep the existing output order, numeric policies and
command interface. No switch is needed.

## Measurement environment

The native comparison starts at `627e3dd0981b7b2f3ae22d571b51cad6c82e8d12`,
the integrated CLI and Explorer on `fast-recs`. Its tree is identical to
the merge into `master` at `32569b2a`. The runs used enterprise,
a shared Intel Core i5-9500 with six physical cores, AVX2, 9 MiB L3 and
30 GiB memory. It ran Ubuntu 26.04.1 LTS,
Linux 7.0.0-48, the powersave governor, Rust 1.101.0, GCC 15.2 and Python
3.14.4. Cargo used the release profile with the checked-in lockfiles.
Only the consumer was pinned. Runs alternated the order of the old and new
executables. The CPU clock excludes time waiting to be scheduled. Cache,
memory, frequency and kernel costs can still vary under load.

## Native parse throughput

The comparison uses the previous streaming dispatch, including its
borrowed compact-object path, followed by the same integer lookup in both
builds. Each cell is one gigabyte, seven trials per build on CPU 3.
Ratios are calculated before rounding the displayed rates. The
[raw samples](results/json-parse.csv) include the per-trial CPU and wall
times. One-minute load at the start of each pair of series ranged from
4.98 to 9.27 on this six-core machine.

| Input | GB/s before | GB/s after | Rows/s before | Rows/s after | Speedup |
| --- | ---: | ---: | ---: | ---: | ---: |
| flat | 0.270 | 0.935 | 4,836,057 | 16,721,576 | 3.46× |
| wide | 0.096 | 1.461 | 45,337 | 693,621 | 15.30× |
| deep | 0.128 | 1.692 | 137,235 | 1,819,340 | 13.26× |
| strings | 0.327 | 1.805 | 161,287 | 890,943 | 5.52× |
| numbers | 0.175 | 0.797 | 179,445 | 816,793 | 4.55× |
| long | 9.081 | 19.070 | 8,660 | 18,186 | 2.10× |
| log | 0.237 | 1.857 | 790,109 | 6,182,701 | 7.83× |
| mixed | 0.250 | 0.877 | 4,593,599 | 16,129,959 | 3.51× |
| unique | 0.292 | 0.703 | 3,840,395 | 9,257,498 | 2.41× |

All nine ratios of medians exceeded 2×. The changing-key input measured
2.33× to 2.49× across seven pairs even though it could never reuse a
layout. The 1 MiB ASCII field had the smallest margin. Its seven pairs
ranged from 1.85× to 2.16×, with two below 2×. All 56 pairs on the other
inputs exceeded 2×.

A [longer repeat](results/json-long.csv) of just that case with
`--shapes long --cases stream --copies 3 --runs 9` measured 9.13 and
18.77 GB/s, or 2.06× at load 8.81. The nine pairs ranged from 1.84× to
2.28×, with two below 2×. Each trial processed 3,001,147,578 bytes and
verified 2,862 rows. Each batch is larger than the last-level cache.
Other users of memory bandwidth can affect the measured rate.

## End-to-end commands

The table gives the original CPU seconds divided by the current CPU
seconds. Each build processed 1 GB three times per cell on CPU 4.
One-minute load ranged from 4.43 to 11.43. All 54 medians improved.
The smallest ratio was 1.09×, the largest 11.87× and the median across
cases 3.51×. All 162 individual pairs also improved. The [raw command
samples](results/json-cli.csv) include absolute CPU seconds, GB/s,
rows/s, wall time and the number of processes started.

| Input | grep | xform | eval | collate | sort | tocsv |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| flat | 1.68× | 1.53× | 1.67× | 3.22× | 1.38× | 3.49× |
| wide | 8.55× | 7.26× | 11.03× | 11.87× | 5.98× | 11.09× |
| deep | 6.36× | 4.95× | 8.35× | 9.93× | 4.28× | 9.24× |
| strings | 4.44× | 4.75× | 4.10× | 4.21× | 3.14× | 2.20× |
| numbers | 6.03× | 6.96× | 3.25× | 3.79× | 5.51× | 3.37× |
| long | 1.29× | 1.27× | 1.30× | 3.61× | 1.09× | 6.57× |
| log | 4.22× | 3.65× | 3.84× | 4.16× | 3.08× | 3.52× |
| mixed | 1.70× | 1.47× | 1.63× | 3.16× | 1.42× | 3.50× |
| unique | 1.55× | 1.35× | 1.59× | 2.97× | 1.30× | 3.08× |

The commands use the existing [benchmark arguments](../../native/bench/run.py).
Grep tests whether `value` exceeds 49. Xform adds one and stores the
result as `adjusted`. Eval doubles the value. Collate groups by team and
computes count, sum and maximum. Sort uses the numeric value key. Tocsv
writes id, team, value and text. To bound temporary storage, each sort
trial runs 58–63 independent sorts of about 16 MB each. This includes
all process starts and output but excludes a global merge. The other
commands each process a continuous stream.

## Ten gigabytes in one pipe

One process consumed ten copies of the mixed stream, totaling
10,000,000,400 bytes and 183,901,480 rows per trial. The
[three alternating pairs](results/json-ten.csv) ran on CPU 3 with
one-minute load 10.06 for parsing and 8.30 for grep. The parser verified
the sum of the selected values, 9,102,404,540. Grep read the same pipe
and wrote selected records to the null device.

| Test | CPU s before | CPU s after | Rows/s before | Rows/s after | Speedup |
| --- | ---: | ---: | ---: | ---: | ---: |
| Parse and lookup | 40.576 | 11.402 | 4,532,303 | 16,128,624 | 3.56× |
| Grep | 66.106 | 39.182 | 2,781,933 | 4,693,468 | 1.69× |

## Library controls

These rates are decimal GB per CPU second. The [reference samples](results/json-references.csv)
include records per CPU second, byte counts, sums, digests and all three
trials. CPU 4 saw one-minute load averages of 5.21 to 8.26. The owned
column uses the original recs map decoder at `01ac4db5`, before the
additional commands landed. The Rust comparison uses
serde_json 1.0.157, simd-json 0.19.0 and sonic-rs 0.5.12. The C++ reader
uses simdjson 5.6.0. The [initial baseline](results/json-initial.csv)
records five in-memory trials before parser changes. The streamed runs
use the same corpus digests and remove the need for fixture files.

| Input | Owned Row | serde_json | simd-json | sonic-rs | simdjson |
| --- | ---: | ---: | ---: | ---: | ---: |
| flat | 0.156 | 0.139 | 0.242 | 0.263 | 0.716 |
| wide | 0.102 | 0.097 | 0.358 | 0.729 | 1.199 |
| deep | 0.131 | 0.104 | 0.184 | 0.496 | 0.857 |
| strings | 0.353 | 0.415 | 0.910 | 0.560 | 1.171 |
| numbers | 0.190 | 0.244 | 0.282 | 0.400 | 0.558 |
| long | 2.083 | 4.016 | 2.833 | 5.314 | 5.364 |
| log | 0.342 | 0.328 | 0.640 | 0.842 | 1.571 |
| mixed | 0.142 | 0.131 | 0.204 | 0.248 | 0.679 |
| unique | 0.186 | 0.156 | 0.288 | 0.332 | 0.841 |

## Reproduce the comparison

Use a full clone on Linux. The log fixture needs the parents of
`405f7d6d`. Run at the checkout root with Python 3.10+, Rust, GCC, G++
and curl. The four reference readers are benchmark dependencies only.
Select a CPU in the process affinity mask.

```sh
export CARGO_BUILD_JOBS=2
bash native/bench/parsers/control.sh .cache/json-before
bash native/bench/parsers/build.sh
python3 native/bench/json_stream.py --cpu 3 --bytes 5000000 --runs 1 --output smoke.csv
python3 native/bench/json_stream.py --cpu 3 --before .cache/json-before \
  --cases stream --runs 7 --output parse.csv
python3 native/bench/json_stream.py --cpu 4 --before .cache/json-before \
  --shapes nullable,optional,events,arrays,pairs,wide-events \
  --cases stream --runs 3 --output churn.csv
python3 native/bench/json_stream.py --cpu 4 --before .cache/json-before \
  --cases grep,xform,eval,collate,sort,tocsv --runs 3 --output cli.csv
python3 native/bench/json_stream.py --cpu 4 --parser .cache/json-before/parse \
  --cases owned,serde_json,simd-json,sonic-rs,simdjson --runs 3 --output references.csv
python3 native/bench/json_stream.py --cpu 3 --before .cache/json-before \
  --copies 10 --shapes mixed --cases stream,grep --runs 3 --output ten.csv
```

[control.sh](../../native/bench/parsers/control.sh) builds the integrated
CLI and parser from `627e3dd0981b7b2f3ae22d571b51cad6c82e8d12`. Both
versions use the same lockfile and process CPU timer. The script uses the
release profile for both and restores the current executables at the end.
The separate C++ and Rust references are optional. Omit `build.sh` and
the reference cases when comparing just the two native builds.

The [driver](../../native/bench/json_stream.py) reuses the command
lines from [run.py](../../native/bench/run.py). A producer feeds each
consumer through a pipe. It never writes the corpus to disk. Only the
consumer is pinned and charged. Use `--shapes flat,mixed,unique` to isolate
layout reuse, or `--cases stream,grep,xform,eval,collate,sort,tocsv` to
repeat just the native cases. Override `--recs` and `--parser` for saved
executables. Add `--before DIR` for alternating trials with a second pair
of executables named `DIR/recs` and `DIR/parse`. The digest covers one
copy. Sizes, row counts and sums include all copies.

The default sort trial runs a series of separate sorts on the same input,
splitting at a generator block boundary after 16 MB. It charges the sum
of all starts, sorts and writes. This bounds temporary storage on shared
machines. It does **not** measure a global merge. On machines with space
for external runs use `--sort-batch 0` to measure a single sort of the
whole stream. Other commands always use one process per trial.

## What the timing covers

* Each reader takes the same bytes in batches of 32 MB rounded up
  to the next record boundary and splits at LF before starting the clocks.
  It warms up on at most 128 lines. Each measured pass
  parses every object and looks up the top-level integer `value`.
  Both record count and integer sum must match the generator. There is
  no output conversion. Input GB include separators. The denominator
  is the median process CPU time in seconds. All individual CPU and wall
  samples are in the CSV, together with CPU number and one-minute system
  load at the start of each cell.
* The native `stream` control tries the borrowed parser and falls back to
  the general decoder, like single-expression grep. The `owned` control
  always builds the full recs Row. The four DOM controls use serde_json,
  simd-json, sonic-rs and C++ simdjson. simd-json reuses scratch space
  but pays for the mutable copy. simdjson reuses its parser and borrows
  the padded batch. The references have different number and duplicate
  key policies. Checksums exercise lookup. The tests below check behavioral parity.
* Command timings include startup, framing, computation, serialization,
  spills and writes to the null device. Linux wait4 supplies user plus
  system CPU. Each command must succeed and report only the Rust engine.
  Rayon uses one thread, pinned along with the main thread. The XS
  profile is explicit. For 10 GB one reader consumes all ten copies as a
  continuous stream. Producer contention and pipe waits affect wall time.
* Each copy ends at the first full record at or above one billion bytes.
  The flat case has four fields. Wide adds 128 keys. Deep nests 24
  object/array pairs. Strings contain literal multilingual text, emoji,
  quotes, backslashes and escaped controls. Numbers mix 120 integer,
  decimal and exponent tokens. Long has a string over 1 MiB. Log replays
  the 828 real commit and merge messages through the pinned revision,
  with hash, month, byte length, subject, timestamp, parents and optional
  body and merge fields. Mixed cycles four layouts. Unique varies a late
  field name on **every line**, including across block boundaries.

## Where the work went

* [The layout cache](../../native/src/flat/shape.rs) holds at most 32
  layouts per input worker. A layout has at most 512 value nodes, less
  than 64 levels of recursion, at most 16 KiB of structural bytes and a
  1 KiB limit per key. It owns the key table and the output permutation.
  A 64-entry table suggests an index from the first and last byte and
  length of a name. Every hit requires a full name comparison. Collisions
  use a linear scan for up to 12 keys and binary search for larger layouts.
  No value or input slice survives the current record. Each worker
  predicts the successor of the last layout, which also handles a cycle
  of different shapes. Siblings can reuse a validated prefix of this
  line only if the literal bytes before each scalar match exactly.
  Each slot stores the kind just scanned, so a nullable field changing
  from a string to null does not multiply the number of layouts.
  A scalar becoming a container still changes the layout.
* A successful match checks every byte, including delimiters, whitespace
  and the final suffix. Quoted names with escapes, duplicate names at any
  depth, unsupported escapes in a value, malformed input and limits all
  leave the speculative path. The original decoder handles them and
  retains control of diagnostics. After 33 consecutive misses the cache
  skips 8,191 records. A rolling budget also stops expensive replacement
  when occasional hits interrupt a long series of misses. Each new
  layout costs 16 units of a 512-unit budget. Each hit recovers one
  unit. Small compact records also pay one unit per additional sibling
  probe after the first two. An isolated unsupported record does not
  charge for a new layout.
* The [compact reader](../../native/src/flat.rs) keeps 16 fields on the
  stack and verifies duplicate names on every bit-set collision. This is
  the common path on the changing-key corpus. For wider objects it stores
  offsets in a vector and uses a bounded index with exact key comparisons.
  Exceeding 512 fields or 24 probes for one key sends the whole record to
  the ordinary decoder. It can also retain an untouched array or object
  after validating every token and checking canonical key order at each
  nested level. Reading a container as an operand still needs a Row.
* [String scanning](../../native/src/flat/scan.rs) checks runtime AVX2 or
  NEON support. A bounded eight-byte check can finish short ASCII
  strings even when many unrelated fields follow them. Only full words
  and vectors are loaded, without padding or alignment requirements.
  The AVX2 loop checks four vectors together for ordinary ASCII,
  prefetches within a sufficiently long slice and handles escape
  sequences crossing vector boundaries. A high byte requires a UTF-8
  check through the closing quote. Scalar code covers short fields,
  tails and CPUs without the relevant instructions. The compiler emitted
  the needed loads, byte shuffles, comparisons and masks from intrinsics.
* [Slots](../../native/src/flat/layout.rs) supply the same scalar reads to
  grep, xform, eval, sort and simple collate plans. An expression can
  return one field edit, including a change of type caused by reading
  a scalar. A second edit, an unresolved name, a nested path or an
  operation that needs a whole Row falls back before output or group
  updates. Group binding still runs on a complete first record. A
  projection fetches every required value before changing a bucket.
  Sort owns its key and encoded record. CSV can borrow unquoted integer
  tokens and turn validated JSON escapes into CSV escapes directly.
  It still quotes spaces, UTF-8, controls and delimiters and doubles a
  literal quote. A failed projection discards the entire partial line.
* Unchanged canonical JSON can be copied whole only after checking every
  descendant and numeric spelling. Other records are emitted in sorted
  key order. Unchanged strings with canonical escapes can be copied as
  tokens. The [short number formatter](../../native/src/value/short.rs)
  uses exact integer scaling and ties-to-even rounding for common
  binary64 exponents. Validated decimals of at most 15 significant digits
  within its range can be emitted by moving the point. Zero, precision
  limits and exceptional exponents retain the original conversion path.

## Reading chunks in parallel

Use one `flat::Cache::default()` per serial reader or parallel task.
`flat::Cache`, the borrowed JSON record and `flat::Flat` are `Send + Sync`.
There is no global prediction state. A task can start cold at any line
boundary or reuse its cache across chunks. The stream plan retains the
one-argument `chunk(data)` entry point. It starts a fresh cache for each
independent piece and returns owned bytes plus an optional input failure.
The parallel paths use Rayon's indexed, ordered collection. The serial
path calls `chunk_into` to keep a cache and recycle its output buffer.

* Feed `cache.parse(line, fast)` a complete public record without the
  trailing LF. On a hit, use `record.get(name)`, `record.eval(expr)` or
  `record.write(out, change)`. Copy retained results before the next
  call. The record borrows the line and the cache's offsets.
* A miss includes the first occurrence of a new layout. For public
  records try `flat::Flat::parse(line)` where appropriate, then
  `json::decode(line, fast)`. A missing scalar or unsupported operation
  also needs the owned decoder. Only the general path diagnoses a bad
  line. Private type tags belong to the original decoder.
* Bind fuzzy keys in input order before sharing a read-only expression.
  Keep the output prefix, offending line and thread-local operand error
  together in each chunk. Emit completed chunks in input order up to
  the first failure. Later chunks may have finished and must be dropped.
  The [stream reader](../../native/src/stream.rs) implements this rule.

## Shell pipelines and PR 125

The ordinary CLI uses public JSON on stdin and stdout. The companion
[recs-json-2x-handoff branch](https://github.com/benbernard/RecordStream/tree/recs-json-2x-handoff)
adds an opt-in Linux experiment on top of this parser. It takes the shell
paths from [PR 125](https://github.com/benbernard/RecordStream/pull/125)
at `13f269de`. It keeps the socket discovery, transfer cursor, frame
format and fallback to ordinary stdout from that experiment. There is
no change to PR 125's branch or to the default CLI transport. The
experiment also lets a terminal native `eval` or `sort` consume a frame.
Neither writes frames. Both resume on stdin if the previous stage sends
an oversized record through the original pipe. Snippet interpreters that
may read stdin, fast-language commands, TS mode and file arguments keep
their existing input paths.

In the companion build the frame decoder validates each row and lends
its slot buffer to the consumer until the next advance. It borrows
UTF-8 strings and stable nested values from the frame. Decimal values
cross the same 15-digit public boundary as on a JSON pipe. A writer can
reuse an output dictionary only after checking its names and order or
recognizing the same shared layout and inserted key. An edit can replace
a field, add one in sorted order, or require a full Row as a fallback.
The same `Layout`, `Record` and scalar operations serve JSON and frames.
A frame resets the dictionary, so each complete frame can start on
a different worker. Its immutable layouts use `Arc`. Each decoder owns
its slots. Compile-time `Send + Sync` assertions and concurrent read
tests cover both forms of input. Socket progress and output still
advance in order on the reader and writer threads.

Use a full clone on Linux. The following recipe saves both CLIs while
sharing a single release build directory. The extra rustc flag keeps
the last crate's build fingerprints distinct. The control and reference
setup above supplies `.cache/json-before`.

```sh
cp native/target/release/recs .cache/recs-json
mkdir -p .cache/handoff
git archive origin/recs-json-2x-handoff native src/snippets package.json docs/native \
  perl/tests/files/test-capture1.pcap | tar -xf - -C .cache/handoff
cargo rustc --locked --release --manifest-path .cache/handoff/native/Cargo.toml \
  --target-dir "$PWD/native/target" --bin recs -- --cfg json_handoff
cp native/target/release/recs .cache/recs-handoff
cargo build --locked --release --manifest-path native/Cargo.toml --bin recs
RECS_PREVIOUS="$PWD/.cache/json-before/recs" RECS_NATIVE="$PWD/.cache/recs-handoff" \
  python3 .cache/handoff/native/tests/handoff.py
python3 native/bench/json_pipelines.py --cpus 3,4 --runs 7 \
  --before .cache/json-before/recs --current .cache/recs-json \
  --handoff .cache/recs-handoff > pipelines.csv
```

The [driver](../../native/bench/json_pipelines.py) uses real shell pipes.
The mixed JSON pipeline runs grep, xform and collate. The CSV pipeline
runs fromcsv, xform, grep, collate, sort and totable. The input is
the original nominal 500,000-row fixture including its last full block.
It contains 503,808 rows, 127,318,530 JSON bytes or 41,649,399 CSV bytes.
Every stage must report the Rust engine and succeed. Final output
hashes must agree and the sender and receiver traces must pair.
The [raw samples](results/json-pipelines.csv) also report switches back
to ordinary JSON after negotiation. Each measurement sums CPU seconds
across all processes, including the final sort and table. Since waits
can overlap, the CSV reports elapsed time separately.

All stages ran on CPUs 3 and 4 with one Rayon thread per process.
The table gives median total CPU across seven trials of each mode at
one-minute load 6.59 to 8.06. Each savings column uses the original
native CLI as its denominator. The last column counts paired socket
connections per trial with `RECS_PIPE_HANDOFF=1`.

| Pipeline | Original CPU s | JSON CPU s | JSON saved | Socket CPU s | Socket saved | Socket edges |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| mixed | 3.899 | 1.216 | 68.8% | 1.822 | 53.3% | 2 |
| csv | 2.059 | 0.901 | 56.2% | 0.986 | 52.1% | 3 |

All 35 expected connections negotiated, with no switches back to JSON.
Each pipeline produced the same hash in all 21 runs. The companion
passed all 76 unit tests including the external JSON cases, plus its
shell integration suite. That suite exercises oversized rows, early
exits and the terminal consumers.

Both modes saved over half of the original CPU on both pipelines.
Ordinary JSON used less CPU than the socket on both inputs. For example,
mixed xform alone went from 1.461 CPU seconds to 0.423 with JSON and
0.683 with frames, taking medians per stage. CSV collate did benefit
from frames (0.183 versus 0.198), but fromcsv (0.155 versus 0.101)
outweighed that gain. The socket still needs to encode, validate and
forward every slot between processes. Keep the public JSON pipe as the
default.

## Instruction counts

Build both examples with the libc clock path for Valgrind. Use Callgrind
on Linux with libc debug symbols. The script counts guest instructions
only inside `parse::driver::measure` and its callees. It excludes input,
line splitting, warmup and timing calls. Each 2 MB sample ends at a
complete record. The counts distinguish CPU work from time lost to
scheduling, though they cannot measure memory latency or replace a
native timing run.

```sh
CALLGRIND=1 bash native/bench/parsers/control.sh .cache/json-before
cargo build --locked --release --manifest-path native/Cargo.toml \
  --features rustix/use-libc --example parse
cp native/target/release/examples/parse .cache/parse-ir
python3 native/bench/json_instructions.py --cpu 3 --runs 3 \
  --before .cache/json-before/parse-ir --current .cache/parse-ir \
  --keep .cache/profiles > instructions.csv
callgrind_annotate --auto=no .cache/profiles/unique-current
cargo build --locked --release --manifest-path native/Cargo.toml --bin recs --example parse
```

On enterprise, hardware performance counters were restricted
(`perf_event_paranoid=4`). Callgrind 3.26.0 produced identical counts
for each of the three repetitions of every cell. The [samples](results/json-instructions.csv)
include the actual input sizes. The long-line sample spans only two
records, with a warm layout.

| Input | Instructions/row before | After | Reduction factor |
| --- | ---: | ---: | ---: |
| flat | 2,522 | 704 | 3.58× |
| wide | 229,193 | 16,147 | 14.19× |
| deep | 76,193 | 5,886 | 12.94× |
| strings | 60,268 | 10,474 | 5.75× |
| numbers | 65,937 | 16,141 | 4.09× |
| long | 690,536 | 336,544 | 2.05× |
| log | 12,175 | 1,634 | 7.45× |
| mixed | 2,548 | 696 | 3.66× |
| unique | 3,182 | 1,218 | 2.61× |

On long lines, 99.8% of the remaining instructions were in the AVX2
string loop. String-heavy input spent 77.7% there and 15.9% validating
UTF-8. In the real log the scanner used 32.5% and trying alternate
layouts used 8.1%. The compiler inlined matching literals, scanning
numbers and the name hint into the record visitor. That visitor used
86.4% on flat rows, 83.3% on mixed, 85.5% on unique and 98.7% on numbers.
Converting the requested value to a number used a further 4.1% on flat
and 4.2% on mixed. These shares count instructions. They do not measure
the cost of a cache miss.

## Correctness checks

The integrated run passed all 1,106 main cases and 67 driver cases.
Of those 1,173 cases, 1,147 stayed in Rust and 26 invoked an explicit
snippet interpreter. The earlier run before command integration passed
1,073 main and 66 driver cases, including the original 1,113 checks
without snippets. The integrated PP fuzz group passed 1,624 cases.
All these comparisons matched the prior native output, diagnostics and
exit status under the existing exceptions for live processes and reference
addresses. The 12 documented arithmetic differences against the other
implementations remain. There are no new intentional differences from Perl.

The release CLI also passed 65 unit tests, 46 pipe and FIFO checks,
3,014 exact moment comparisons and the PP and Cpanel XS literal checks
(80 rows in both orders and 552 nested records each). The CSV subset
passed another 44 main and 54 fuzz cases under Cpanel XS. The dedicated
tojsonl, dedup, session, validate and asofjoin suites also passed.

Run at the checkout root after building both native binaries. For
`diff.py` also build the TypeScript CLI and install the reference
dependencies described in the [native guide](README.md). Its optional
`--native-before` runs the saved executable in a second isolated bin
directory. It compares complete native stderr and exit status in addition
to output, with the suite's existing address and live-process exceptions.
The usual Perl, TypeScript and mathematical checks run as well.

```sh
cargo test --release --locked --manifest-path native/Cargo.toml
python3 native/tests/json_stream.py --before .cache/json-before/recs --rows 8192 --mutations 512
python3 native/tests/json_stream.py --before .cache/json-before/recs --benchmark-corpora
python3 native/diff.py --jobs 1 --native-before .cache/json-before/recs
python3 native/diff.py --jobs 1 --native-before .cache/json-before/recs --group fuzz
python3 native/diff.py --jobs 1 --native-before .cache/json-before/recs --group drivers
```

The first streaming test compared 8,192 generated records with Python
`json` and ran 1,873 command checks against the original CLI. It includes
late invalid bytes, truncated records, changed scalar types, repeated
names, numbers beyond machine precision, BOM, CRLF, embedded NULs and a
final unterminated record. Two file chunks can fail in different ways.
Only the earlier failure and its output prefix appear. The file and pipe
readers must agree. A separate sort test recycles one input buffer and
forces two rounds of external merging with tiny records.

The second streaming test checks the exact command lines and generators
used for the timed runs. Each sample ends on the first complete record
at or above 2.5 MB. It compares all output bytes, full diagnostics and
exit status for one and two threads with the old single-thread CLI.
All 324 combinations of nine inputs, six commands, three decoding
profiles and two thread counts passed.

For [JSONTestSuite](https://github.com/nst/JSONTestSuite/tree/1ef36fa01286573e846ac449e8683f8833c5b26a/test_parsing)
use the pinned `test_parsing` directory. Each value is wrapped in a
one-field record. The test checks all 95 required accepts and 188
required rejects under the selected duplicate-name policy. Two legal
duplicate names are rejected by Cpanel XS and accepted by PP and JSONXS.
For the 35 implementation-defined cases, compare any speculative result
against the native decoder. All 318 cases passed with each of PP, XS and
JSONXS and again with PP and the portable scanner forced. The external
fixture test is ignored in a normal Cargo invocation.

```sh
export RECS_JSON_TEST_SUITE=/path/to/JSONTestSuite/test_parsing
for backend in PP XS JSONXS; do
  RECS_JSON_BACKEND=$backend cargo test --locked --release --manifest-path native/Cargo.toml \
    --example parse -- --include-ignored
done
RECS_JSON_BACKEND=PP cargo test --locked --release --manifest-path native/Cargo.toml \
  --features scalar-json --example parse -- --include-ignored
```

To run the isolated scanner with AddressSanitizer, use a Rust toolchain
supporting `-Zsanitizer=address` and the matching release build of
`simdutf8`. The two tests compare scalar and dispatched results for all
byte values, offsets, truncated escapes, vector boundaries and tails.
Both passed under AddressSanitizer on Linux x86-64. The scanner tests
also compiled to Mach-O objects for Apple Silicon and Intel Macs with
default and forced scalar code generation. Those cross-compilation
checks covered the scanner alone. They did not link or run the macOS CLI.

```sh
printf '#[path="%s/native/src/flat/scan.rs"] mod scan;\n' "$PWD" > .cache/sanitize.rs
rustc --edition 2021 --test -O -Zsanitizer=address \
  --extern simdutf8="$(find native/target/release -name 'libsimdutf8-*.rlib' | head -1)" \
  .cache/sanitize.rs -o .cache/scan-asan
.cache/scan-asan
```

## Experiments that changed the design

The [pilot samples](results/json-pilots.csv) include regressions. Ratios
are median CPU seconds for the control divided by those for the trial.
`original` means the native code at `01ac4db5` and `integrated` means the
merged command set at `32569b2a`. Comparisons to a previous
prototype are marked separately. `pre-word` is the first candidate
to cross 2× on every 1 GB stream, before checking the first
word of a string and extending the collate projection to compact rows.
`pre-index` includes both changes. `index-pre-landing` includes the name
table and CSV changes, still on `01ac4db5`. These experiments used
different input lengths and shared-machine loads. The full runs on the
integrated CLI are the primary results.

| Trial | What the measurements showed | Decision |
|---|---|---|
| Learned layouts, 30 MB | Flat 2.50×, wide 17.61× and deep 14.62×. Strings reached 1.70×. Long fell to 0.94× and unique to 0.83×. | Keep layout prediction, bound failed learning and improve the scanner and compact fallback. |
| Compact fields | Byte offsets on the stack and exact duplicate checks brought unique to 2.10× at 30 MB. One 1 GB run still gave 1.97×. | Add a short ASCII name table and a separate narrow integer scan. The next 1 GB unique run reached 2.43×. |
| AVX2 and prefetch | Checking a group of four vectors reached 1.80× on long lines. Prefetching 2 KiB ahead after an uninterrupted group reached 2.10×. | Retain the bounded prefetch for large ASCII spans. |
| Prefetch sweep | A separate AVX2 scan of a 32 MiB stream tested 41 combinations of group width, cache hint, stride and lookahead in shuffled order, 51 samples each. The 128-byte loop measured 21.05 GB/s with 2 KiB lookahead, 21.31 at 3 KiB and 18.28 without prefetch. The best 256-byte loop reached 21.52. | Keep 128-byte groups. The 2.3% difference was smaller than the interquartile spread and wider groups inspect more unrelated bytes for short strings. |
| Short prefixes | Against the previous prototype, masked eight-byte comparisons gained 29% on flat, 24% on deep and 18% on mixed at 60 MB. Unique fell 6%. | Check the 1 GB worst case separately. It still measured 2.39× over the original. |
| Numeric output | Early number-heavy xform reached only 1.02× and sort 0.95× at 20 MB. Exact scaled rounding brought those to 2.83× and 2.56×. | Keep the exact fallback. Direct short-decimal output later gained a further 2.24× and 2.17× against the pre-decimal prototype at 30 MB. |
| CSV and serial buffers | CSV initially measured 0.96× for strings and 0.95× for unique. Borrowing fields and copying runs between escapes reached 1.29× and 2.53×. Reuse and skipping the second LF scan improved all six long-line commands at 250 MB. | Reuse serial output capacity up to 4 MiB. |
| Rejected scanner variants | Against the previous candidate, aligning loads by rechecking up to 63 bytes measured 0.99× on long and 0.86× on flat. A cheaper approximate byte filter measured 1.01× and 0.85×. | Keep exact event masks and unaligned loads. |
| Digit and string scans | Against the previous candidate at 40 MB, testing eight digits at once slowed numbers to 0.84×. Checking short strings eight bytes at a time helped flat at 80 MB but slowed unique to 0.96×. | Keep scalar digits. Checking just the first word before vector dispatch at 120 MB measured 1.19× on flat, 1.08× on mixed, 1.06× on unique and 0.95× on long. Repeat all full measurements with that change. |
| Compact collate | Letting a never-repeating compact object supply group and aggregate fields directly measured 2.37× on unique against the previous build at 60 MB. Flat measured 1.02× and mixed 1.07×. | Retain the projection. Validate all operands before the first bucket update. |
| Wider prefixes | Two overlapping word compares for 9–16 bytes improved wide by 11% but slowed long by 9% at 120 MB. Combining those compares with the name table gained 33% on wide and lost 10% on deep. | Keep the name table alone. It improved flat by 5%, wide by 11%, deep by 5%, numbers by 7% and mixed by 4%. |
| Direct CSV | Translating JSON escapes directly at 100 MB gained 2.48× on long and 1.62× on strings against `pre-index`. Wide, deep and numbers fell to 0.91×, 0.93× and 0.85×. | Combine direct escapes with the name table and unquoted scalar reads. All nine CSV rates then improved by 1.09–2.52× against the same prototype. |
| Full pre-integration repeat | `pre-index` gained 1.07–12.79× on the 54 command cases. The final prototype on that base parsed the nine streams 2.04–18.17× faster. Long measured 2.28× at 3 GB. | Repeat all native timings after integration with the 12 new commands and Explorer. |
| Shell pipelines | Eight layouts increased CPU by 17.9% on the mixed pipeline. Sharing validated prefixes among 32 siblings saved 49.3%. After faster numeric output the savings were 62.8% on mixed and 29.1% on CSV. | Share the interpreter's scalar conversion rules so a numeric string need not force a map allocation. |
| Frame decoder | Borrowed frame strings and nested payloads saved 48.4% on mixed and 37.4% on CSV. Reusing verified dictionary order and decimal widths saved 52.4% and 49.5%. | Test lending the slot buffer between rows and emitting the final public JSON from the same record view. |
| Slot buffer | On one CPU, reusing the slot buffer saved 53.4% on mixed and 55.9% on CSV against the integrated CLI. | Keep the reusable slots. Share the immutable layout through `Arc` for independent frame readers and repeat with two CPUs. |
