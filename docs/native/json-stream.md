# Native JSONL benchmark

Use a full clone on Linux. The log fixture needs the parents of
`405f7d6d`. Run at the checkout root with Python 3.10+, Rust, GCC, G++
and curl. The four reference readers are benchmark dependencies only.
Select a CPU in the process affinity mask.

```sh
export CARGO_BUILD_JOBS=2
cargo build --locked --release --manifest-path native/Cargo.toml --bin recs --example parse
bash native/bench/parsers/build.sh
python3 native/bench/json_stream.py --cpu 3 --bytes 5000000 --runs 1 --output smoke.csv
python3 native/bench/json_stream.py --cpu 3 --runs 3 --output baseline.csv
python3 native/bench/json_stream.py --cpu 3 --runs 3 --copies 10 --shapes mixed --cases stream,grep --output ten.csv
```

The [driver](../../native/bench/json_stream.py) reuses command lines from
[run.py](../../native/bench/run.py). A temporary file holds one dataset
at a time. Allow space for the 1 GB input and external sort runs.
Use `--shapes flat,mixed,unique` to isolate layout reuse, or
`--cases stream,grep,xform,eval,collate,sort,tocsv` to repeat just the
native cases. Override `--recs` and `--parser` to test saved binaries.
The digest covers one file. Sizes, row counts and sums include all copies.

## What the timing covers

* Each reader loads the same bytes and splits at LF before starting
  the clocks. It warms up on at most 128 lines. Each measured pass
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
  the padded file. The references have different number and duplicate
  key policies. Checksums exercise lookup, not behavioral parity.
* Command timings include startup, framing, computation, serialization,
  spills and writes to the null device. Linux wait4 supplies user plus
  system CPU. Each command must succeed and report only the Rust engine.
  Rayon uses one thread, pinned along with the main thread. The default
  XS profile is explicit. For 10 GB, the in-memory reader traverses the
  entire 1 GB file ten times per trial. One grep process consumes all ten
  copies as a continuous pipe. Only grep's CPU is charged. The producer
  and pipe can affect wall time.
* Each file ends at the first full record at or above one billion bytes.
  The flat case has four fields. Wide adds 128 keys. Deep nests 24
  object/array pairs. Strings contain literal multilingual text, emoji,
  quotes, backslashes and escaped controls. Numbers mix 120 integer,
  decimal and exponent tokens. Long has a string over 1 MiB. Log replays
  the 828 real commit and merge messages through the pinned revision,
  with hash, month, byte length, subject, timestamp, parents and optional
  body and merge fields. Mixed cycles four layouts. Unique varies a late
  field name on **every line**, including across block boundaries.
