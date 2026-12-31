# Using more than one core

Every native command accepts `-j N` (`--jobs N`) and uses at most N threads.
Without it the limit is every CPU the process may use. The output, the
diagnostics and the exit status are the same bytes for every N.

## What a core buys

Measured on a six-core Intel Core i5-9500 with 30 GB of memory, with the
binary of commit `55881ecf`. Later commits change tests and documents only.
**Other jobs were building on the machine the whole time.** The `Load`
column is the one-minute load average while the row was measured, the
measured command included. An idle machine would show 1 for `-j 1` and at
most 6 for all cores, so a row at 10 or more had about half of the machine.
The wall times therefore understate what an idle machine gives, and CPU
seconds are the number to trust. [The comparison with Perl and
TypeScript](comparison.md) repeats the 1 GB tables on an idle machine. Wall times are the fastest of two or
three runs, in seconds. The `Before` columns of the shapes table and the
10 GB table are one run each. Every cell of the 1 GB tables produced the
same SHA-256 of the output at every thread count. The 10 GB runs were not
hashed.

Columns: `Before` is the build this branch started from, on one thread and
on all cores. `Pool on 1` is `-j 1` forced through the splitting and
reassembly code, so its distance from `-j 1` is what splitting and
recombining cost. `Gain` is `-j 1` over all six. `Per core` is that gain
divided by six. `MiB` is peak resident memory. Its floor of 14 to 19 MiB
is partly the harness: it started each process straight from Python, and
a child reports at least the resident set of the process that forked it.
Started through GNU `time`, release v0.1.15 holds 11 MiB on one thread.

### 1 GB of mixed JSON lines (CSV for `fromcsv` and `fromsplit`), regular file

| Command | Before, 1 | Before, all | `-j 1` | Pool on 1 | `-j 2` | `-j 4` | All 6 | Gain | Per core | CPU s, 1 to all | MiB, 1 to all | Load |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `grep` | 8.2 | 2.8 | 8.3 | 8.3 | 4.2 | 2.8 | 2.8 | 3.0x | 50% | 8.3 to 9.2 | 16 to 32 | 6 to 7 |
| `xform` | 12.0 | 4.3 | 11.3 | 11.5 | 6.3 | 4.9 | 4.6 | 2.5x | 41% | 11.3 to 13.0 | 18 to 49 | 7 to 8 |
| `eval` | 8.2 | 5.3 | 7.6 | 8.0 | 4.2 | 2.8 | 2.6 | 2.9x | 49% | 7.7 to 8.6 | 18 to 25 | 7 to 9 |
| `tocsv` | 10.2 | 6.2 | 7.7 | 8.2 | 4.5 | 2.5 | 3.0 | 2.5x | 42% | 7.8 to 9.0 | 18 to 29 | 9 to 10 |
| `fromcsv` | 2.1 | 1.4 | 2.0 | 2.7 | 1.4 | 0.7 | 0.8 | 2.3x | 39% | 2.0 to 2.5 | 18 to 49 | 10 to 10 |
| `fromsplit` | 2.0 | 1.3 | 1.9 | 1.9 | 1.1 | 1.3 | 0.7 | 2.6x | 44% | 1.9 to 2.4 | 18 to 49 | 9 to 10 |
| `join` | 16.5 | 4.4 | 15.4 | 15.8 | 8.2 | 6.5 | 5.3 | 2.9x | 49% | 15.3 to 17.0 | 18 to 42 | 7 to 10 |
| `sort, number` | 13.5 | 12.9 | 13.0 | 12.9 | 7.8 | 5.2 | 5.4 | 2.4x | 40% | 12.9 to 13.2 | 78 to 89 | 6 to 9 |
| `sort, text` | 17.1 | 15.9 | 16.8 | 17.1 | 9.8 | 6.9 | 7.4 | 2.3x | 38% | 16.9 to 16.2 | 79 to 95 | 6 to 7 |
| `collate` | 11.1 | 7.1 | 8.7 | 8.8 | 5.3 | 3.3 | 3.0 | 2.9x | 48% | 8.7 to 11.2 | 18 to 63 | 7 to 8 |
| `collate, 2 keys` | 11.6 | 7.5 | 11.6 | 10.4 | 6.2 | 3.9 | 4.0 | 2.9x | 49% | 11.6 to 12.4 | 18 to 65 | 5 to 8 |
| `multiplex` | 10.8 | 6.4 | 7.4 | 7.6 | 4.3 | 2.7 | 3.1 | 2.4x | 40% | 7.4 to 9.3 | 16 to 61 | 8 to 11 |
| `totable` | 14.2 | 17.0 | 10.4 | 10.9 | 7.1 | 6.0 | 6.5 | 1.6x | 27% | 10.5 to 13.6 | 19 to 80 | 6 to 9 |

