# Using more than one core

Every native command accepts `-j N` (`--jobs N`) and uses at most N threads.
Without it the limit is every CPU the process may use. The output, the
diagnostics and the exit status are the same bytes for every N.

## What a core buys

The full tables are being measured for this draft. First results on a
six-core Intel Core i5-9500 that other jobs shared, 1 GB of mixed JSON
lines in a regular file, fastest of three runs:

| Command | `-j 1` | `-j 2` | `-j 4` | all six | CPU seconds at `-j 1` and at six |
| --- | --- | --- | --- | --- | --- |
| `grep '{{value}} > 49'` | 8.2 s | 4.5 s | 3.3 s | 2.7 s | 8.2 and 9.2 |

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
  the reader down instead of filling a queue. Buffers are reused. Peak
  memory grows by about 3 to 12 MiB per thread: see the table.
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
  threads of the running process against `-j`, and runs 39 command lines on files and standard input at seven combinations of thread
  count and piece size, down to 61-byte pieces, and compares standard
  output, standard error and the exit status with `-j 1`. It covers inputs
  without a final newline, CRLF, blank lines, a byte order mark, quoted CSV
  fields that contain line feeds, records longer than a piece, five kinds of
  bad line at four positions, a reader that closes early, a slow producer,
  every spelling of the switch, and that every command's help names it.
* [`native/tests/threads.rs`](../../native/tests/threads.rs) is the part
  that runs with the unit tests on Linux, macOS and Windows.
* The unit tests of [`parallel.rs`](../../native/src/parallel.rs) check the
  order, a stop in the middle, hand-back of unconsumed bytes, record
  boundaries of file pieces, an overlong record and a failing writer.
* CI repeats the Perl comparison suite with `RECS_THREADS=3` and 777-byte
  pieces, so each of its cases also runs on the pool.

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
