# Streaming JSON records in native recs

The native reader checks each whole JSON object before an operator can
use it. When a layout recurs, it compares the exact bytes between scalar
values, including the keys, then records each value's current type and
byte range. Grep, xform, eval, collate, sort and tocsv can use those
ranges directly. An unfamiliar layout first gets a bounded scan for
simple records. The general decoder handles everything else, including
diagnostics. Existing commands need no new option.

On enterprise, parsing and reading one integer ran **2.03× to 21.56×
faster** across 20 one-gigabyte inputs. All 120 command/input
combinations used less CPU at the median. The median speedup across them
was **3.12×**. Ordinary shell pipelines saved **70.4%** of CPU on mixed
JSON and **55.5%** on CSV. The optional Linux transport saved 57.4% and
52.3% respectively.

[Reproduce the runs](#reproduce-the-comparison) ·
[Use the parser from a worker](#reading-chunks-in-parallel) ·
[Check the second machine](#independent-rerun-on-daro) ·
[See the tests](#correctness-checks) ·
[Compare prototypes](#experiments-that-changed-the-design)

## Measurement environment

The control uses master at `010e83abbba7c608435f0a09c1bf4bc4b1d141a2`.
It includes the native port from PR 111, the command corrections from
PR 129 and the ordered thread pool from PR 127. The first commit on
this branch, `8bbe21be`, adds the benchmark before any parser change.
I rebuilt both versions and repeated the parser, CLI and pipeline
measurements after the merges. The library comparisons and development
experiments retain their earlier results and name their controls.

Enterprise ran Ubuntu 26.04.1 LTS and Linux 7.0.0-48 on a shared Intel
Core i5-9500 with six physical cores, AVX2, 9 MiB L3 and 30 GiB memory.
The CPU governor was powersave. Builds used Rust 1.101.0, GCC 15.2,
Python 3.14.4 and the locked release profile. The paired native runs
alternated the order of the two executables. Only the consumer was
pinned. The process CPU clock excludes time waiting to be scheduled.
Cache, memory bandwidth, frequency and kernel costs can still vary
under load. All reported throughputs use decimal GB or records per
process CPU second. The CSV files also include elapsed times.

## Native parse throughput

The comparison uses the previous streaming dispatch, including its
borrowed compact-object path, followed by the same integer lookup in both
builds. Each cell is one gigabyte, seven trials per build on CPU 3.
Each speedup divides the median CPU time before the change by the
median CPU time after it, before rounding. The two medians may come
from different trials. I also report how often an individual pair
fell below the target. The
[raw samples](results/json-parse.csv) include the per-trial CPU and wall
times. One-minute load at the start of each series ranged from
3.69 to 8.63 on this six-core machine.

| Input | GB/s before | GB/s after | Rows/s before | Rows/s after | Speedup |
| --- | ---: | ---: | ---: | ---: | ---: |
| flat | 0.272 | 0.982 | 4,862,552 | 17,556,908 | 3.61× |
| wide | 0.098 | 2.106 | 46,346 | 999,378 | 21.56× |
| deep | 0.124 | 1.653 | 133,035 | 1,777,088 | 13.36× |
| strings | 0.327 | 1.797 | 161,572 | 887,397 | 5.49× |
| numbers | 0.177 | 0.828 | 181,770 | 848,151 | 4.67× |
| long | 9.618 | 19.518 | 9,172 | 18,613 | 2.03× |
| log | 0.247 | 1.955 | 821,276 | 6,506,557 | 7.92× |
| mixed | 0.249 | 0.978 | 4,578,150 | 17,980,925 | 3.93× |
| unique | 0.289 | 0.623 | 3,806,351 | 8,208,258 | 2.16× |

Across these nine inputs, the median throughput ratios ranged from 2.03×
to 21.56×. The smallest was on long lines. 3 of 63 pairs fell below 2×. A
new key on every line prevented layout reuse on the unique input, which
measured 2.16× to 2.23× across the seven pairs. Results for the long
ASCII field varied from 1.809× to 2.160×.

A [longer repeat](results/json-long.csv) with `--shapes long --cases
stream --copies 3 --runs 9` measured 6.85 and 14.30 GB/s, or 2.09× at
load 8.02. Individual ratios ranged from 1.94× to 2.13×. 1 of 9 pairs
fell below 2×. Each trial processed 3,001,147,578 bytes and checked 2,862
rows. Each 32 MB batch exceeds the last-level cache. Other users of
memory bandwidth can affect this result.

Because the initial long-line result was close to 2×, I repeated the 1 GB
test [31 times per build](results/json-long-repeat.csv) at load 4.45. The
two medians were 8.65 and 18.16 GB/s, a ratio of 2.099×. The median of
the individual ratios was 2.099×. 6 of 31 pairs fell below 2×. The table
above retains the original seven pairs.

## Irregular layouts found in review

A stream can be harder to predict than a four-layout cycle even if it
repeats keys much more often than the unique input. For example, a key
drawn randomly from 64 names can occasionally hit a 32-entry cache.
Originally a single hit reset the miss count, so the parser kept
checking siblings and learning layouts while also paying to decode
most records. A second review found that escaped text and decimals on
these streams could add a failed compact scan to every CSV conversion.

The [50 MB pilots](results/json-pilots.csv) used three trials per build.
The first ratio uses the initial review prototype on PR 111. The
second adds the bounded learning budget. A dash marks inputs
added after those experiments. The last three columns cover [three
alternating 1 GB pairs](results/json-churn.csv) on CPU 3. One-minute
load ranged from 5.71 to 7.33. The final ratios ranged from 2.21× to 6.96×. All 33 pairs reached 2×.

| Input | First trial (50 MB) | Backoff (50 MB) | Before GB/s | After GB/s | Final (1 GB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| nullable | 0.26× | 1.74× | 0.237 | 0.951 | 4.01× |
| optional | 0.31× | 2.14× | 0.255 | 0.570 | 2.23× |
| events | 0.35× | 2.01× | 0.261 | 0.654 | 2.51× |
| arrays | 0.44× | 1.11× | 0.104 | 0.634 | 6.07× |
| pairs | 0.30× | 2.36× | 0.301 | 0.666 | 2.21× |
| wide-events | 0.78× | 7.06× | 0.066 | 0.458 | 6.96× |
| decimals | — | — | 0.102 | 0.584 | 5.70× |
| spaced | — | — | 0.148 | 0.499 | 3.37× |
| escaped-events | — | — | 0.087 | 0.526 | 6.07× |
| rare | — | — | 0.100 | 0.558 | 5.58× |
| cycle33 | — | — | 0.095 | 0.525 | 5.50× |

* **Nullable** varies seven fields independently between null and an
  integer. All 128 combinations can share one layout. **Optional**
  independently omits six keys, giving 64 combinations.
* **Events** picks one of 64 sets of six keys. **Wide-events** keeps 84
  fields and draws the final name from 64 possibilities. **Pairs**
  repeats each of 128 layouts twice before moving on.
* **Arrays** chooses the lengths of two lists independently from 0 to 10.
  The 121 combinations exercise validation of nested tokens. The
  projected fields are outside the lists.
* **Decimals** adds a decimal amount to the optional-field input.
  **Spaced** uses the same optional keys with spaces after separators.
  **Escaped-events** combines one of 64 key names with an escaped LF in
  the projected text.
* **Rare** has a decimal amount and a 20% chance of a key from 5,000
  possibilities. **Cycle33** combines a decimal with a 33-layout cycle,
  one more than the cache can hold.

The generator uses seed 298 for the random choices and repeats a
block of 16,384 records (1,024 for wide-events). The nine original
inputs remain the defaults.

## End-to-end commands

The table gives the original CPU seconds divided by the current CPU
seconds. Each build processed 1 GB three times per cell on CPU 4.
One-minute load ranged from 3.54 to 12.31. 54 of 54 medians improved,
with speedups from 1.04× to 15.41× and a median of 3.96×. The candidate
used less CPU in 162 of 162 individual pairs. The [raw command
samples](results/json-cli.csv) include absolute CPU seconds, GB/s,
records/s, elapsed time and the number of processes started.

| Input | grep | xform | eval | collate | sort | tocsv |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| flat | 1.86× | 1.55× | 1.75× | 3.06× | 1.41× | 4.12× |
| wide | 11.51× | 9.01× | 15.41× | 12.92× | 6.42× | 15.31× |
| deep | 6.81× | 5.33× | 9.17× | 9.82× | 4.05× | 10.01× |
| strings | 4.62× | 4.99× | 4.10× | 4.18× | 3.12× | 2.22× |
| numbers | 6.71× | 7.24× | 4.11× | 3.81× | 6.00× | 4.20× |
| long | 1.16× | 1.24× | 1.17× | 2.79× | 1.04× | 5.35× |
| log | 4.51× | 3.88× | 4.03× | 4.03× | 3.06× | 3.70× |
| mixed | 1.98× | 1.61× | 1.75× | 3.24× | 1.41× | 4.15× |
| unique | 1.42× | 1.27× | 1.46× | 2.78× | 1.18× | 2.71× |

The commands use the existing [benchmark arguments](../../native/bench/run.py).
Grep tests whether `value` exceeds 49. Xform adds one and stores the
result as `adjusted`. Eval doubles the value. Collate groups by team and
computes count, sum and maximum. Sort uses the numeric value key. Tocsv
writes id, team, value and text. To bound temporary storage, each sort
trial runs 58–63 independent sorts of about 16 MB each. This includes
all process starts and output but excludes a global merge. The other
commands each process a continuous stream.

On the eleven [irregular inputs](results/json-churn-cli.csv), load ranged
from 2.03 to 28.71. 66 of 66 medians improved, with speedups from 1.17×
to 6.21× and a median of 2.99×. The candidate used less CPU in 198 of 198
individual pairs. The smallest gain for tocsv was 2.74× on pairs.

| Input | grep | xform | eval | collate | sort | tocsv |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| nullable | 2.34× | 1.99× | 2.23× | 4.03× | 1.67× | 5.32× |
| optional | 1.45× | 1.30× | 1.56× | 3.26× | 1.17× | 3.47× |
| events | 1.64× | 1.51× | 1.84× | 4.23× | 1.27× | 3.94× |
| arrays | 4.11× | 3.56× | 3.70× | 3.80× | 3.21× | 3.76× |
| pairs | 1.42× | 1.27× | 1.48× | 2.82× | 1.17× | 2.74× |
| wide-events | 3.79× | 3.04× | 5.90× | 6.05× | 2.81× | 6.21× |
| decimals | 3.68× | 3.35× | 3.39× | 3.49× | 2.89× | 3.53× |
| spaced | 2.42× | 2.16× | 2.31× | 2.89× | 2.03× | 2.75× |
| escaped-events | 3.50× | 2.96× | 3.07× | 3.40× | 2.48× | 3.33× |
| rare | 3.75× | 3.58× | 3.00× | 2.96× | 2.93× | 2.98× |
| cycle33 | 3.70× | 3.45× | 3.12× | 3.00× | 2.85× | 2.93× |

### Two threads per command

I repeated all six commands on CPUs 2 and 3 with `-j 2` on both
executables. These [measurements](results/json-parallel-cli.csv) compare
the two builds at the same thread count. They include the CPU time of
all workers and the coordinator. This shorter run used 30 MB and three
pairs per cell, with the same sort batch size as above. One-minute load
ranged from 4.39 to 6.32.

120 of 120 medians improved, with speedups from 1.01× to 12.35× and a
median of 3.04×. The candidate used less CPU in 359 of 360 individual
pairs.

| Input | grep | xform | eval | collate | sort | tocsv |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| flat | 1.79× | 1.52× | 1.68× | 3.06× | 1.35× | 3.64× |
| wide | 9.85× | 7.96× | 12.13× | 11.49× | 5.70× | 12.35× |
| deep | 6.17× | 4.85× | 7.97× | 8.75× | 3.93× | 8.30× |
| strings | 3.74× | 3.98× | 3.41× | 3.48× | 2.81× | 2.08× |
| numbers | 6.18× | 6.78× | 3.61× | 3.64× | 5.82× | 3.65× |
| long | 1.01× | 1.02× | 1.10× | 2.04× | 1.04× | 3.60× |
| log | 3.97× | 3.50× | 3.62× | 3.64× | 2.50× | 3.16× |
| mixed | 1.81× | 1.60× | 1.71× | 3.09× | 1.45× | 3.83× |
| unique | 1.38× | 1.24× | 1.46× | 2.64× | 1.21× | 2.64× |
| nullable | 2.25× | 1.94× | 2.12× | 4.41× | 1.65× | 4.74× |
| optional | 1.41× | 1.26× | 1.52× | 3.23× | 1.25× | 3.14× |
| events | 1.58× | 1.38× | 1.72× | 4.04× | 1.31× | 3.86× |
| arrays | 3.75× | 3.34× | 3.52× | 3.88× | 2.72× | 3.36× |
| pairs | 1.39× | 1.24× | 1.43× | 2.79× | 1.20× | 2.61× |
| wide-events | 4.06× | 3.12× | 6.09× | 5.75× | 2.94× | 5.71× |
| decimals | 3.55× | 3.14× | 3.22× | 3.34× | 2.64× | 3.29× |
| spaced | 2.33× | 2.04× | 2.27× | 2.83× | 1.86× | 2.74× |
| escaped-events | 3.30× | 2.86× | 3.02× | 3.25× | 2.27× | 3.27× |
| rare | 3.81× | 3.53× | 2.90× | 2.87× | 2.74× | 2.84× |
| cycle33 | 3.48× | 3.28× | 2.91× | 2.88× | 2.60× | 2.81× |

The only slower individual pair in the short run was on long lines. Eval
took 20.77 ms against 20.32 ms in the control. The smallest median gain
was 1.01× for grep. I checked all six commands on that input with [seven
more pairs at 1 GB](results/json-long-workers.csv) per command, using the
same two cores and 16 MB sort batches. Load ranged from 3.57 to 4.37. 6
of 6 medians improved, with speedups from 1.03× to 4.55× and a median of
1.14×. The candidate used less CPU in 41 of 42 individual pairs. The one
exception was a sort pair at 1.342 CPU seconds against 1.305 for the
control.

| Command at 1 GB | Original CPU s | New CPU s | Speedup | Faster pairs |
| --- | ---: | ---: | ---: | ---: |
| grep | 0.4223 | 0.3811 | 1.108× | 7/7 |
| xform | 0.4405 | 0.3903 | 1.129× | 7/7 |
| eval | 0.3887 | 0.3386 | 1.148× | 7/7 |
| collate | 0.9475 | 0.3560 | 2.661× | 7/7 |
| sort | 1.3162 | 1.2799 | 1.028× | 6/7 |
| tocsv | 2.1503 | 0.4722 | 4.554× | 7/7 |

## Ten gigabytes in one pipe

One process consumed ten copies of the mixed stream, totaling
10,000,000,400 bytes and 183,901,480 rows per trial. The [three
alternating pairs](results/json-ten.csv) ran on CPU 3 with one-minute
load 9.39 for parsing and 5.77 for grep. The parser verified the sum of
the selected values, 9,102,404,540. Grep read the same input and wrote
selected records to the null device.

| Test | CPU s before | CPU s after | Rows/s before | Rows/s after | Speedup |
| --- | ---: | ---: | ---: | ---: | ---: |
| Parse and lookup | 41.206 | 10.807 | 4,462,978 | 17,016,755 | 3.81× |
| Grep | 66.172 | 35.419 | 2,779,127 | 5,192,169 | 1.87× |

## Library controls

These rates are decimal GB per CPU second. The [reference samples](results/json-references.csv)
include records per CPU second, byte counts, sums, digests and all three
trials. CPU 4 saw one-minute load averages of 5.21 to 8.26. The owned
column uses the original recs map decoder at `01ac4db5`, before the
additional commands landed. The reproduction script uses the master
control for both tables. The owned decoder used by the timed lookup
is unchanged. The Rust comparison uses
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

The same five readers processed the [eleven additional
inputs](results/json-churn-references.csv) three times each on CPU 3 at
load 4.59 to 7.84. These runs use the integrated `627e3dd0` CLI's owned
decoder. Each 1 GB input digest matches the corresponding parser test.

| Input | Owned Row | serde_json | simd-json | sonic-rs | simdjson |
| --- | ---: | ---: | ---: | ---: | ---: |
| nullable | 0.138 | 0.118 | 0.251 | 0.386 | 0.598 |
| optional | 0.131 | 0.117 | 0.205 | 0.324 | 0.685 |
| events | 0.143 | 0.117 | 0.300 | 0.486 | 0.859 |
| arrays | 0.131 | 0.120 | 0.201 | 0.331 | 0.589 |
| pairs | 0.192 | 0.158 | 0.286 | 0.332 | 0.831 |
| wide-events | 0.072 | 0.069 | 0.235 | 0.632 | 0.776 |
| decimals | 0.143 | 0.128 | 0.242 | 0.334 | 0.648 |
| spaced | 0.151 | 0.141 | 0.256 | 0.351 | 0.783 |
| escaped-events | 0.118 | 0.123 | 0.239 | 0.273 | 0.682 |
| rare | 0.163 | 0.144 | 0.254 | 0.309 | 0.698 |
| cycle33 | 0.158 | 0.138 | 0.261 | 0.320 | 0.724 |

## Reproduce the comparison

Use a full clone on Linux. The log fixture needs the parents of
`405f7d6d`. Run at the checkout root with Python 3.10+, Rust, GCC, G++
and curl. The four reference readers are benchmark dependencies only.
Select CPUs in the process affinity mask. Run the recipes in the
same shell so the later commands can use the list in `$extra`.

```sh
export CARGO_BUILD_JOBS=2
extra=nullable,optional,events,arrays,pairs,wide-events,decimals,spaced,escaped-events,rare,cycle33
bash native/bench/parsers/control.sh .cache/json-before
bash native/bench/parsers/build.sh
python3 native/bench/json_stream.py --cpu 3 --bytes 5000000 --runs 1 --output smoke.csv
python3 native/bench/json_stream.py --cpu 3 --before .cache/json-before \
  --cases stream --runs 7 --output parse.csv
python3 native/bench/json_stream.py --cpu 3 --before .cache/json-before \
  --shapes long --cases stream --copies 3 --runs 9 --output long.csv
python3 native/bench/json_stream.py --cpu 3 --before .cache/json-before \
  --shapes long --cases stream --runs 31 --output long-repeat.csv
python3 native/bench/json_stream.py --cpu 3 --before .cache/json-before \
  --shapes "$extra" --cases stream --runs 3 --output churn.csv
python3 native/bench/json_stream.py --cpu 4 --before .cache/json-before \
  --cases grep,xform,eval,collate,sort,tocsv --runs 3 --output cli.csv
python3 native/bench/json_stream.py --cpu 4 --before .cache/json-before \
  --shapes "$extra" --cases grep,xform,eval,collate,sort,tocsv --runs 3 --output churn-cli.csv
python3 native/bench/json_stream.py --cpu 2,3 --before .cache/json-before \
  --shapes "flat,wide,deep,strings,numbers,long,log,mixed,unique,$extra" \
  --cases grep,xform,eval,collate,sort,tocsv --bytes 30000000 --runs 3 \
  --output parallel-cli.csv
python3 native/bench/json_stream.py --cpu 2,3 --before .cache/json-before \
  --shapes long --cases grep,xform,eval,collate,sort,tocsv --runs 7 --output long-workers.csv
python3 native/bench/json_stream.py --cpu 4 --parser .cache/json-before/parse \
  --cases owned,serde_json,simd-json,sonic-rs,simdjson --runs 3 --output references.csv
python3 native/bench/json_stream.py --cpu 3 --parser .cache/json-before/parse \
  --shapes "$extra" --cases owned,serde_json,simd-json,sonic-rs,simdjson \
  --runs 3 --output churn-references.csv
python3 native/bench/json_stream.py --cpu 3 --before .cache/json-before \
  --copies 10 --shapes mixed --cases stream,grep --runs 3 --output ten.csv
```

[control.sh](../../native/bench/parsers/control.sh) builds the integrated
CLI and parser from `010e83abbba7c608435f0a09c1bf4bc4b1d141a2`. Both
versions use the same lockfile and process CPU timer. The script uses the
release profile for both and restores the current executables at the end.
It enables `rustix/time` only for the `parse` example. A development
dependency on that clock also enabled it on the CLI during integration
tests. On the first Linux ARM64 CI run, Cargo relinked the CLI on the
Ubuntu 24.04 runner and the result required glibc 2.39. Both Linux jobs
now check that the original Ubuntu 22.04 executable keeps its SHA-256
digest through testing and still runs with glibc 2.35 before packaging.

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
machines and excludes a global merge. On machines with space
for external runs use `--sort-batch 0` to measure a single sort of the
whole stream. Other commands always use one process per trial.

<details>
<summary>Release binaries used on both hosts</summary>

Both hosts used copies of the same Linux x86-64 binaries. The parser
and CLI came from `5bb1b93e`. The timed companion had Git tree ID
`7e5a44df61167c48b9334eddb1741ad0f049b89f` under `native`. Isolating
the benchmark clock changed only its Cargo manifest and control script
in that directory. The updated tree ID is `95995b16a4ea0aa8ff7c19b38ad2046f052be0d7`.
Check it with `git rev-parse origin/recs-json-2x-handoff:native` after
fetching both branches. After the clock change I checked all five
executables against the timed copies on enterprise. Each was byte
identical. Other build paths, toolchains or embedded version strings
can change the digest.

| Executable | SHA-256 |
| --- | --- |
| Original CLI | `dbf6412b1b0cba1eb8463f9c1b95d8ad8d49b97d9ed5a80fc6ed6139c0177c2f` |
| Original parser | `238c987da56a79efcfe9d0ccedf46f0271914c9cc36035c1563bb8acedc08793` |
| Current CLI | `f08cf3a7392b98d1aa717950cc1501de21d57cc8d3a44fa2cddffb96fb1ee2ee` |
| Current parser | `f7f9af130b397fa7b2da939c91a7be515df6617ff195526399dfb2682105bd12` |
| Companion CLI | `86116c93a63670dc5f95bb84fa8d9ec5477822c33f3027bebc86907f55f5a667` |

</details>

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
  key policies. Checksums exercise lookup. The tests below check
  behavioral parity.
* Command timings include startup, framing, computation, serialization,
  spills and writes to the null device. Linux wait4 supplies user plus
  system CPU. Each command must succeed and report only the Rust engine.
  The single-thread trials set `RECS_THREADS=1`. The XS profile is explicit.
  For 10 GB one reader consumes all ten copies as a continuous
  stream. Producer contention and pipe waits affect wall time.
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
  of different shapes. Alternative layouts can reuse a validated prefix of this
  line only if the literal bytes before each scalar match exactly.
  Up to eight literal bytes fit in a masked word. Two overlapping
  eight-byte comparisons cover nine through sixteen bytes without
  reading the following value. Longer prefixes use slice equality.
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
* The [compact reader](../../native/src/flat.rs) keeps an array for the
  first 16 fields. It checks full names every time two keys set the same
  bit. This is the common path on the changing-key corpus. The stream
  and group readers and the sort workers allocate the array once on
  demand. A standalone call keeps it on the stack. Only offsets for
  the current row are visible. For wider objects the reader reuses a
  vector of offsets and a bounded index checks full keys.
  Exceeding 512 fields or 24 probes for one key sends the whole record to
  the ordinary decoder. Plain keys can contain spaces, punctuation and
  non-ASCII text. The reader accepts JSON whitespace, including CRLF.
  [Scalar conversions](../../native/src/flat/scalar.rs) follow the same
  rules as learned layouts. A fast-language expression preserves the
  original numeric lexeme when a field is unchanged. Public output
  uses the normal backend conversions. Private type tags bypass both
  readers. The compact reader can retain an untouched array or object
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
  a scalar. Numeric comparisons and arithmetic read quoted numbers
  through a temporary. For example, `"12.500"` keeps both its type and
  its spelling in a filter. A second edit, an unresolved name, a
  nested path or an operation that needs a whole Row falls back before
  output or group updates. Group binding runs on a complete first row. A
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

Use one `flat::Cache::default()` per serial reader or worker.
`flat::Cache`, the borrowed JSON record and `flat::Flat` are `Send + Sync`.
There is no global prediction state. A worker can start cold at any
record boundary and reuse its cache across unrelated pieces. Both
serial input and the [ordered pool](multicore.md) use `chunk_into`.
The tests also start two independent `chunk(data)` calls with cold
caches. Only completed bytes and the location and kind of any failure
travel back to the coordinator.

The same rule applies to the two bulk operators. Once key binding has
finished, a collate worker can append a row's operands to a vector and
send its starting offset. If a field needs the full decoder, the worker
discards any partial projection and sends an owned row. The coordinator
updates the aggregates in input order, including floating-point sums.
For sort, the worker appends a key and encoded record together or rolls
back both. The coordinator assigns sequence numbers for stable sorting.

* Feed `cache.parse(line, fast)` a complete public record without the
  trailing LF. On a hit, use `record.get(name)`, `record.eval(expr)` or
  `record.write(out, change)`. Copy retained results before the next
  call. The record borrows the line and the cache's offsets.
* A miss includes the first occurrence of a new layout. For public
  records try `cache.compact(line, fast)` next. This borrows the same
  cache for its offset storage, so release any earlier record first.
  `Flat::parse_with(line, fast)` owns its storage for one-off calls.
  `Flat::parse(line)` selects ordinary output. Both borrowed writers
  return `Option<()>`. Discard partial bytes on failure and use
  `json::decode(line, fast)`. A missing scalar or unsupported operation
  also needs the owned decoder. Only the general path diagnoses a bad
  line. Private type tags belong to the original decoder.
* Bind fuzzy keys in input order before sharing a read-only expression.
  Keep the output prefix, offending line and thread-local operand error
  together in each chunk. Emit completed chunks in input order up to
  the first failure. Later chunks may have finished and must be dropped.
  The [stream reader](../../native/src/stream.rs) implements this rule.

PR 127 added `-j N` to every native command. The default limit is
all CPUs available to the process. Put the option after the command,
as in `recs grep -j 2 '1'`. For this branch I compared
`-j 1` and `-j 2` on all six commands against the original CLI with one
thread. All 312 comparisons passed, covering all 20 inputs, 48 cases
with changing keys and numeric formats, and 24 checks of error order
on files and pipes. I checked exit status, output bytes and diagnostics
after removing worker and sort traces. Of the 156 two-worker trials,
146 processed multiple pieces. On a separate input over
2 MB, 18 cases compared the regular one-thread path with three threads
after switching to the pool. These included a missing operand after
some fields had already been selected, escaped keys, null values and
two distinct errors near EOF.

The [thread suite](../../native/tests/threads.py) passed 2,820 checks,
including 1,008 on shapes, 1,008 on errors, 15 on early closes and six
on latency. For the local run I fed the thread-limit test's 600,000
rows through a pipe in blocks of 20,000 to save scratch space. The
checked-in suite uses a file for that part. The other cases included
regular files, pipes, one to 64 threads and forced split sizes.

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
advance in order on the reader and writer threads. The stream
can return to ordinary JSON and the ordered pool.

Delimited sources use the file ranges and worker pool from PR 127.
Their serial reader can send a prefix of each block on the socket.
Parallel pieces produce JSON, so even a negotiated socket can switch
to stdout before the first row. The timed pipelines below use one
thread in each process.

Use a full clone on Linux. The following recipe saves both CLIs while
sharing a single release build directory. The extra rustc flag keeps
the last crate's build fingerprints distinct. The control and reference
setup above supplies `.cache/json-before`. Keep the executable name
`recs` in each directory. A name beginning with `recs-` selects a
subcommand before the CLI reads its arguments.

```sh
mkdir -p .cache/handoff .cache/json-current .cache/json-handoff
cp native/target/release/recs .cache/json-current/recs
git archive origin/recs-json-2x-handoff native src/snippets package.json docs/native \
  perl/tests/files/test-capture1.pcap | tar -xf - -C .cache/handoff
cargo rustc --locked --release --manifest-path .cache/handoff/native/Cargo.toml \
  --target-dir "$PWD/native/target" --bin recs -- --cfg json_handoff
cp native/target/release/recs .cache/json-handoff/recs
cargo build --locked --release --manifest-path native/Cargo.toml --bin recs
RECS_PREVIOUS="$PWD/.cache/json-before/recs" RECS_NATIVE="$PWD/.cache/json-handoff/recs" \
  python3 .cache/handoff/native/tests/handoff.py
python3 native/bench/json_pipelines.py --cpus 3,4 --runs 7 \
  --before .cache/json-before/recs --current .cache/json-current/recs \
  --handoff .cache/json-handoff/recs > pipelines.csv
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

All stages ran on CPUs 3 and 4 with one thread per process.
The table gives median total CPU across seven trials of each mode at
one-minute load 5.07 to 9.74. Each savings column uses the original
native CLI as its denominator. The last column counts paired socket
connections per trial with `RECS_PIPE_HANDOFF=1`.

| Pipeline | Original CPU s | JSON CPU s | JSON saved | Handoff CPU s | Handoff saved | Socket edges |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| mixed | 4.341 | 1.284 | 70.4% | 1.850 | 57.4% | 1 or 2 |
| csv | 2.016 | 0.896 | 55.5% | 0.962 | 52.3% | 3 |

The two pipelines negotiated 34 of 35 possible connections. In the fourth
mixed trial, one connection used ordinary JSON from the start. No
negotiated connection switched back to JSON. The table includes that
trial, which used 1.752 seconds with handoff enabled. Comparing only the
six mixed trials with both connections active to their matching controls
gives 4.349 and 1.855 CPU seconds, a saving of 57.3%. All seven CSV
trials negotiated all three connections. Each pipeline produced the same
hash in all 21 runs.

The companion passed all 105 unit tests including the external JSON
cases, plus its shell integration suite. That suite exercises oversized
rows, early exits and the terminal consumers.

I also checked 240 shell pipelines against the original CLI with PP,
Cpanel XS and JSONXS. Of those, 225 used a socket and 201 switched to
JSON as layouts changed. All matched stdout, exit status and diagnostics
after removing transport traces. The 135 cases with diagnostics included
invalid input around the switch and division by zero. A named file
preserves the original status of 25 on that operand error. Stdin returns
255. Three live pipes also delivered each of 80 records before the next
was sent.

The serial reader flushes before refilling its 128 KiB input buffer,
even on a regular file. The socket path once held sparse matches until
EOF. With `head -n 1` downstream that could change whether the two
upstream processes saw a broken pipe. They now use the ordinary reader's
decision about when to flush. A blocked consumer test reproduced the
delay three times on the previous build and passed 20 times with the
fix. The test checks the file position before draining output, so it
does not depend on how the kernel schedules `head`.

Another 288 comparisons used regular files just over 2 MB, with a BOM,
both file arguments and redirected input, one or two threads, and
either literal or inferred key names. All 288 negotiated a connection.
Of those, 216 switched back to JSON. Output, status and diagnostics
matched the original CLI after removing the transport trace.

The reviewer also found that switching to JSON could split a short
write. The next command sometimes received SIGPIPE when a downstream
`head` exited. Linux packet-mode pipes preserve individual short writes,
so the regression tests can detect the split directly. They cover
unsent rows, a 256-row frame in flight and sparse output on a regular
file with two workers. In 150 comparisons, the previous build failed
all 18 packet checks and 45 of 132 runs with `head`. The revised build
passed all 150 across PP, XS and JSONXS. When handing off to the pool,
the reader counts input it already consumed and preserves the original
decision about positional reads.

A 17 KB JSON row with 8,501 small integers can exceed the 64 KiB
private frame limit. In that case the sender commits earlier rows
without sending a flush marker. The receiver can combine the output
from those rows with the suffix it reads on stdin. All 180 packet
tests, 90 checks with `head` and 150 other comparisons passed. Another
12 live pipes returned each result while their producers stayed open.

The CSV path now passes the number of physical lines already processed
to the stateful scanner. A quote inside an input block used to reset
the line number, and a byte order mark at the start of that field could
be lost. The companion preserves the original block boundary and
combines pending writes when switching readers. All 312 comparisons
around the 128 KiB refill and 288 further checks of named and redirected
files passed. These include invalid UTF-8, quoted multiline fields and
a final unterminated field. They exercise all three backends with
one or two threads and with 8 KiB pieces forced in the two-thread pool.

The reviewer found that an open quoted field could delay earlier rows
indefinitely. For example, after `1,a` and `2,b`, a producer paused
inside a quoted field on the third row. The ordinary pipe displayed
two rows and the socket displayed none. When CSV input needs the
stateful scanner, it can now flush through the existing connection
until its first nonempty JSON write. In 100 checks the next process
received the prefix before the producer continued. With a complete
field, the earlier test for a single public write still passes.

I also reproduced an embedded byte order mark that changed whether a
downstream expression divided by zero. The existing CLI can strip a
mark at the start of a later block when it retries that entire block
in the stateful scanner. The block can depend on input timing and
thread count. I found 42 differences in 384 comparisons when the
companion used its own buffer boundaries for a positional file. The
companion now leaves the choice of blocks and file ranges to the
ordinary importer. A block beginning with the mark goes through that
importer before any of its rows can be sent. The comparison uses the
same worker setting on both builds. All 384 now match. This preserves
a limitation of the control. A marker embedded mid-file can still give
different results with different read sizes.

Another 378 timed pipe comparisons covered quoted and oversized
fields, layout changes, incomplete lines and errors. The tests checked
visible rows after each input chunk, final output bytes, diagnostics
and status, with 126 cases each for XS, PP and JSONXS. I also compared
108 live CSV pipelines that paused before or after a worker could
start. All matched, including 54 that used two workers.

Both modes cleared the 50% stretch target on both pipelines. Ordinary
JSON used less total CPU in each case. In the mixed pipeline, xform used
0.459 CPU seconds with JSON and 0.713 with handoff enabled. In the CSV
pipeline, fromcsv used 0.113 CPU seconds with JSON and 0.138 with the
socket. Each sender still encodes and forwards the slots and each
receiver validates the frame. These results support keeping JSON as the
default. Individual stage medians can add up to a different value than
the median total.

| Pipeline / stage | Original CPU s | JSON CPU s | Handoff CPU s |
| --- | ---: | ---: | ---: |
| mixed / grep | 1.416 | 0.516 | 0.623 |
| mixed / xform | 1.648 | 0.459 | 0.713 |
| mixed / collate | 1.279 | 0.304 | 0.515 |
| csv / fromcsv | 0.121 | 0.113 | 0.138 |
| csv / xform | 0.534 | 0.290 | 0.325 |
| csv / grep | 0.793 | 0.268 | 0.300 |
| csv / collate | 0.560 | 0.208 | 0.189 |
| csv / sort | 0.004 | 0.004 | 0.004 |
| csv / totable | 0.004 | 0.004 | 0.004 |

### Upstream status after an early error

The optional Linux transport can change an upstream entry in Bash
`PIPESTATUS`. In a test with no layout change, grep or fromcsv sent
records to xform, which divided by zero on the first record. The
reviewer saw the producer finish normally on the original CLI but
receive SIGPIPE on the socket in 20 of 20 runs at each of 70, 90 and
120 kB, for both inputs. At 40 and 60 kB the producer exited normally
on both builds.

I repeated the test on enterprise with one thread, a 65,536-byte pipe
and 20 trials per size, source and build. The table counts producers
that received SIGPIPE across both sources. The sizes approximate
the full JSON stream in decimal kB. In all 600 runs, the consumer
printed no records, reported `Illegal division by zero` and exited
255. Even on ordinary JSON the producer's status
depends on the timing of the reads and writes.

| Approximate kB | Original | Current JSON | Handoff |
| --- | ---: | ---: | ---: |
| 40 | 0/40 | 0/40 | 0/40 |
| 60 | 0/40 | 0/40 | 0/40 |
| 70 | 0/40 | 2/40 | 40/40 |
| 90 | 2/40 | 0/40 | 40/40 |
| 120 | 4/40 | 2/40 | 40/40 |

A second 600 trials with the reproducer below gave the same handoff
counts. At 70, 90 and 120 kB together, the original producer received
SIGPIPE in 44 of 120 trials and the current JSON producer in 41 of 120.
At 70 kB the original count rose from 0/40 to 38/40 and the current
JSON count from 2/40 to 40/40. All 600 consumers again produced no
records and returned 255 with the division error.

The [reader's early-exit handling](https://github.com/benbernard/RecordStream/blob/13f269de9fe81b389b5d1161b3d748ee7d8c48b2/native/src/handoff/mod.rs#L102-L119)
is unchanged from PR 125. An ordinary reader can take a buffer of
JSON before detecting the error, freeing space in the pipe. A socket
reader can detect it without reading stdin. The exiting reader holds
the pipe open for up to 250 ms for the writer to finish. It leaves
the unread suffix for any subsequent reader. Draining that data
to make room would take input away from that reader. Use ordinary
JSON when the upstream exit status matters.

This example uses the helper from the companion checkout above to
start a listener before each handoff trial. It can be run from the
root of the main checkout.

```sh
python3 - <<'PY'
import os, runpy, signal
os.environ["RECS_NATIVE"] = ".cache/json-handoff/recs"
h = runpy.run_path(".cache/handoff/native/tests/handoff.py")
env = dict(h["ENV"], RECS_THREADS="1", RECS_JSON_BACKEND="XS")
transform = ["xform", "{{w}} = 1 / ({{v}} - 3)"]
for kb in (40, 60, 70, 90, 120):
    for label, exe, wire in (("before", ".cache/json-before/recs", False),
                             ("JSON", ".cache/json-current/recs", False),
                             ("handoff", ".cache/json-handoff/recs", True)):
        signals = 0
        for cmd, data in [
            (["grep", "1"], b'{"v":3}\n' + b'{"v":1}\n' * (kb * 1000 // 8)),
            (["fromcsv", "-k", "v,k"], b'3,a\n' + b'1,a\n' * (kb * 1000 // 18))
        ]:
            for _ in range(20):
                rc, out, logs = h["run"]([[exe, *cmd], [exe, *transform]], data,
                    env if wire else dict(env, RECS_NO_HANDOFF="1"), ready=wire)
                assert rc[1] == 255 and not out and b"Illegal division by zero" in logs[1]
                if wire:
                    assert b"stdout=socket" in logs[0] and b"stdin=socket" in logs[1]
                signals += rc[0] == -signal.SIGPIPE
        print(kb, label, signals)
PY
```

### Costs on a negotiated connection

I tested five variations on enterprise, pinned to CPUs 1 and 2.
The [alternating trials](results/json-frame-trials.csv) use the same
503,808 rows as the full pipelines. Here each comparison uses an
earlier version of the companion, with handoff enabled on both sides.
Load is the range of one-minute load averages. The [instruction
counts](results/json-frame-instructions.csv) use one Callgrind run per
version on 16,384 rows. They include process startup, the first four
stages for CSV and all three for mixed. The CPU timings include the
entire pipeline.

The prefix version preserves buffered writes on layout switches and
oversized frames. Callgrind attributed 16.6% of fromcsv's instructions
to the aligned byte search, which includes checking for a buffered
newline. The borrowed version shares that check with the reader and
lends complete lines from its buffer. It uses a table
for string escape lengths and inlines the frame's slot operations.
The continuation version adds the CSV diagnostics and refill fix.
The text version forwards the existing tag, length and bytes of a
validated string in one copy. The shared version starts from the
continuation version and lets the existing reader choose CSV blocks.
The final build moves the block loop to a separate function and drops
an unused assignment. Both comparisons use the same earlier companion
as the control.

| Case | Prior | Trial | Pairs | Load | Prior CPU s | Trial CPU s | CPU saved | Instructions saved |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| csv | prefix | borrowed | 5 | 4.27 to 4.59 | 0.9274 | 0.8822 | 4.9% | 3.7% |
| mixed | prefix | borrowed | 5 | 3.92 to 4.27 | 1.7870 | 1.7126 | 4.2% | 4.4% |
| csv | prefix | continuation | 5 | 4.16 to 4.38 | 0.9328 | 0.9083 | 2.6% | 3.6% |
| mixed | prefix | continuation | 5 | 4.67 to 5.79 | 1.8437 | 1.7968 | 2.5% | 4.4% |
| csv | continuation | text | 7 | 3.20 to 3.26 | 0.8950 | 0.9069 | -1.3% | 0.5% |
| mixed | continuation | text | 7 | 3.24 to 3.36 | 1.7220 | 1.7308 | -0.5% | -0.3% |
| csv | continuation | shared | 5 | 6.48 to 7.38 | 0.9589 | 0.9458 | 1.4% | 1.8% |
| mixed | continuation | shared | 5 | 7.38 to 8.36 | 1.8451 | 1.8727 | -1.5% | 1.7% |
| csv | continuation | final | 7 | 4.34 to 4.68 | 0.8979 | 0.9023 | -0.5% | 1.8% |
| mixed | continuation | final | 7 | 4.67 to 4.86 | 1.7503 | 1.7287 | 1.2% | 1.7% |

I kept the borrowed reader and the continuation fixes. The text trial
reduced the CSV instruction count by only 0.5% and increased the count
on mixed JSON. Median CPU time increased 1.3% and 0.5% respectively.
The final companion keeps only the validated string slice. Its sender
writes the tag and size when it forwards the text.

I kept the shared reader for correctness on live and positional inputs.
Compared to the continuation version, the final build reduced measured
instructions by 1.8% for CSV and 1.7% for mixed JSON. Median CPU went
up 0.5% on CSV and down 1.2% on mixed JSON. The two sets of timings
for the shared reader moved in different directions. They give little
evidence of a consistent throughput change.

### Shell pipelines with layout changes

The same three commands as in the mixed JSON pipeline consumed 300,000
records from each stress generator. The [five trials per mode](results/json-churn-pipelines.csv)
used CPUs 3 and 4 with one-minute load 9.74 to 13.42.

An [earlier run](results/json-prior-pipelines.csv) against the native
port at `627e3dd0`, before PR 129, kept sending frames during layout
turnover. On optional fields the median CPU costs
of grep, xform and collate were 0.341, 0.348 and 0.292 seconds.
The original CLI used 0.178, 0.178 and 0.349. Without a useful layout,
the producer had to build a map, then send the keys again. The next
stage checked each dictionary and often had to construct a layout.
With handoff enabled the pipeline took 39.1% more CPU on optional,
30.4% more on events, 28.8% more on pairs and 14.3% more on spaced.
One of the ten possible connections on optional stayed on JSON in
these early trials. All other connections negotiated.

The companion now checks the same learning budget as the JSON reader.
When the budget runs out, the sender switches to public JSON. Rows
still waiting in the frame buffer become JSON in the ordinary output
buffer, where they can share a single write with subsequent records.
If a frame is already in flight, the writer waits for a normal flush
to acknowledge it or replay its unconsumed rows. It can then close the
socket without splitting a public write. The reader resumes on stdin.
The sender keeps the same input buffer, the existing key bindings and
the result of any earlier grep match. The switch is one-way for that
connection. Both stages can switch independently.

The table reports the cost of enabling handoff for the whole pipeline,
including time spent on JSON after a switch. A fallback means an
established connection switched to JSON. Edges count successful
connections across the five trials. Each trial has two possible edges.
A negotiated connection can switch to JSON before sending a frame.

| Input | Original CPU s | JSON CPU s | JSON saved | Handoff CPU s | Handoff saved | Edges | Fallbacks |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| nullable | 1.191 | 0.404 | 66.1% | 0.532 | 55.3% | 9 | 0 |
| optional | 0.800 | 0.417 | 47.9% | 0.440 | 45.0% | 7 | 7 |
| events | 1.109 | 0.519 | 53.2% | 0.548 | 50.6% | 10 | 10 |
| arrays | 1.745 | 0.471 | 73.0% | 0.486 | 72.2% | 9 | 9 |
| pairs | 0.623 | 0.343 | 44.9% | 0.362 | 41.8% | 9 | 9 |
| wide-events | 15.216 | 3.594 | 76.4% | 3.646 | 76.0% | 10 | 10 |
| decimals | 1.663 | 0.489 | 70.6% | 0.513 | 69.2% | 10 | 10 |
| spaced | 0.961 | 0.434 | 54.8% | 0.455 | 52.6% | 10 | 10 |
| escaped-events | 1.069 | 0.341 | 68.1% | 0.359 | 66.4% | 10 | 10 |
| rare | 1.248 | 0.381 | 69.5% | 0.399 | 68.0% | 10 | 10 |
| cycle33 | 1.212 | 0.364 | 70.0% | 0.385 | 68.2% | 10 | 10 |

Ordinary JSON saved 44.9% (pairs) to 76.4% (wide-events) of CPU time.
Enabling handoff saved 41.8% (pairs) to 76.0% (wide-events). 104 of 110
possible connections negotiated and 95 switched to JSON.

Six trials negotiated one connection each. Three were on optional and one
each on nullable, arrays and pairs. The other connection in each of those
trials used JSON from the start. All 55 trials with handoff enabled are
included in the medians.

```sh
python3 native/bench/json_pipelines.py --cpus 3,4 --runs 5 --rows 300000 \
  --cases "$extra" \
  --before .cache/json-before/recs --current .cache/json-current/recs \
  --handoff .cache/json-handoff/recs > churn-pipelines.csv
```

## Independent rerun on daro

An independent Claude Opus reviewer used the same release executables
on daro, another six-core Intel Core i5-9500. The reviewer verified the
binary digests on both hosts. The system ran Linux 7.0.0-56 with AVX2 enabled. Each parser trial reads
1 GB on CPU 2. The [three alternating pairs per input](results/json-daro-parse.csv)
have the same record counts, integer sums and input SHA-256 values as
the enterprise runs. One-minute load was 0.19 to 1.12.

The 20 speedups ranged from 2.17× to 21.50×. All 60 pairs reached 2×.

| Input | GB/s before | GB/s after | Rows/s before | Rows/s after | Speedup |
| --- | ---: | ---: | ---: | ---: | ---: |
| flat | 0.292 | 1.065 | 5,225,735 | 19,046,181 | 3.64× |
| wide | 0.105 | 2.264 | 49,984 | 1,074,514 | 21.50× |
| deep | 0.137 | 1.824 | 147,345 | 1,961,049 | 13.31× |
| strings | 0.352 | 1.931 | 173,600 | 953,189 | 5.49× |
| numbers | 0.191 | 0.890 | 195,765 | 912,040 | 4.66× |
| long | 10.844 | 23.539 | 10,341 | 22,447 | 2.17× |
| log | 0.265 | 2.111 | 882,854 | 7,025,059 | 7.96× |
| mixed | 0.270 | 1.064 | 4,966,561 | 19,560,064 | 3.94× |
| unique | 0.324 | 0.719 | 4,266,318 | 9,467,716 | 2.22× |
| nullable | 0.265 | 1.071 | 2,086,383 | 8,432,330 | 4.04× |
| optional | 0.286 | 0.638 | 3,286,269 | 7,347,118 | 2.24× |
| events | 0.281 | 0.724 | 2,112,579 | 5,446,784 | 2.58× |
| arrays | 0.112 | 0.680 | 893,920 | 5,404,650 | 6.05× |
| pairs | 0.325 | 0.718 | 4,331,383 | 9,583,193 | 2.21× |
| wide-events | 0.072 | 0.494 | 83,937 | 572,520 | 6.82× |
| decimals | 0.114 | 0.636 | 1,104,571 | 6,139,498 | 5.56× |
| spaced | 0.160 | 0.538 | 1,606,075 | 5,383,424 | 3.35× |
| escaped-events | 0.095 | 0.568 | 1,491,106 | 8,909,056 | 5.97× |
| rare | 0.113 | 0.634 | 1,518,791 | 8,506,861 | 5.60× |
| cycle33 | 0.113 | 0.623 | 1,412,127 | 7,750,719 | 5.49× |

[Command samples](results/json-daro-cli.csv) used 30 MB per trial
and three trials per version. Sort again used 16 MB batches.
Load ranged from 1.01 to 1.09. 120 of 120 medians improved, with speedups
from 1.06× to 13.35× and a median of 3.13×. The candidate used less CPU
in 360 of 360 individual pairs.

| Input | grep | xform | eval | collate | sort | tocsv |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| flat | 1.84× | 1.55× | 1.68× | 2.95× | 1.38× | 3.80× |
| wide | 10.34× | 8.39× | 13.35× | 11.28× | 6.17× | 13.33× |
| deep | 6.33× | 5.00× | 8.26× | 7.65× | 4.01× | 8.77× |
| strings | 4.09× | 4.45× | 3.67× | 3.83× | 3.15× | 2.14× |
| numbers | 6.26× | 6.93× | 3.81× | 3.61× | 5.55× | 3.89× |
| long | 1.11× | 1.15× | 1.13× | 2.23× | 1.06× | 4.51× |
| log | 4.42× | 3.62× | 3.78× | 3.72× | 3.11× | 3.49× |
| mixed | 1.84× | 1.60× | 1.71× | 3.02× | 1.42× | 4.05× |
| unique | 1.41× | 1.27× | 1.45× | 2.71× | 1.18× | 2.77× |
| nullable | 2.26× | 1.97× | 2.17× | 4.25× | 1.71× | 4.99× |
| optional | 1.45× | 1.27× | 1.55× | 3.24× | 1.19× | 3.38× |
| events | 1.61× | 1.39× | 1.79× | 3.94× | 1.27× | 3.82× |
| arrays | 3.87× | 3.34× | 3.59× | 3.75× | 3.17× | 3.67× |
| pairs | 1.41× | 1.26× | 1.46× | 2.77× | 1.17× | 2.71× |
| wide-events | 3.71× | 2.95× | 5.54× | 5.60× | 2.82× | 5.84× |
| decimals | 3.64× | 3.32× | 3.25× | 3.39× | 2.90× | 3.33× |
| spaced | 2.29× | 2.07× | 2.24× | 2.86× | 2.08× | 2.74× |
| escaped-events | 3.36× | 2.88× | 3.16× | 3.16× | 2.50× | 3.25× |
| rare | 3.69× | 3.51× | 2.98× | 2.85× | 2.90× | 2.83× |
| cycle33 | 3.56× | 3.35× | 3.04× | 2.91× | 2.87× | 2.92× |

After the fixes for partial writes and pauses in CSV input, the reviewer
reran the [two original pipelines](results/json-daro-pipelines.csv)
five times per mode on CPUs 2 and 3. The parser and the main CLI were
unchanged between these reviews. The table shows median
total CPU seconds, savings from the original CLI, total socket edges
negotiated across all five runs and switches back to JSON. Every stage
reported the Rust backend. Both output hashes match the corresponding
enterprise runs.

Load ranged from 0.41 to 1.66.

| Pipeline | Original CPU s | JSON CPU s | JSON saved | Handoff CPU s | Handoff saved | Edges | Fallbacks |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| mixed | 3.678 | 1.103 | 70.0% | 1.585 | 56.9% | 10 | 0 |
| csv | 1.717 | 0.757 | 55.9% | 0.841 | 51.0% | 15 | 0 |

Both socket medians also reached the 50% stretch target. As on
enterprise, ordinary JSON cost less CPU in both cases. In the mixed
pipeline, xform used 0.391 seconds with JSON and 0.624 with the socket.
In the CSV pipeline, fromcsv used 0.090 and 0.118 seconds, respectively.

On the same CPUs, the reviewer ran the [eleven stress
pipelines](results/json-daro-churn-pipelines.csv) with 300,000 rows and
five trials per mode, at one-minute load 1.66 to 2.73. The output digests
matched enterprise. Ordinary JSON saved 43.8% to 76.3% of CPU time. With
handoff enabled, savings ranged from 40.8% to 75.8%, including the work
on JSON after switching. 110 of 110 possible connections negotiated and
100 switched to JSON.

| Input | Original CPU s | JSON CPU s | JSON saved | Handoff CPU s | Handoff saved | Edges | Fallbacks |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| nullable | 0.953 | 0.343 | 64.0% | 0.456 | 52.1% | 10 | 0 |
| optional | 0.674 | 0.358 | 46.8% | 0.381 | 43.5% | 10 | 10 |
| events | 0.936 | 0.447 | 52.2% | 0.472 | 49.5% | 10 | 10 |
| arrays | 1.472 | 0.409 | 72.2% | 0.421 | 71.4% | 10 | 10 |
| pairs | 0.524 | 0.295 | 43.8% | 0.310 | 40.8% | 10 | 10 |
| wide-events | 12.798 | 3.037 | 76.3% | 3.100 | 75.8% | 10 | 10 |
| decimals | 1.428 | 0.419 | 70.7% | 0.442 | 69.0% | 10 | 10 |
| spaced | 0.827 | 0.379 | 54.2% | 0.397 | 51.9% | 10 | 10 |
| escaped-events | 0.918 | 0.296 | 67.8% | 0.309 | 66.4% | 10 | 10 |
| rare | 1.088 | 0.333 | 69.4% | 0.347 | 68.1% | 10 | 10 |
| cycle33 | 1.170 | 0.349 | 70.2% | 0.368 | 68.5% | 10 | 10 |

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
  --features rustix/time,rustix/use-libc --example parse
cp native/target/release/examples/parse .cache/parse-ir
python3 native/bench/json_instructions.py --cpu 3 --runs 3 \
  --shapes "flat,wide,deep,strings,numbers,long,log,mixed,unique,$extra" \
  --before .cache/json-before/parse-ir --current .cache/parse-ir \
  --keep .cache/profiles > instructions.csv
callgrind_annotate --auto=no .cache/profiles/unique-current
cargo build --locked --release --manifest-path native/Cargo.toml \
  --features rustix/time --example parse
cargo build --locked --release --manifest-path native/Cargo.toml --bin recs
```

On enterprise, hardware performance counters were restricted
(`perf_event_paranoid=4`). Callgrind 3.26.0 produced identical counts
for each of the three repetitions of every cell. In a separate check,
running the same executable under a shorter path moved the unique
count from 38,296,831 to 38,296,765. All 66 instructions of difference
were in libc. Both counts give 1,447.51 instructions per row.
The [samples](results/json-instructions.csv)
include the actual input sizes. The long-line sample spans only two
records, with a warm layout.

| Input | Instructions/row before | After | Reduction factor |
| --- | ---: | ---: | ---: |
| flat | 2,522 | 711 | 3.55× |
| wide | 229,193 | 14,703 | 15.59× |
| deep | 76,193 | 6,444 | 11.82× |
| strings | 60,268 | 10,488 | 5.75× |
| numbers | 65,937 | 16,734 | 3.94× |
| long | 690,536 | 279,204 | 2.47× |
| log | 12,175 | 1,651 | 7.37× |
| mixed | 2,548 | 702 | 3.63× |
| unique | 3,182 | 1,448 | 2.20× |
| nullable | 5,962 | 1,327 | 4.49× |
| optional | 3,860 | 1,788 | 2.16× |
| events | 6,416 | 2,502 | 2.56× |
| arrays | 12,760 | 2,384 | 5.35× |
| pairs | 3,144 | 1,426 | 2.20× |
| wide-events | 134,263 | 21,755 | 6.17× |
| decimals | 10,554 | 2,117 | 4.99× |
| spaced | 7,398 | 2,458 | 3.01× |
| escaped-events | 7,848 | 1,478 | 5.31× |
| rare | 7,838 | 1,559 | 5.03× |
| cycle33 | 8,497 | 1,736 | 4.89× |

The [instruction breakdown](results/json-hotspots.csv) uses each
function's own count in the last run. The record loop includes inlined
layout matching, scalar scans and name lookup. Token counts only calls
to the separately compiled scalar scanner. String counts the custom
AVX2 loops and UTF-8 covers `simdutf8`. Read combines `Kind::read` and
`Value::num` for the selected integer. Compact counts the reusable
offset reader and its field and overflow functions. Alternatives
counts searches for a different cached layout. Other includes library
routines and any work outside those functions. Inlining can shift work
between columns.

| Input | Record loop | Token | String | UTF-8 | Read | Compact | Alternatives | Other |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| flat | 79.3% | 0.0% | 0.0% | 0.0% | 14.1% | 0.0% | 0.0% | 6.6% |
| wide | 98.4% | 0.0% | 0.6% | 0.0% | 0.7% | 0.0% | 0.0% | 0.3% |
| deep | 88.8% | 0.0% | 1.4% | 0.0% | 1.6% | 0.0% | 0.0% | 8.3% |
| strings | 5.1% | 0.0% | 77.6% | 15.9% | 1.0% | 0.0% | 0.0% | 0.4% |
| numbers | 98.5% | 0.0% | 0.5% | 0.0% | 0.6% | 0.0% | 0.0% | 0.3% |
| long | 0.2% | 0.0% | 99.8% | 0.0% | 0.0% | 0.0% | 0.0% | 0.0% |
| log | 47.3% | 1.6% | 32.1% | 0.3% | 6.2% | 0.0% | 9.0% | 3.5% |
| mixed | 76.8% | 0.0% | 2.2% | 0.0% | 14.3% | 0.0% | 0.0% | 6.7% |
| unique | 8.2% | 10.1% | 1.1% | 0.0% | 6.9% | 67.9% | 0.4% | 5.4% |
| nullable | 84.2% | 0.0% | 4.7% | 0.0% | 7.6% | 0.0% | 0.0% | 3.5% |
| optional | 6.6% | 6.5% | 2.6% | 0.0% | 5.6% | 74.5% | 0.1% | 4.1% |
| events | 4.7% | 16.6% | 2.5% | 0.0% | 4.0% | 69.1% | 0.1% | 2.9% |
| arrays | 5.0% | 4.6% | 2.7% | 0.0% | 4.2% | 45.2% | 0.1% | 38.3% |
| pairs | 8.5% | 11.0% | 0.0% | 0.0% | 7.0% | 67.5% | 0.5% | 5.6% |
| wide-events | 0.5% | 0.6% | 0.4% | 0.0% | 0.5% | 50.8% | 0.0% | 47.2% |
| decimals | 5.6% | 9.9% | 3.0% | 0.0% | 4.7% | 72.6% | 0.1% | 4.1% |
| spaced | 4.8% | 4.5% | 2.3% | 0.0% | 4.1% | 62.2% | 0.1% | 22.0% |
| escaped-events | 8.1% | 16.3% | 0.0% | 0.0% | 6.8% | 64.2% | 0.3% | 4.4% |
| rare | 8.7% | 14.3% | 0.8% | 0.0% | 6.4% | 62.1% | 0.8% | 6.7% |
| cycle33 | 6.9% | 12.0% | 3.6% | 0.0% | 5.8% | 66.4% | 0.3% | 5.0% |

On long lines the AVX2 scan accounts for 99.8% of the instructions.
On numbers, 98.5% fall in the record loop. The profile cannot
separate scanning numbers from checking literal bytes there. Trying
alternative layouts accounts for 9.0% on the project log. On unique,
the compact reader accounts for 67.9%. The machine can execute
several instructions in a cycle or stall on a single load. These
percentages describe work and cannot quantify those stalls.

## Correctness checks

The integrated run passed all 1,106 main cases and 67 driver cases. Of
those 1,173 cases, 1,147 stayed in Rust and 26 invoked an explicit
snippet interpreter. The earlier run before command integration passed
1,073 main and 66 driver cases, including the original 1,113 checks
without snippets. The integrated PP fuzz group passed 1,624 cases. All
these comparisons matched the prior native output, diagnostics and exit
status under the existing exceptions for live processes and reference
addresses. The main and driver groups include 12 intentional arithmetic
differences with Perl. The checks use the corrections from PR 129. This
change introduces no new intentional differences from Perl.

The release CLI also passed 94 unit tests, five thread integration tests,
the 210 regression checks from PR 129, 46 pipe and FIFO checks, 3,014
exact moment comparisons and the PP and Cpanel XS literal checks (80 rows
in both orders and 552 nested records each). The collate and tocsv subset
passed another 233 main and 678 fuzz cases under Cpanel XS. The dedicated
tojsonl, dedup, session, validate and asofjoin suites passed.

Targeted checks added 162 comparisons for numeric conversions, unusual
text and changing layouts under PP, XS and JSONXS. Another 240 diagnostic
checks, including 128 with warnings, matched the control. The collate
cases include a non-object followed by a broken record. An earlier
version of the projection dropped the warning on the first line. It now
leaves blocks with non-object lines to the full decoder, which preserves
the order of the messages.

Before the PR 129 rebase, the independent reviewer checked 10,531 cases
on each build, covering decimal and string conversions, unusual names,
duplicate keys, array projection, invalid input, fuzzy keys and CSV
options. The reviewer observed 2,128 socket connections and 282 switches
back to JSON in 2,538 companion shell pipelines. These comparisons matched
the control.

After the PR 127 rebase, the reviewer checked 17,302 fuzz cases on each
build, including 13,450 with one to seven workers. Another 210 had
unstable results on the control itself and were excluded. All 7,680
comparisons on 4 MB samples of the 20 inputs matched the single-thread
control, including runs with a malformed last line. The reviewer also
checked 300,000 random-number records across seven commands and three
JSON backends on the main branch.

In a separate 3,778-pipeline sample, the reviewer found a reproducible
change to SIGPIPE behavior in the companion. Nineteen runs showed the
split write described above. The reviewer attributed another 35 status
differences next to an early exit to scheduling, with differences in
both directions. Fifteen other cases printed different reference
addresses and three were unstable on the control. Timing can affect
which writer gets SIGPIPE when a downstream process exits mid-stream.

After the split write was fixed, the reviewer tried 3,854 more
pipelines with 3,299 socket connections and 1,489 switches. Two
exit statuses differed, neither after a layout switch. The reviewer
attributed these to timing. Fourteen cases printed different reference
addresses and three were unstable on the original. The remaining
comparisons agreed. A separate test that paused inside quoted CSV
input exposed the delay described in the pipeline section.

The reviewer confirmed both CSV fixes on the final companion and
checked that the layout switch still preserved short writes. In
6,252 delimited cases, including 8,079 socket connections, there
were no differences in output, error text or rows visible after a
pause. In 2,406 JSON pipelines, 931 layout switches produced no
differences in output or diagnostics. An additional 150 timed tests
matched. The reviewer also ran the shell suite three times.

There were 19 delimited and four JSON comparisons with a SIGPIPE
difference alone. The examples inspected involved a later stage
failing early. In 131 delimited cases, individual write sizes differed.
Examples included an unterminated last line and a few bytes crossing
a page boundary. The reviewer did not diagnose every such case.
See [upstream status after an early error](#upstream-status-after-an-early-error)
for the repeatable difference on large writes.

Run at the checkout root after building both native binaries. For
`diff.py` also build the TypeScript CLI and install the reference
dependencies described in the [native guide](README.md). Its optional
`--native-before` runs the saved executable in a second isolated bin
directory. It compares complete native stderr and exit status in addition
to output, with the suite's existing address and live-process exceptions.
The usual Perl, TypeScript and mathematical checks run as well.

```sh
cargo test --release --locked --manifest-path native/Cargo.toml
python3 native/tests/hunt.py
python3 native/tests/json_stream.py --before .cache/json-before/recs --rows 8192 --mutations 512
python3 native/tests/json_stream.py --before .cache/json-before/recs --benchmark-corpora
python3 native/diff.py --jobs 1 --native-before .cache/json-before/recs
python3 native/diff.py --jobs 1 --native-before .cache/json-before/recs --group fuzz
python3 native/diff.py --jobs 1 --native-before .cache/json-before/recs --group drivers
```

The first streaming test compared 8,192 generated records with Python
`json` and ran 2,038 command checks against the original CLI. It includes
late invalid bytes, truncated records, changed scalar types, repeated
names, numbers beyond machine precision, BOM, CRLF, embedded NULs and a
final unterminated record. To test offset reuse, a further 8,400-row
input mixes wide rows, escaped keys and short objects. It reaches the end
of cache backoff and then settles on a fixed layout. Grep also matches
Python's canonical byte stream on that input. Two file chunks can fail
in different ways.
Only the earlier failure and its output prefix appear. The file and pipe
readers must agree. A separate sort test recycles one input buffer and
forces two rounds of external merging with tiny records.

The second streaming test checks the exact command lines and generators
used for the timed runs. Each sample ends on the first complete record
at or above 2.5 MB. It compares all output bytes, full diagnostics and
exit status for one and two threads with the original single-thread CLI.
All 720 combinations of 20 inputs, six commands, three decoding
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
    --features rustix/time --example parse -- --include-ignored
done
RECS_JSON_BACKEND=PP cargo test --locked --release --manifest-path native/Cargo.toml \
  --features scalar-json,rustix/time --example parse -- --include-ignored
```

To run the isolated scanner with AddressSanitizer, use a Rust toolchain
supporting `-Zsanitizer=address` and the matching release build of
`simdutf8`. The two tests compare scalar and dispatched results for all
byte values, offsets, truncated escapes, vector boundaries and tails.
Both passed under AddressSanitizer on Linux x86-64. Under QEMU 10.2.1
the Linux ARM64 scanner passed the same tests with NEON detected and
with scalar dispatch forced. The parser tests in `examples/parse.rs`
compiled to Mach-O objects for both Apple Silicon and Intel Macs with
default and forced scalar dispatch. These checks used the Rust PCRE2
binding declarations. They did not link or execute the macOS CLI.

```sh
printf '#[path="%s/native/src/flat/scan.rs"] mod scan;\n' "$PWD" > .cache/sanitize.rs
rustc --edition 2021 --test -O -Zsanitizer=address \
  --extern simdutf8="$(find native/target/release -name 'libsimdutf8-*.rlib' | head -1)" \
  .cache/sanitize.rs -o .cache/scan-asan
.cache/scan-asan
```

## Experiments that changed the design

The [pilot samples](results/json-pilots.csv) include regressions. Ratios
compare median CPU seconds for the control with those for the trial.
`original` means the native code at `01ac4db5` and `integrated` means the
merged command set at `32569b2a`. These trials predate the changes
in PR 129. Comparisons to a previous
prototype are marked separately. `pre-word` is the first candidate
to cross 2× on every 1 GB stream, before checking the first
word of a string and extending the collate projection to compact rows.
`pre-index` includes both changes. `index-pre-landing` includes the name
table and CSV changes, still on `01ac4db5`. The `typed-containers`
version has per-row scalar types and borrowed canonical
subtrees. These experiments used different input lengths and machine
loads. The full runs on the integrated CLI are the primary results.

| Trial | What the measurements showed | Decision |
|---|---|---|
| Learned layouts, 30 MB | Flat 2.50×, wide 17.61× and deep 14.62×. Strings reached 1.70×. Long fell to 0.94× and unique to 0.83×. | Keep layout prediction, bound failed learning and improve the scanner and compact fallback. |
| Compact fields | Byte offsets on the stack and exact duplicate checks brought unique to 2.10× at 30 MB. One 1 GB run still gave 1.97×. | Add a short ASCII name table and a separate narrow integer scan. The next 1 GB unique run reached 2.43×. |
| AVX2 and prefetch | Checking a group of four vectors reached 1.80× on long lines. Prefetching 2 KiB ahead after an uninterrupted group reached 2.10×. | Test more distances before choosing the final lookahead. |
| Prefetch sweep | A separate AVX2 scan of a 32 MiB stream tested 41 combinations of group width, cache hint, stride and lookahead in shuffled order, 51 samples each. The 128-byte loop measured 21.05 GB/s with 2 KiB lookahead, 21.31 at 3 KiB and 18.28 without prefetch. The best 256-byte loop reached 21.52. | Keep 128-byte groups. The 2.3% difference was smaller than the interquartile spread and wider groups inspect more unrelated bytes for short strings. |
| Short prefixes | Against the previous prototype, masked eight-byte comparisons gained 29% on flat, 24% on deep and 18% on mixed at 60 MB. Unique fell 6%. | Check the 1 GB worst case separately. It still measured 2.39× over the original. |
| Numeric output | Early number-heavy xform reached only 1.02× and sort 0.95× at 20 MB. Exact scaled rounding brought those to 2.83× and 2.56×. | Keep the exact fallback. Direct short-decimal output later gained a further 2.24× and 2.17× against the pre-decimal prototype at 30 MB. |
| CSV and serial buffers | CSV initially measured 0.96× for strings and 0.95× for unique. Borrowing fields and copying runs between escapes reached 1.29× and 2.53×. Reuse and skipping the second LF scan improved all six long-line commands at 250 MB. | Reuse serial output capacity up to 4 MiB. |
| Rejected scanner variants | Against the previous candidate, aligning loads by rechecking up to 63 bytes measured 0.99× on long and 0.86× on flat. A cheaper approximate byte filter measured 1.01× and 0.85×. | Keep exact event masks and unaligned loads. |
| Digit and string scans | Against the previous candidate at 40 MB, testing eight digits at once slowed numbers to 0.84×. Checking short strings eight bytes at a time helped flat at 80 MB but slowed unique to 0.96×. | Keep scalar digits. Checking just the first word before vector dispatch at 120 MB measured 1.19× on flat, 1.08× on mixed, 1.06× on unique and 0.95× on long. Repeat all full measurements with that change. |
| Compact collate | Letting a never-repeating compact object supply group and aggregate fields directly measured 2.37× on unique against the previous build at 60 MB. Flat measured 1.02× and mixed 1.07×. | Retain the projection. Validate all operands before the first bucket update. |
| Wider prefixes | Two overlapping word comparisons for 9–16 bytes improved wide by 11% but slowed long by 9% at 120 MB. Combining those compares with the name table gained 33% on wide and lost 10% on deep. | For this iteration keep the name table alone. It improved flat by 5%, wide by 11%, deep by 5%, numbers by 7% and mixed by 4%. |
| Direct CSV | Translating JSON escapes directly at 100 MB gained 2.48× on long and 1.62× on strings against `pre-index`. Wide, deep and numbers fell to 0.91×, 0.93× and 0.85×. | Combine direct escapes with the name table and unquoted scalar reads. All nine CSV rates then improved by 1.09–2.52× against the same prototype. |
| Full pre-integration repeat | `pre-index` gained 1.07–12.79× on the 54 command cases. The final prototype on that base parsed the nine streams 2.04–18.17× faster. Long measured 2.28× at 3 GB. | Repeat all native timings after integration with the 12 new commands and Explorer. |
| Shell pipelines | Eight layouts increased CPU by 17.9% on the mixed pipeline. Sharing validated prefixes among 32 siblings saved 49.3%. After faster numeric output the savings were 62.8% on mixed and 29.1% on CSV. | Share the interpreter's scalar conversion rules so a numeric string need not force a map allocation. |
| Frame decoder | Borrowed frame strings and nested payloads saved 48.4% on mixed and 37.4% on CSV. Reusing verified dictionary order and decimal widths saved 52.4% and 49.5%. | Test lending the slot buffer between rows and emitting the final public JSON from the same record view. |
| Slot buffer | On one CPU, reusing the slot buffer saved 53.4% on mixed and 55.9% on CSV against the integrated CLI. | Keep the reusable slots. Share the immutable layout through `Arc` for independent frame readers and repeat with two CPUs. |
| Layout turnover | Before review, 64 optional layouts measured 0.31× and 128 nullable layouts 0.26×. Bounding replacements brought them to 2.14× and 1.74× at 50 MB. | Store each scalar type on the current record. The typed-slot pilot reached 3.76× for nullable fields. Validate whole canonical subtrees for arrays of changing length. |
| Duplicate names on wide rows | With 85 fields and 48 random layouts, the original parser took 13.18 µs per row. Sorting indices took 5.45 µs, a hash set 3.44 µs and bounded open addressing 1.79 µs. | Keep exact name comparisons, a limit of 24 probes and an ordinary decode on overflow. Mix the final byte to spread consecutive numbered keys. |
| Prefetch bounds | A remaining-length check and 3 KiB lookahead won 11 of 15 shuffled 160 MB trials against the 2 KiB prototype, by 4.4% at the median. A nine-trial repeat at 1 GB won six times with a median gain of 1.4%. | Keep the simpler bounds check. On another ten input types at 60 MB the median rates stayed within 0.6% of the typed-container version. |
| Changing layouts with decimals, spacing or escapes | The independent review found CSV runs at 0.88–1.00×. Sharing scalar checks with the compact reader restored the additional parse cases to 3.42–5.16× in the first 30 MB trials, but optional fields fell to 1.72×. | Separate ordinary punctuation from whitespace handling, improve key indexing and check short unsigned integers directly at a verified field boundary. |
| Longer prefixes | Two overlapping word comparisons accelerated wide records by 23% against the preceding prototype in the 30 MB test. A separate one-byte prefix representation did not speed up the numeric input. | Use the two words only for structural sequences of 9 to 16 bytes. Keep one masked word for shorter ones. |
| Partial predictions | Retaining a suggested prefix after the full cache stopped learning helped the spaced input. Removing the extra predictor improved unique and pairs. | Prefer a single compact scan in this case. Preserve all scalar conversions, read the current token type and keep outer whitespace checks off the common path. |

<details>
<summary>Additional trials on changing layouts</summary>

The [additional samples](results/json-turnover-pilots.csv) include all
300 input comparisons in 31 experiments, including rejected variants.
Each row in the table compares two prototypes tested alongside the
original integrated reader on CPU 3. `revised` denotes the prototype
just before the CSV fix. Each test shuffled the builds. The sample
size is approximate because each stream ends on a record boundary.
The median and range summarize speed ratios across the inputs used in
that trial. Inputs vary between experiments. The CSV lists the
individual times and ratios against the original reader.

A change can help one input while hurting another. The final
`smalldigits` variant retained the extra whitespace support. At 30 MB
it reached 2.31× on optional fields, 2.23× on pairs and 2.19× on unique
against the original reader. Some earlier versions were faster on
wide records. The full 1 GB runs above are the basis for the conclusions.

| Trial | Comparison | Change | MB | Runs | Median | Range |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| `typed` | `revised` | Shared scalar validation and variable top-level spacing | 30 | 3 | 0.937× | 0.75–4.65× |
| `punct` | `typed` | Separate the common separators from whitespace handling | 30 | 3 | 1.111× | 0.90–1.16× |
| `plainkeys` | `punct` | Validate plain field names with the existing string scanner | 30 | 3 | 1.018× | 1.00–1.05× |
| `inlined` | `plainkeys` | Force inline expansion of scalar validation | 30 | 3 | 0.991× | 0.95–1.02× |
| `digitword` | `plainkeys` | Locate the first non-digit in an eight-byte word | 30 | 3 | 0.950× | 0.76–1.10× |
| `tight` | `plainkeys` | Pack a key separator offset into one byte per field | 30 | 3 | 0.944× | 0.92–0.98× |
| `numpaths` | `plainkeys` | Specialize positive numbers with the complete number grammar | 30 | 3 | 0.969× | 0.94–0.99× |
| `hinted` | `plainkeys` | Keep a predicted field prefix during cache backoff | 30 | 3 | 1.021× | 0.98–1.17× |
| `hintsinline` | `hinted` | Force inline expansion of partial prediction | 30 | 3 | 0.984× | 0.92–1.01× |
| `hintkind` | `hinted` | Predict the prior field type as well as its name | 30 | 3 | 0.983× | 0.92–1.03× |
| `multitag` | `hinted` | Mix the two endpoint bytes and length before taking the high hash bits | 30 | 3 | 1.007× | 0.97–1.09× |
| `pairedkeys` | `multitag` | Check 9–16 bytes of punctuation and key with two overlapping words | 30 | 3 | 1.008× | 0.91–1.23× |
| `fusedkeys` | `pairedkeys` | Retain the new index and word checks, remove partial prediction | 30 | 3 | 1.002× | 0.85–1.04× |
| `byte` | `fusedkeys` | Give a single byte its own prefix representation | 30 | 3 | 0.939× | 0.81–1.00× |
| `heappair` | `fusedkeys` | Keep longer literals on the heap and compare two words at lookup | 30 | 3 | 0.989× | 0.89–1.03× |
| `pairtoken` | `fusedkeys` | Store a separate flag for exact output spelling | 30 | 3 | 0.876× | 0.81–0.99× |
| `trimmed` | `fusedkeys` | Check whitespace outside braces at every call | 30 | 3 | 0.916× | 0.85–1.02× |
| `coldtrim` | `fusedkeys` | Move uncommon outer whitespace handling to a separate function | 30 | 3 | 0.941× | 0.88–1.00× |
| `directkind` | `fusedkeys` | Represent containers as another token kind | 30 | 3 | 0.917× | 0.85–0.99× |
| `outline` | `fusedkeys` | Disable inlining of the compact reader | 30 | 3 | 0.939× | 0.80–1.24× |
| `suffix` | `fusedkeys` | Move decimal suffix scanning into a separate function | 30 | 3 | 0.912× | 0.85–0.95× |
| `matchloop` | `fusedkeys` | Disable inlining of the layout matching loop | 30 | 3 | 0.908× | 0.81–1.00× |
| `wrapper` | `fusedkeys` | Use offsets relative to the object interior, allowing outer whitespace | 30 | 3 | 0.947× | 0.89–0.99× |
| `readfast` | `fusedkeys` | Split string decoding from general field projection | 30 | 3 | 0.926× | 0.90–1.03× |
| `dozen` | `fusedkeys` | Reduce the stack limit from 16 fields to 12 | 30 | 3 | 0.941× | 0.85–0.99× |
| `string16` | `fusedkeys` | Check up to two complete words before vector dispatch | 30 | 3 | 0.964× | 0.91–1.00× |
| `unroll2` | `string16` | Expand the two-word string check as two bounded steps | 30 | 3 | 0.965× | 0.94–1.06× |
| `printable` | `fusedkeys` | Recognize printable token starts directly and allow outer whitespace | 90 | 5 | 0.935× | 0.91–1.04× |
| `smalldigits` | `fusedkeys` | Check the terminating separator before accepting a small unsigned integer | 30 | 3 | 0.955× | 0.83–1.05× |
| `compactdigit` | `smalldigits` | Factor the small integer check into a separate function | 60 | 5 | 0.987× | 0.93–1.04× |
| `boundaries` | `smalldigits` | Share the fallback with a closure inside the field reader | 50 | 3 | 0.997× | 0.93–1.11× |

</details>

<details>
<summary>Which changes affected numeric and unique records?</summary>

Before PR 129, the reviewer compared two successive builds on daro with
five alternating pairs at 300 MB. The build with the CSV fix (`comparison`)
used 27% more CPU to parse the number-heavy input and 13% more on
unique than its predecessor (`earlier`). At 30 MB, unique also cost 15–19% more
for grep, xform, eval and tocsv. The comparison is against a prototype
that lost performance on escaped text and decimal fields when many
layouts recurred. Both versions were faster than the original native
code on the unique and number-heavy inputs.

I tested the four changes separately on enterprise. Removing the extra
prefix variant gained 19% on numbers with little change on unique.
Restoring the old compact reader gained 8% on unique but dropped the
speedup on spaced records from 3.63× to 1.01× and on decimals from
5.83× to 1.16×. Restoring the old name hint put optional records and
pairs below 2×. The effects are not additive. The generated code changed
even for some hot paths that use the same algorithm. For example,
disassembly shows an out-of-line call to the scalar scanner inside the
new matching loop. Forcing inline expansion improved numeric throughput
but cost 9% on unique.

The [isolation trials](results/json-isolation.csv) compare 31 variants
at 40–50 MB on CPU 3. Each used a shuffled build order. The table gives
throughput relative to `comparison` for four inputs and the median across
the inputs in each trial. Each CSV row also records CPU samples for the
original native reader (`baseline`) and the preceding prototype.

| Trial | Change | MB | Runs | Numbers | Unique | Flat | Wide | Median |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `noflat` | Restore the strict compact reader | 50 | 5 | 1.065× | 1.085× | 1.090× | 1.169× | 1.079× |
| `nokind` | Restore the old type and copy flag on learned records | 50 | 5 | 1.146× | 0.954× | 1.077× | 1.128× | 1.001× |
| `nopair` | Restore slice comparison for prefixes over eight bytes | 50 | 5 | 1.194× | 0.992× | 0.996× | 0.982× | 0.996× |
| `notag` | Restore the earlier name hint | 50 | 5 | 1.099× | 0.905× | 1.035× | 1.168× | 1.003× |
| `allin` | Always inline both | 40 | 3 | 1.138× | 0.945× | 1.045× | 1.165× | 0.998× |
| `cacheout` | Keep the cache entry point out of line | 40 | 3 | 1.133× | 0.938× | 0.940× | 1.128× | 0.960× |
| `niche` | Set explicit type discriminants starting at one | 40 | 3 | 0.929× | 0.939× | 0.967× | 0.924× | 0.961× |
| `nopair_scanin` | Slice comparison and inline scanning | 40 | 3 | 1.045× | 0.925× | 0.942× | 0.974× | 0.968× |
| `order` | Put the integer discriminant first | 40 | 3 | 1.027× | 0.948× | 1.010× | 1.098× | 0.988× |
| `readin` | Always inline value conversion | 40 | 3 | 1.070× | 0.924× | 1.069× | 1.059× | 1.010× |
| `scanin` | Always inline scalar scanning | 40 | 3 | 1.061× | 0.909× | 0.995× | 1.068× | 0.984× |
| `shortmask` | Use a single prefix variant for one or two words | 40 | 3 | 1.087× | 0.922× | 1.015× | 1.068× | 1.000× |
| `boolcase` | Check true, false and null separately in the compact reader | 40 | 3 | 1.084× | 1.008× | 1.015× | 1.196× | 1.021× |
| `justscan` | Keep the quoted string loop out of line | 40 | 3 | 1.132× | 0.901× | 1.014× | 1.122× | 1.000× |
| `keyloop` | Check printable key bytes one at a time | 40 | 3 | 0.987× | 0.783× | 1.026× | 1.119× | 0.987× |
| `keytab` | Check single key bytes with a table | 40 | 3 | 0.999× | 0.902× | 0.983× | 0.997× | 0.983× |
| `numhot` | Scan numbers separately from other scalars | 40 | 3 | 1.032× | 0.975× | 1.007× | 1.120× | 1.007× |
| `numview` | Inline integer projection only | 40 | 3 | 1.037× | 1.000× | 1.067× | 1.122× | 1.023× |
| `smallnum` | Return early on an integer delimiter | 40 | 3 | 1.018× | 0.924× | 1.091× | 1.204× | 0.995× |
| `textcase` | Select strings in the compact reader | 40 | 3 | 0.990× | 0.923× | 0.976× | 1.016× | 0.976× |
| `textcase_boolcase` | Select strings, booleans and null in the compact reader | 40 | 3 | 1.095× | 0.956× | 1.013× | 1.125× | 0.985× |
| `keywords` | Use shared keyword checks for true, false and null | 45 | 3 | 0.956× | 0.939× | 1.052× | 0.987× | 0.967× |
| `lite` | Check the leading digit once before scanning the rest | 45 | 3 | 0.924× | 0.991× | 1.007× | 1.004× | 0.994× |
| `method` | Call the number scanner directly on digit prefixes | 45 | 3 | 1.072× | 0.976× | 0.988× | 1.067× | 0.990× |
| `nopair_boolcase` | Slice comparison and direct boolean and null checks | 45 | 3 | 1.014× | 0.971× | 0.929× | 0.888× | 0.970× |
| `nopair_keywords` | Slice comparison and shared keyword checks | 45 | 3 | 1.168× | 0.922× | 0.970× | 0.952× | 0.954× |
| `nopair_lite` | Slice comparison and one leading digit check | 45 | 3 | 1.124× | 0.975× | 0.984× | 0.900× | 0.990× |
| `nopair_longer` | Use two word comparisons on heap literals up to sixteen bytes | 45 | 3 | 0.982× | 0.865× | 0.970× | 1.040× | 0.955× |
| `nopair_numget` | Slice comparison and inline integer lookup on compact records | 45 | 3 | 1.176× | 1.006× | 0.974× | 0.989× | 1.012× |
| `nopair_numview` | Slice comparison and inline integer projection | 45 | 3 | 1.131× | 0.936× | 1.004× | 1.013× | 1.002× |
| `numget` | Inline integer lookup on compact records | 45 | 3 | 1.100× | 0.911× | 1.039× | 1.165× | 1.023× |

I then built the three most promising variants into the complete CLI.
This [command comparison](results/json-isolation-cli.csv) used 22 MB,
three repeats and the same six commands on CPU 3. Each cell in the
table is the median speedup across the six commands on that input,
again relative to `comparison`.

| Input | Separate keyword checks | Slice comparison | Slice comparison and integer lookup |
| --- | ---: | ---: | ---: |
| unique | 1.027× | 1.020× | 1.034× |
| numbers | 0.987× | 1.001× | 1.039× |
| wide | 0.985× | 0.917× | 0.909× |
| deep | 1.000× | 1.021× | 1.021× |
| flat | 1.000× | 0.994× | 1.007× |
| pairs | 1.024× | 1.022× | 1.035× |
| optional | 1.033× | 1.031× | 1.045× |
| decimals | 1.044× | 1.039× | 1.037× |
| escaped-events | 1.025× | 1.024× | 1.022× |
| spaced | 1.025× | 1.015× | 1.018× |
| log | 0.987× | 0.993× | 0.985× |
| mixed | 1.001× | 0.990× | 1.000× |

Across those 72 command and input combinations the three variants
improved median throughput by 0.8%, 0.4% and 1.5%, respectively. A
five-run repeat at 80 MB covered grep, xform, collate and tocsv on
wide, numbers, unique, mixed and optional. The median throughput ratios
were 0.999×, 1.007× and 1.013×. Both variants using slice comparison
lost about 20% on wide tocsv and 11% on wide grep. The separate keyword
checks duplicated validation, improved ten of the 20 cells and lost
4% on wide tocsv. I kept the shared scanner and two-word comparison.
They preserve the gains on wide rows and address the irregular CSV
regression with a single set of scalar rules.

</details>

<details>
<summary>Can the compact reader do better on changing keys?</summary>

After integrating PR 127, the [reader at
`836b00b0`](results/json-pre-reuse.csv) reached 2.03× on
unique and 2.06× on pairs against master. These were the smallest margins
on enterprise. A new key on each line makes the parser spend most of its
time in the compact reader. I tried smaller field buffers, a different
initializer for unused slots and checking up to 16 bytes before dispatching
to a longer string scan.

The [parser trials](results/json-compact-trials.csv) ran on CPU 3.
Each trial shuffled the order of the binaries. `original` is the master
control and `as_is` is the reader at `836b00b0`. The table gives throughput
relative to `as_is` on six inputs, followed by the median across all
inputs in that series.

* `survey` used 13 inputs, five runs and 40 MB. `inline08` and `inline12`
  reduced the stack array from 16 to eight or twelve fields. `key`
  checked a second eight-byte word for plain text, including keys.
  `both` also did that for strings that can contain escapes. `lean`
  gave unused fields a string tag so the compiler could initialize two
  eight-byte halves with a single wide store. A `12` suffix combines
  the change with twelve slots.
* `slot` used eight inputs, five runs and 90 MB. `slot` uses the same
  initializer in a named constant. `slotboth` adds the second word.
* `twoparts` used 14 inputs, three runs and 45 MB. `slotloop` implements
  the two checks as a loop. `slotunroll` calls the same helper twice.

| Series / variant | Unique | Pairs | Optional | Events | Wide | Numbers | Median |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| survey / inline08 | 1.135× | 1.145× | 0.999× | 0.582× | 0.945× | 1.022× | 0.961× |
| survey / inline12 | 1.054× | 1.065× | 0.999× | 1.007× | 0.859× | 0.922× | 0.999× |
| survey / key | 1.020× | 1.018× | 0.971× | 0.943× | 0.898× | 0.971× | 0.967× |
| survey / both | 1.129× | 1.131× | 1.077× | 1.057× | 0.921× | 0.948× | 1.002× |
| survey / key12 | 1.167× | 1.175× | 1.092× | 1.100× | 0.909× | 0.988× | 0.993× |
| survey / both12 | 1.086× | 1.087× | 1.053× | 0.987× | 0.938× | 0.937× | 1.003× |
| survey / lean | 1.097× | 1.109× | 1.087× | 1.066× | 0.973× | 1.058× | 1.006× |
| survey / lean12 | 1.130× | 1.129× | 1.142× | 1.121× | 1.022× | 0.981× | 1.023× |
| slot / slot | 1.097× | 1.113× | 1.075× | 1.058× | 0.970× | 1.038× | 1.048× |
| slot / slotboth | 1.155× | 1.150× | 1.093× | 1.079× | 0.878× | 0.882× | 1.035× |
| twoparts / slot | 1.101× | 1.120× | 1.094× | 1.049× | 0.976× | 1.034× | 1.039× |
| twoparts / slotloop | 1.139× | 1.106× | 1.121× | 1.031× | 1.028× | 1.054× | 1.033× |
| twoparts / slotunroll | 1.144× | 1.163× | 1.098× | 1.079× | 0.889× | 0.879× | 1.005× |

A fourth series (`width`) used three 22 MB runs. It started with unique
and appended `"f0":0`, `"f1":1` and so on until each row had the
indicated number of keys. Exceeding the inline capacity sends every row
through a separate index. With nine fields the eight-slot version
delivered 0.57× the throughput of the 16-slot reader. With thirteen
fields the twelve-slot version with the new initializer delivered 0.63×.
I kept sixteen slots.

The [command trials](results/json-compact-cli.csv) repeated each of
six commands three times on CPU 3 with 26 MB of input, again shuffling
the order of the three builds. Each cell gives the median throughput
ratio across the six commands against `836b00b0`.

| Input | 16 zeroed slots | 16 zeroed slots and two word loop |
| --- | ---: | ---: |
| unique | 0.993× | 1.019× |
| pairs | 0.990× | 1.013× |
| optional | 0.979× | 1.005× |
| events | 0.991× | 0.991× |
| wide | 1.025× | 0.966× |
| wide-events | 1.004× | 0.979× |
| numbers | 0.977× | 0.970× |
| flat | 0.999× | 0.999× |
| mixed | 1.006× | 1.015× |
| strings | 0.999× | 0.993× |
| decimals | 0.978× | 1.001× |
| spaced | 0.984× | 0.995× |

Both variants improved 30 of 72 command and input combinations.
The median ratios were 0.997× for the initializer and 0.995× with
the extra word. The first lost 8% on numeric xform. The second lost
7% on collate over events. I dropped both and tested reusing the slots
across records instead.

</details>

<details>
<summary>Reusing field offsets across records</summary>

A changing layout still needs a place to keep key and value offsets until
the command finishes reading the row. I tried keeping the space for 16
offsets and the bounded overflow vector with the cache. A standalone
call can still own its storage.

The `reuse` and `memory` series in the [same parser
trials](results/json-compact-trials.csv) each used 14 inputs with three
runs per binary at 42 MB on CPU 3. These ratios again use `836b00b0` as
the denominator. On the shortest runs the control fluctuated. For
example, its median for unique was 1.99× master in the memory series,
compared with 2.03× at 1 GB.

* `reuse` stores the offsets directly in the worker. `loop` also checks
  up to two words of each short string. `force` asks the compiler to
  inline the compact reader.
* `box` allocates the offsets when creating the worker. `lazy` defers
  allocation until the first compact record. `outline` keeps the
  compact reader out of the main loop by disabling inlining on that
  method. `match` forces the layout comparison inline. `split` moves
  that comparison out of line instead.

| Variant | Unique | Pairs | Optional | Flat | Wide | Numbers | Median |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| reuse | 1.191× | 1.180× | 1.119× | 0.996× | 0.946× | 0.912× | 1.027× |
| reuseloop | 1.220× | 1.226× | 1.116× | 1.001× | 0.923× | 0.907× | 1.030× |
| reuseforce | 1.193× | 1.178× | 1.119× | 0.993× | 0.940× | 0.912× | 1.027× |
| reuseloopforce | 1.222× | 1.228× | 1.115× | 0.999× | 0.917× | 0.909× | 1.009× |
| reusebox | 1.242× | 1.240× | 1.190× | 1.000× | 0.865× | 0.899× | 1.002× |
| reuselazy | 1.223× | 1.209× | 1.140× | 1.052× | 0.966× | 1.059× | 1.056× |
| reuseoutline | 1.074× | 1.089× | 1.051× | 1.086× | 1.131× | 1.113× | 1.044× |
| reuseboxoutline | 1.119× | 1.089× | 1.068× | 1.081× | 1.103× | 1.082× | 1.051× |
| reuselazyoutline | 1.090× | 1.089× | 1.047× | 1.086× | 1.133× | 1.076× | 1.059× |
| reusematch | 1.187× | 1.173× | 1.119× | 0.991× | 0.947× | 0.910× | 1.021× |
| reusesplit | 1.270× | 1.259× | 1.172× | 0.948× | 0.874× | 0.952× | 1.042× |

The [command trials](results/json-compact-cli.csv) compared
`reuselazy` and `reuseoutline` against the earlier reader, then
repeated the comparison with `reuselazyoutline` and `reuseboxoutline`.
Each used three shuffled trials at 26 MB on CPU 3. The cells give the
median throughput ratios across the six commands.

| Input | Lazy allocation | Separate function | Lazy and separate | Eager and separate |
| --- | ---: | ---: | ---: | ---: |
| unique | 1.036× | 1.007× | 1.010× | 1.001× |
| pairs | 1.043× | 1.012× | 1.012× | 1.001× |
| optional | 1.018× | 0.980× | 1.003× | 0.973× |
| events | 1.025× | 0.977× | 0.988× | 0.961× |
| wide | 0.954× | 1.005× | 1.082× | 1.094× |
| wide-events | 1.003× | 0.984× | 1.002× | 0.976× |
| numbers | 0.948× | 0.984× | 1.030× | 1.019× |
| flat | 0.988× | 1.021× | 1.024× | 1.024× |
| mixed | 0.982× | 1.029× | 1.026× | 1.024× |
| strings | 0.991× | 0.999× | 0.999× | 0.999× |
| decimals | 1.013× | 0.969× | 0.994× | 0.964× |
| spaced | 1.004× | 0.970× | 0.963× | 0.951× |
| deep | 0.969× | 0.998× | 1.006× | 1.017× |
| long | 1.010× | 0.994× | 0.994× | 1.002× |
| log | 0.994× | 1.014× | 1.006× | 1.018× |

The four versions improved 45, 42, 51 and 44 of 90 command cases.
Their median ratios were 1.000×, 0.998×, 1.003× and 1.000×. I chose
`reuselazyoutline` for its parser gains. Its median parser ratio across
the 14 inputs was 1.059×. It improved unique and pairs by 9% and wide
by 13%. The worker allocates the array on the first fallback and
allocates a vector only on overflow.

The small difference across commands hides a tradeoff. Compared with
the preceding prototype, wide eval and tocsv gained 13% and numeric
tocsv gained 12%. Collate on mixed lost 9% and tocsv on spaced and
events lost 7%. The full-size runs above compare the selected build
with master.

The [earlier 1 GB runs](results/json-pre-reuse.csv) cover all 20
parser inputs and the first 54 command cases. Comparing speedups over
each run's own master control, 15 parser medians and 39 command medians
improved. The median ratio of those speedups was 1.052× for parsing
and 1.014× for commands. The largest parser gain was on wide (19.16×
to 21.56×) and the largest loss was on wide-events (7.57× to 6.96×).
Long lines had the largest command losses, including collate (3.61×
to 2.79×), tocsv (6.64× to 5.35×) and eval (1.38× to 1.17×). These two
runs were at different times on a shared host. Even the unchanged
control used 27% more CPU to parse long lines in the earlier run.
The shuffled experiments above provide a closer comparison between
prototypes.

</details>