### The same through a pipe (`cat file | recs ...`)

| Command | Before, 1 | Before, all | `-j 1` | Pool on 1 | `-j 2` | `-j 4` | All 6 | Gain | Per core | CPU s, 1 to all | MiB, 1 to all | Load |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `grep` | 8.9 | 3.2 | 8.3 | 8.2 | 4.2 | 2.2 | 2.0 | 4.1x | 69% | 8.2 to 9.0 | 16 to 18 | 6 to 8 |
| `xform` | 12.3 | 3.8 | 11.5 | 11.2 | 5.8 | 3.0 | 2.7 | 4.3x | 72% | 11.7 to 12.7 | 18 to 21 | 5 to 7 |
| `tocsv` | 9.0 | 4.2 | 8.0 | 8.2 | 4.1 | 2.1 | 2.0 | 3.9x | 65% | 8.0 to 8.6 | 18 to 18 | 5 to 7 |
| `fromcsv` | 2.6 | 1.2 | 1.9 | 1.9 | 1.0 | 0.5 | 0.5 | 3.8x | 64% | 1.9 to 2.2 | 18 to 22 | 5 to 6 |
| `sort, number` | 13.2 | 13.3 | 12.6 | 12.9 | 7.6 | 5.9 | 5.1 | 2.5x | 41% | 12.6 to 13.5 | 77 to 89 | 5 to 7 |
| `collate` | 11.5 | 8.7 | 10.2 | 10.8 | 6.4 | 4.7 | 4.8 | 2.1x | 35% | 10.0 to 11.9 | 17 to 69 | 9 to 11 |
| `totable` | 12.6 | 13.3 | 12.5 | 13.5 | 8.6 | 8.1 | 5.8 | 2.2x | 36% | 11.7 to 13.4 | 18 to 73 | 12 to 15 |
| `chain` | 10.3 | 3.5 | 11.5 | 10.3 | 5.6 | 4.2 | 3.6 | 3.2x | 53% | 10.3 to 10.6 | 18 to 18 | 9 to 13 |

### What the tables say

* **Splitting and recombining cost little.** Over the 30 cells that have a
  `Pool on 1` run, its CPU time is between 7% below and 6% above `-j 1`,
  with a median of 1.5% above. The limit on the gain is the work that
  stays on one thread, not the reassembly.
* **`-j 1` is not slower than the build before.** Its CPU time is equal or
  lower in every cell of these two tables, by up to 25%. Fastest of five
  interleaved runs on 200 MB, in CPU seconds before and now: `collate` on
  two keys 2.41 and 2.41, `collate` on one key 2.12 and 1.79, `totable`
  2.45 and 2.10, `sort` 2.60 and 2.56. On the shapes below, measured at
  higher load, `grep -j 1` is between 8% below and 6% above the build
  before. The exception is `long`, a few very long records: 0.34 CPU
  seconds against 0.24.
* **Commands that handle each record alone gain most**: `grep`, `xform`,
  `eval`, `tocsv`, `fromcsv`, `fromsplit`, `join` and a `chain` of them.
  2.3 to 3.0 times from a file at load 6 to 10, and 3.8 to 4.3 times
  through a pipe at load 5 to 8 (`chain` 3.2 times at load 9 to 13). Total
  CPU rises by 0% to 15% on JSON and by 16% to 27% on CSV input, where
  half a second is added to two. The `long` shape is the exception: 0.3
  CPU seconds become 0.6.
* **`sort` gains 1.0 to 3.5 times, depending on the record size.** Only
  parsing and key extraction run on the pool. Ordering each run, writing
  it and the final merge stay on the main thread. With records of about 50
  bytes (`flat` and `mixed` below) that serial part is half of the work.
  At 1 GB under load six cores gain nothing on `flat` and 1.2 times on
  `mixed`, and on a quieter 100 MB run 1.5 and 1.2 times. Where parsing
  dominates (`wide`, `numbers`, `log`) the gain is 2.6 to 3.5 times. Total
  CPU rises by 7% or less, except on `long` (16%, which is 0.2 seconds),
  and the worst cell equals `-j 1`, so `sort` uses the pool by default.
  See the follow-ups.
* **`collate`, `multiplex` and `totable` gain 1.3 to 2.9 times and cost
  the most.** Workers parse and the main thread aggregates, so rows built
  on one core are read on another. Total CPU rises by 7% to 32% and peak
  memory by 9 to 140 MiB, the decoded rows of at most twelve pieces.
  `totable` is the weakest: 1.6 to 2.2 times for 15% to 30% more CPU.
* **Before this change** the stream commands already used all cores, with
  `RAYON_NUM_THREADS` as the only limit. On all cores from a file, `grep`
  took 2.8 seconds then and takes 2.8 now, `eval` 5.3 and 2.6, `tocsv`
  6.2 and 3.0, `fromcsv` 1.4 and 0.8. `collate` and `multiplex` gained
  about 1.6 times then, `sort` did not gain (13.5 and 12.9 seconds), and
  `totable` was slower on all cores than on one (14.2 and 17.0).
* **Two cells of the first table are slower on all cores than before:**
  `join` (4.4 seconds then, 5.3 now) and `xform` (4.3 and 4.6). Those rows
  were measured half an hour apart at different load. Measured back to
  back on 400 MB, twice, fastest of four runs each, `join` takes 2.6 and
  2.3 seconds before and 1.9 and 2.2 now, and `xform` 2.1 and 1.9 before
  and 1.6 and 1.5 now, for the same CPU time. So the difference in the
  table is the load on the machine.
* **Nothing is slower than `-j 1` by default.** No command was left on one
  thread because of these numbers. The three results closest to "not
  worth it" are `sort` on short records, `totable`, and `collate` on the
  `unique` shape (1.3 times for 32% more CPU). `-j 1` or `RECS_THREADS=1`
  turns the pool off for any of them.

### Nine 1 GB JSON shapes, `grep '{{value}} > 49'`, regular file

The shapes are those of `native/bench/json_stream.py` on the parser
branch. This series and the next ran at load 6 to 20, so compare
CPU seconds.

| Shape | Before, 1 | Before, all | `-j 1` | Pool on 1 | `-j 2` | `-j 4` | All 6 | Gain | Per core | CPU s, 1 to all | MiB, 1 to all | Load |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `flat` | 6.8 | 3.8 | 9.3 | 8.8 | 5.9 | 3.4 | 2.6 | 3.6x | 59% | 6.5 to 6.5 | 14 to 32 | 17 to 19 |
| `wide` | 13.7 | 8.1 | 18.5 | 17.2 | 12.8 | 8.9 | 6.0 | 3.1x | 52% | 13.9 to 14.0 | 14 to 37 | 16 to 20 |
| `deep` | 13.8 | 6.6 | 15.7 | 19.0 | 8.5 | 4.2 | 4.5 | 3.5x | 58% | 10.1 to 10.7 | 14 to 34 | 17 to 19 |
| `strings` | 4.5 | 2.7 | 4.5 | 5.2 | 3.3 | 3.1 | 2.4 | 1.9x | 31% | 3.9 to 4.2 | 14 to 32 | 16 to 18 |
| `numbers` | 22.6 | 12.3 | 26.5 | 26.0 | 12.3 | 9.0 | 6.9 | 3.8x | 64% | 21.8 to 21.8 | 14 to 31 | 13 to 18 |
| `long` | 1.3 | 0.8 | 0.5 | 0.4 | 0.4 | 0.4 | 0.5 | 1.1x | 19% | 0.3 to 0.6 | 14 to 52 | 14 to 15 |
| `log` | 6.9 | 4.0 | 6.6 | 6.8 | 3.4 | 2.5 | 2.2 | 3.0x | 51% | 6.0 to 6.1 | 14 to 46 | 12 to 14 |
| `mixed` | 8.8 | 5.2 | 7.1 | 7.1 | 3.6 | 2.4 | 1.9 | 3.7x | 61% | 7.0 to 7.2 | 14 to 31 | 10 to 13 |
| `unique` | 6.7 | 5.0 | 5.8 | 5.8 | 3.0 | 1.8 | 1.4 | 4.1x | 69% | 5.7 to 5.8 | 14 to 32 | 9 to 10 |

`strings` and `long` are bound by memory traffic and by a few very long
records: `long` has too little work to share.

### `sort -k value=n` and `collate -k team -a count -a sum,value -a max,value` on the shapes

| Shape, command | `-j 1` | All 6 | Gain | Per core | CPU s, 1 to all | MiB, 1 to all | Load |
| --- | --- | --- | --- | --- | --- | --- | --- |
| flat, sort | 16.4 | 16.7 | 1.0x | 16% | 15.9 to 17.0 | 81 to 98 | 10 to 10 |
| flat, collate | 20.3 | 10.7 | 1.9x | 32% | 17.6 to 20.3 | 14 to 118 | 13 to 14 |
| wide, sort | 17.9 | 6.9 | 2.6x | 43% | 15.9 to 15.7 | 74 to 84 | 12 to 15 |
| wide, collate | 14.6 | 7.2 | 2.0x | 34% | 12.1 to 13.4 | 14 to 70 | 14 to 15 |
| deep, sort | 16.0 | 7.9 | 2.0x | 34% | 13.1 to 13.0 | 75 to 85 | 16 to 17 |
| deep, collate | 12.5 | 6.8 | 1.8x | 31% | 11.5 to 15.0 | 14 to 153 | 13 to 16 |
| strings, sort | 5.8 | 2.7 | 2.1x | 36% | 6.0 to 5.6 | 74 to 84 | 11 to 13 |
| strings, collate | 3.6 | 1.7 | 2.1x | 35% | 3.5 to 4.0 | 14 to 23 | 10 to 11 |
| numbers, sort | 35.2 | 10.1 | 3.5x | 58% | 34.8 to 36.5 | 75 to 84 | 7 to 10 |
| numbers, collate | 7.4 | 3.7 | 2.0x | 34% | 7.0 to 7.9 | 14 to 45 | 8 to 9 |
| long, sort | 1.9 | 1.4 | 1.3x | 22% | 1.2 to 1.4 | 74 to 119 | 10 to 10 |
| long, collate | 0.7 | 0.4 | 1.6x | 26% | 0.7 to 0.8 | 14 to 60 | 10 to 10 |
| log, sort | 11.3 | 3.6 | 3.1x | 52% | 10.2 to 8.1 | 76 to 91 | 9 to 10 |
| log, collate | 7.5 | 3.8 | 1.9x | 32% | 6.7 to 7.8 | 14 to 51 | 10 to 10 |
| mixed, sort | 19.7 | 16.7 | 1.2x | 20% | 17.0 to 17.6 | 81 to 97 | 10 to 12 |
| mixed, collate | 21.0 | 7.8 | 2.7x | 45% | 18.8 to 20.6 | 14 to 135 | 11 to 14 |
| unique, sort | 10.3 | 6.6 | 1.6x | 26% | 10.4 to 11.1 | 82 to 96 | 7 to 9 |
| unique, collate | 12.4 | 9.4 | 1.3x | 22% | 12.4 to 16.3 | 14 to 92 | 6 to 6 |

### 10 GB of mixed JSON lines, regular file, one run each

| Command | `-j 1` | All 6 | Gain | Per core | CPU s, 1 to all | MiB, 1 to all | Load |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `grep` | 98.1 | 40.1 | 2.4x | 41% | 86.1 to 94.0 | 16 to 31 | 10 to 18 |
| `tocsv` | 116.4 | 57.2 | 2.0x | 34% | 84.4 to 90.3 | 17 to 28 | 13 to 14 |
| `sort, number` | 505.9 | 367.3 | 1.4x | 23% | 187.5 to 173.3 | 77 to 89 | 11 to 17 |
| `collate` | 170.6 | 88.9 | 1.9x | 32% | 104.2 to 120.7 | 17 to 70 | 14 to 15 |

The 10 GB `sort` is bound by the disk: it writes 10 GB of runs and reads
them back, and CPU time is 37% of its wall time on one thread. Its runs
went to a disk directory through `TMPDIR`. The default temporary directory
on this machine is memory.

### Small inputs

Average over `grep`, `sort`, `collate` and `tocsv`, from a file and through
a pipe, fastest of 12 to 40 runs, in milliseconds, at load 13:

| Input | `-j 1` | Default | Pool forced |
| --- | --- | --- | --- |
| 64 KiB | 5.0 | 4.8 | 6.1 |
| 256 KiB | 6.7 | 7.2 | 8.9 |
| 1 MiB | 14.5 | 14.3 | 12.8 |
| 2 MiB | 24.9 | 22.4 | 17.9 |
| 4 MiB | 49.1 | 38.9 | 34.6 |
| 8 MiB | 104.6 | 64.1 | 54.9 |
| 16 MiB | 192.2 | 96.8 | 97.0 |
| 64 MiB | 700.6 | 310.4 | 294.2 |

Starting the pool costs one to two milliseconds, which is a loss up to
about 256 KiB and a gain from about 1 MiB. So the default starts no thread until
1 MiB of input has been processed, and below that it runs the same code as
`-j 1`: the differences in the first two rows are noise. A test counts the
threads of the process to hold this.

### Commands that stay on one thread, 200 MB

| Command | `-j 1` | All 6 | Gain | Per core | CPU s, 1 to all | MiB, 1 to all | Load |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `tojsonarray` | 0.1 | 0.1 | 1.1x | 19% | 0.1 to 0.1 | 17 to 17 | 9 to 9 |
| `toptable` | 2.5 | 2.5 | 1.0x | 17% | 2.5 to 2.5 | 1493 to 1492 | 8 to 9 |
| `tohtml` | 1.8 | 1.9 | 0.9x | 16% | 1.8 to 1.8 | 17 to 18 | 8 to 8 |
| `topn` | 1.3 | 1.3 | 1.0x | 16% | 1.3 to 1.3 | 18 to 18 | 8 to 8 |
| `flatten` | 2.2 | 2.2 | 1.0x | 17% | 2.1 to 2.2 | 18 to 18 | 8 to 8 |
| `annotate` | 2.3 | 2.3 | 1.0x | 17% | 2.3 to 2.2 | 18 to 18 | 8 to 8 |
| `delta` | 2.0 | 2.0 | 1.0x | 17% | 2.0 to 2.0 | 18 to 18 | 8 to 8 |
| `decollate` | 11.5 | 11.1 | 1.0x | 17% | 11.3 to 11.2 | 18 to 18 | 8 to 9 |
| `fromre` | 2.2 | 2.0 | 1.1x | 18% | 2.1 to 2.0 | 19 to 19 | 9 to 9 |
| `normalizetime` | 2.7 | 3.5 | 0.8x | 13% | 2.4 to 2.3 | 17 to 18 | 14 to 15 |
| `stream2table` | 7.8 | 6.7 | 1.2x | 19% | 3.4 to 3.5 | 1547 to 1548 | 14 to 17 |

### On top of the faster JSON parser

On one thread the parser branch (`recs-json-2x`) makes `grep`, `xform`,
`tocsv` and `collate` on one key 2.8 to 3.7 times cheaper in CPU time, and
`sort` 1.6 to 1.9 times. `fromcsv` and `totable` do not change. `collate`
on two keys measured 15% more CPU in this table and 4% less in five
interleaved 200 MB runs, so it does not change either. Cheaper parsing
leaves less for the pool to share. A trial
merge of both branches passes the unit tests of both, the thread suite and
the Perl comparison on the pool. 1 GB of mixed JSON lines, regular file:

| Command | This branch `-j 1` | With the parser `-j 1` | `-j 2` | `-j 4` | All 6 | Gain | CPU s, 1 to all |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `grep` | 8.3 | 2.9 | 1.4 | 0.8 | 0.7 | 4.1x | 2.9 to 3.1 |
| `xform` | 11.3 | 4.1 | 2.1 | 1.2 | 1.3 | 3.1x | 4.1 to 4.8 |
| `tocsv` | 7.7 | 2.1 | 1.1 | 0.7 | 0.6 | 3.3x | 2.1 to 2.4 |
| `fromcsv` | 2.0 | 1.9 | 1.0 | 0.6 | 0.7 | 2.8x | 1.9 to 2.4 |
| `sort, number` | 13.0 | 6.7 | 4.8 | 4.6 | 4.6 | 1.5x | 6.8 to 7.9 |
| `sort, text` | 16.8 | 10.9 | 9.2 | 8.7 | 8.7 | 1.3x | 10.4 to 10.9 |
| `collate` | 8.7 | 2.4 | 1.4 | 1.0 | 1.1 | 2.3x | 2.4 to 2.9 |
| `collate, 2 keys` | 11.6 | 13.5 | 6.4 | 5.2 | 5.1 | 2.6x | 13.4 to 12.8 |
| `totable` | 10.4 | 10.0 | 6.4 | 4.2 | 4.9 | 2.0x | 10.0 to 12.1 |

With the parser, `grep` and `tocsv` still gain three to four times. `sort`
drops to 1.3 to 1.5 times, because ordering and merging are now most of
its work, and `collate` on one key takes a second on four threads. The
parallel `sort` follow-up below matters more after the parser lands.

The rows of every table are in [`results/cores.csv`](results/cores.csv),
except the small-input table. The 100, 200 and 400 MB comparisons quoted
in the text were run by hand and are not in it.

## The switch

```
recs sort -j 4 -k value=n big.json
recs grep --jobs 2 '{{value}} > 49' big.json
cat big.json | recs collate -j 1 -k team -a count
```

* `-j N`, `--jobs N`, `-jN` and `--jobs=N` are the same. N counts every
  thread of the process, the main one included. `-j 1` starts no thread at
  all. `-j 0` means no limit, whatever the environment says. A count that
  is not a whole number ends the command with status 2.
* With no `-j` the limit is the number of CPUs available to the process:
  the affinity mask (`taskset`) and, on Linux, a cgroup CPU quota are
  respected. `RECS_THREADS=N` sets the same limit from the environment and
  `-j` overrides it. `RAYON_NUM_THREADS`, which earlier builds read, still
  works when neither is given.
* The switch belongs with the command's options, before the first operand.
  In `recs chain` and `recs multiplex` it may follow either the outer
  command or an inner one. The smallest count given applies to the whole
  process. A chain stage that is another program keeps its words: in
  `recs chain recs-grep '{{a}}' '|' jq -j .a` the `-j` belongs to `jq`.
  So does the `-j` of a TypeScript plugin.
* No Perl or TypeScript command has a `-j` or `--jobs` option, or any option
  that starts with `j`, so the meaning is the same on every command. In Perl
  and TypeScript `-j` is not an option at all: see
  [the intentional differences](intentional-differences.md).
* A command that runs on one thread accepts the switch and ignores it.

## What runs on several threads

| Commands | Parallel part | One thread |
| --- | --- | --- |
| `grep`, `eval`, `xform` with an expression the native engine evaluates; `fromcsv`, `fromsplit`, `tocsv`, `join`; a `chain` made only of these | Parsing, the expression and the output encoding. Regular files are also read by the workers. | Writing the output, in input order |
| `sort` | Parsing, key extraction and encoding of every record | Ordering each run, writing runs to temporary files and the final merge |
| `collate`, `multiplex`, `totable` | Parsing every record | Aggregation, grouping and table layout, in input order |

Aggregation stays on one thread on purpose. Every aggregator then sees the
records in input order, so sums and averages of floating-point values,
`first`, `last`, `concat`, percentiles and the incremental and windowed
forms give exactly the bytes of a single-threaded run. Merging partial
aggregates per thread would change the order of floating-point additions.

These run on one thread and ignore `-j`:

* Every other command: the remaining `from*` and `to*` commands, `annotate`,
  `assert`, `decollate`, `delta`, `flatten`, `generate`, `normalizetime`,
  `stream2table`, `substream`, `topn`, `toptable`, `tojsonarray` and the
  rest. Most keep state from one record to the next or emulate Perl
  behaviour that depends on it. `tojsonarray` copies bytes and is limited by
  the disk or pipe, not by the CPU.
* Any command whose snippet runs in Perl, Python or Node. The interpreter
  is one process with its own state.
* `grep`, `eval` and `xform` until every field name in the expression has
  been seen once. Names such as `{{@host}}` are resolved by the first
  records, in order. The pool starts after that.
* A `chain` with any stage outside the first table row. Its stages pass
  records in process on one thread. A shell pipeline of separate `recs`
  processes gives each its own threads.
* Several input files given to one command are read one after another, so
  that the output order is that of the arguments. Each file is processed on
  all threads.
* The Explorer, Arrow and Parquet commands and database drivers.

## How the input is split and put back together

One thread, the one `main` runs on, owns the input order. It hands pieces of
input to the others, does a piece itself whenever it would otherwise wait,
and emits the results strictly in input order.

* **Regular files.** Each thread reads its own piece with a positional read:
  1 MiB plus a 4 KiB overlap. A piece starts after the first line feed at or
  after its nominal offset and ends at the first line feed at or after the
  next one, so the pieces meet exactly at record boundaries without a serial
  scan. A record longer than the overlap ends this mode: the rest of the
  file is read as a stream from the last complete piece.
* **Pipes, FIFOs, sockets and file tails.** The main thread reads and cuts
  after the last complete line: one piece per 256 KiB when data is waiting.
  Before a read that could block it first emits everything already
  finished and flushes the output, so with a slow producer each line is
  processed as it arrives, as on one thread.
* **Bounded memory.** At most two pieces per thread are in flight. Reading
  stops until the oldest piece has been emitted, so a slow consumer slows
  the reader down instead of filling a queue. Buffers are reused. On six
  threads peak memory grows by up to 38 MiB for the stream commands and by
  9 to 140 MiB for `collate`, `multiplex` and `totable`, which hold the
  decoded rows of the pieces in flight.
* **Order.** Pieces carry a sequence number and are emitted by it. `sort`
  numbers records in the same order, so equal keys keep their input order
  and the output does not depend on where pieces were cut or on which run a
  record landed in.
* **Errors.** A worker never prints. It marks the first line of its piece
  that it cannot handle, and the main thread processes that line itself.
  So the output before a bad line, the message, its line number and the
  exit status are the same as on one thread, and nothing after the bad line
  is emitted even if another thread had already processed it.
* **Early close.** When the reader of the output goes away (`| head`), the
  write fails on the main thread exactly as before. Queued pieces are
  dropped and the workers stop.
* **No cost when small.** The pool starts only after 1 MiB of input has been
  processed on the main thread, or for a regular file of at least 2 MiB.
  Below that no thread is created and nothing differs from `-j 1`.
  Start-up of `recs` itself is unchanged: the thread limit is computed
  only when a pool is about to start.

Worker threads have no cross-record state. Field names are bound, and CSV
headers read, on the main thread before the pool starts. Commands whose
state can change later (a `sort` key that resolves per record, a table that
rejects a row) fall back to the main thread for those records.

## Measuring

[`native/bench/cores.py`](../../native/bench/cores.py) produced the tables.
It generates a fixture, runs each command at every thread limit, writes one
CSV row per cell and deletes the fixture. Timed runs write to `/dev/null`.
One extra run per cell hashes the output, and a cell fails unless every
thread limit gives the same SHA-256.

```
python3 native/bench/cores.py --bytes 1000000000 --jobs 1,p1,2,4,0 --runs 3 \
  --modes file,pipe --float --scratch /var/tmp/recs-bench --output cores.csv
python3 native/bench/cores.py --generator native/bench/json_stream.py \
  --shapes flat,wide,deep,strings,numbers,long,log,mixed,unique \
  --cases grep --bytes 1000000000 --jobs 1,p1,2,4,0 --float --output shapes.csv
python3 native/bench/cores.py --recs old/recs --legacy --jobs 1,0 ...
```

`json_stream.py` is on the parser branch. Set `TMPDIR` to a disk directory
for `sort` cases when `/tmp` is memory.

* Level `N` passes `-j N`. Level `0` passes nothing. Level `p1` is `-j 1`
  with `RECS_JOBS_FORCE=1`: the whole splitting and reassembly machinery on
  a single thread. Its distance from level `1` is the cost of splitting and
  recombining.
* `--legacy` measures a build from before this change, which has no `-j`,
  with `RAYON_NUM_THREADS` instead.
* `wall_min_s` is the fastest of the runs and `cpu_s` the user plus system
  time of the whole process tree. On a busy machine compare CPU seconds
  first: they do not depend on what else is running.

Test hooks, not for normal use: `RECS_JOBS_GRAIN=BYTES` sets the piece size
and starts the pool on any input, `RECS_JOBS_FORCE=1` starts the pool on any
input with the normal sizes, and `RECS_TRACE_JOBS=1` reports on standard
error how many threads and pieces a command used and where the main thread
spent its time.

## Tests

* [`native/tests/threads.py`](../../native/tests/threads.py) counts the
  threads of the running process against `-j`, and runs 40 command lines
  on files and standard input at seven combinations of thread count and
  piece size, down to 61-byte pieces, and compares standard output,
  standard error and the exit status with `-j 1`. A command line that
  produces no output fails the suite. It covers inputs
  without a final newline, CRLF, blank lines, a byte order mark, quoted CSV
  fields that contain line feeds, records longer than a piece, five kinds of
  bad line at four positions, a reader that closes early, a slow producer,
  every spelling of the switch, and that every command's help names it.
* [`native/tests/threads.rs`](../../native/tests/threads.rs) is the part
  that runs with the unit tests on Linux, macOS and Windows.
* The unit tests of [`parallel.rs`](../../native/src/parallel.rs) check the
  order, a stop in the middle, hand-back of unconsumed bytes, record
  boundaries of file pieces, an overlong record, a failing writer, a
  failing read and a 40 MiB record.
* Thread sanitizer: the unit tests, `threads.rs` and 162 runs of the
  pooled commands at three piece sizes and three thread counts report no
  data race. The pool shares state only through a mutex, a condition
  variable and channels of the standard library, and has no `unsafe` code
  apart from three system calls on the main thread. The run needs a
  nightly toolchain and is not part of CI:
  `RUSTFLAGS=-Zsanitizer=thread cargo +nightly test -Zbuild-std --target x86_64-unknown-linux-gnu`.
* CI repeats the Perl comparison suite with `RECS_THREADS=3` and 777-byte
  pieces, so each of its cases also runs on the pool.

## Changes beside the thread count

* A line that cannot be decoded in `sort`, `collate`, `multiplex` or
  `totable` input is reported once, in input order. A block of input used
  to be decoded twice in some cases, and the warning printed twice.
* A parse error of `fromcsv` names the physical line of the input. It used
  to count from the block in which the quoted field began.
* `tocsv` in TypeScript mode writes its header once on input without
  records.
* `sort` writes its runs to the temporary directory, as before. Where
  `/tmp` is memory, set `TMPDIR` to a disk directory for inputs larger
  than memory.

## Follow-ups

* `sort`: ordering each run, writing it and the final merge are serial,
  about a quarter of the single-threaded time. Workers could order their
  own pieces, leaving the main thread a merge of ordered pieces, and the
  final merge could be split by key range. An earlier draft ordered runs
  on a second thread pool. That exceeded `-j N` while the first pool was
  still parsing, so it was removed.
* `collate`: aggregation is serial by design. Aggregators whose merge is
  exact (count, integer sum, min, max, distinct) could aggregate per thread
  and merge in order. Floating-point sums could not without changing bytes.
* The remaining stateless commands (`flatten`, `fromkv`, `fromre`,
  `tohtml`) could run on the pool once their Perl emulation state is made
  per-thread.
