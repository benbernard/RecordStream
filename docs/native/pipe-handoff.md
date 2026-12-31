# Can native commands skip JSON between shell stages?

**Close PR 125. Keep ordinary shell pipes on JSON. Pursue the borrowed
parallel plan inside explicit `recs chain` separately.** As of 31 December
2026 the socket costs more than JSON, the shared ring loses unread input
on an early exit, and automatic chain conversion can turn failure into
success under `pipefail`. All three findings were reproduced.

On 500,000 wide rows through six stages, one CPU per process, JSON took
0.571 s elapsed and 2.888 CPU seconds. The socket took 4.831 / 13.384 s.
Passing references into one shared region gave 0.328 / 0.605 s. With
six cores available to the chain, automatic conversion took 0.150 / 0.762 s
and an explicit borrowed chain took 0.134 / 0.753 s. The explicit chain
has a single documented status and gives its worker pool the entire job.
The released chain took 0.506 / 2.932 s for this case. The 0.134 s
result requires the experimental borrowed plan.

At five million wide rows and six stages, JSON took 5.607 / 28.761 s,
socket 46.860 / 134.446 s, shared memory 2.970 / 5.654 s and automatic
parallel collapse 1.247 / 7.210 s. Automatic collapse minimized wall
time here. The ring used less CPU, thanks in part to a narrower writer.

## Reproducing the original puzzle

First I ran the published Linux x64 v0.1.19 executable on daro. Its tag
and master both point at `e65ad8f4`. Then I tested the older PR binary
and the rebased implementation. These are the original 500,000-row
fixtures from `native/bench/run.py`. Mixed reads 127,318,530 JSONL bytes,
filters value > 9, sets adjusted to value + 1 and groups counts and sums by
team. CSV reads 41,649,399 bytes, imports four columns, transforms, filters,
groups, sorts the 16 summaries and formats a table. Only three CSV edges
carry row-scale traffic. All hashes agree with the
[earlier trials](results/pipe-handoff.csv).

Every timing below is in seconds, median (minimum–maximum) over three
runs. CPU sums user and system time across processes, including workers.
The clock stops before hashing. Values are rounded independently.

| Fixture | Build and transport | Wall | CPU |
|---|---|---:|---:|
| Mixed | v0.1.19 JSON | 0.395 (0.394–0.395) | 0.973 (0.971–0.975) |
| Mixed | Original PR JSON | 2.533 (2.522–2.535) | 3.627 (3.589–3.628) |
| Mixed | Original PR socket | 2.493 (2.481–2.521) | 3.496 (3.453–3.524) |
| Mixed | Revised JSON | 0.396 (0.394–0.399) | 0.979 (0.973–0.980) |
| Mixed | Revised socket | 2.086 (2.064–2.118) | 3.198 (3.118–3.281) |
| CSV | v0.1.19 JSON | 0.262 (0.260–0.263) | 0.738 (0.737–0.741) |
| CSV | Original PR JSON | 1.014 (0.980–1.046) | 2.212 (2.175–2.236) |
| CSV | Original PR socket | 1.388 (1.376–1.434) | 1.971 (1.958–2.028) |
| CSV | Revised JSON | 0.264 (0.262–0.264) | 0.749 (0.746–0.751) |
| CSV | Revised socket | 0.932 (0.930–0.940) | 1.460 (1.457–1.470) |

The socket never removed the cost of owning each row. On the original
binary a separate glibc allocation trace counted 40.13 million calls
for mixed JSON and 38.30 million for the socket. CSV went from 24.56
to 23.64 million. Thus the socket kept over 95% of allocation calls
in both cases. For mixed it also increased system CPU from 0.092 to
0.251 s, consuming much of the 0.289 s user CPU improvement.

The old puzzle survives an idle host. Mixed saved 3.6% CPU and 1.6%
elapsed. CSV saved 10.9% CPU and took 36.9% longer. Mixed stage CPU
changed from 1.207 / 1.380 / 1.036 to 1.356 / 1.367 / 0.770 s.
Most savings were in the last stage. The busiest stage barely changed.
On CSV the producer grew from 0.103 to 0.130 s and the main transform
fell from 0.918 to 0.817 s. Voluntary switches jumped from 3,724 to
26,286. The frame acknowledgements and flushes limit overlap. Subtracting
CPU from all stages gives no prediction of how long a blocked reader waits.

The 45–57% figure was an optimistic removal budget on an earlier revision
(PR 111, `0daf28f5`). It charged 2.704 / 4.761 CPU seconds on mixed and
1.332 / 2.927 on CSV to intermediate decoding and writing. I updated
the sampler for the learned layouts and borrowed writers in PR 131.
Every 127th call uses the thread CPU clock with an adjacent empty interval
subtracted. Initial parsing and terminal formatting are excluded. This
estimates CPU within a set of functions, including work a replacement
might still need. It misses unsampled work and changes code generation.

| Fixture | Parse CPU | Write CPU | Instrumented total CPU | Per-run share |
|---|---:|---:|---:|---:|
| Mixed | 0.197 | 0.213 | 1.022 | 40.1% (39.7–41.5%) |
| CSV | 0.172 | 0.134 | 0.808 | 37.9% (35.7–42.2%) |

The [individual meter readings](results/handoff-meter.csv) include
the initial parser for inspection. The denominator and the removable
work both shrank. Relative to the old
PR binary, current stock JSON uses about 73% less CPU on mixed and 67%
less on CSV. That comparison includes other landed work too.

## Where the cycles went

PR 131 validates a learned layout and borrows field spans. An unchanged
canonical row can pass through a filter by copying its input line. The
socket path instead decodes an owned map at the first stage, walks keys
and values, measures their public widths for flushes, packs typed frames
and rebuilds strings and ordered maps at every receiver. Only the
previous shape within a frame can be reused. The final writer escapes
strings and formats JSON from that owned map.

The strongest control is a 23-field, 500,000-row transform/filter/transform
pipeline. An isolated glibc counter interposed on malloc, calloc and
realloc counted calls, including startup, in stage order. These runs
are excluded from the timings.

| Transport | First transform | Filter | Last transform |
|---|---:|---:|---:|
| JSON | 500,150 | 141 | 496,241 |
| Socket | 25,500,106 | 24,032,374 | 25,333,067 |
| Ring with inherited mapping | 500,116 | 98 | 496,169 |

Separate perf runs explain the gap. In the JSON filter 31% of sampled
cycles were in the AVX2 scanner, 12% in scalar scanning and 12% in shape
matching. In the socket filter 10% were in tree insertion alone, 9% in
value encoding, 5% in object encoding, 5% in UTF-8 conversion and 4%
in malloc. The first socket stage spent 14.7% in object parsing and 9.4%
in string parsing. The last spent 9.5% in map insertion and 8.7% in
escaping. The endpoints together used 4.419 of 6.640 CPU seconds on
socket versus 0.988 of 1.300 on JSON. Optimizing only the middle stage
would miss much of the penalty.

The filter retired 3.03 vs 21.49 billion instructions, with 0.595 vs
0.835 million cache misses. Across the three stages cache misses were
roughly flat at 16.0 vs 15.6 million. The filter made 5,120 reads and
5,076 writes on JSON. On socket it made 28,232 receives, 28,230 sends
and 12,100 polls. The transport uses separate length and payload writes,
ACKs and flush notifications. Across all stages voluntary switches went
from 5,100 to 47,516. System CPU grew from 0.203 to 0.418 s while user
CPU grew from 1.100 to 6.238 s. Scheduling and copying matter, but most
extra CPU is in userspace. Generic cache counters give no evidence that
cache misses explain the slowdown. See [per-stage counters and hottest
symbols](results/handoff-perf.csv) and [trial data](results/handoff-daro.csv).

The negotiated ring filter retired 0.414 billion instructions, with
0.396 million cache misses, 1,963 receives and 1,962 sends. Its first
stage still paid for scanning (30% AVX2 self cycles). In the measured
wide three-stage run the first and last stages used 0.290 and 0.119 CPU
seconds, leaving 0.042 s for the filter. This is where the bottleneck
moves after eliminating intermediate record conversion. For five million
wide rows at six stages the ring used 5.654 CPU seconds versus 4.687
for the same loop fused, about 21% overhead, while overlapping the
stages cut wall time from 4.688 to 2.970 s.

## What was built

These are research controls. No opt-in is enabled in a normal shell.
`RECS_NO_HANDOFF=1` disables both pipe and chain experiments. Set
`RECS_TRACE_HANDOFF=1` for decisions on stderr. The experimental Linux
build adds the following modes under `RECS_PIPE_HANDOFF=1`.

* **Socket** is the original control. The reader listens on an abstract
  Unix socket derived from the anonymous pipe device, inode, uid and JSON
  backend. Data or EOF on stdin wins. The writer retries once after 2 ms.
  Peers check SO_PEERCRED, executable identity and the opposite fd and
  direction in procfs. A version and commit exchange precede any transfer.
  Typed frames hold up to 256 rows, target 32 KiB and cap at 64 KiB.
  A sealed memory counter records delivery for suffix replay. The counter
  contains no records. The revised codec uses the public decimal token to
  preserve the current parser's lexical-number semantics.
* **Shared ring** uses `RECS_BENCH_RING=shared` in a `handoff-bench`
  build. Stages start with ordinary stdio. After peer discovery the source
  passes a resize-sealed memfd and a credit pipe through SCM_RIGHTS.
  Each peer maps that same region. Readiness travels back from the sink
  before the source consumes input. Eight slots of 256 rows circulate.
  The source validates canonical input once with PR 131's cache, retains
  the original bytes and projects an integer and the offsets of the team
  field. A transform changes a small string overlay. A filter marks a
  dropped row. A single byte identifying a slot transfers exclusive
  ownership. The sink splices the edit into the original bytes and returns
  the slot. There is no record encoding or decoding between stages.
  The launcher supplies ordinary pipes only. An earlier control inherited
  the mapping and credit descriptors from the harness.
* **Same loop fused** uses `RECS_BENCH_RING=fused` with an explicit
  chain. One thread processes the same slots and edits without IPC.
  This isolates the cost of process boundaries. The ring can finish sooner
  through overlap even while it spends more CPU.
* **Borrowed chain** uses `RECS_CHAIN_HANDOFF=1` with a native stream
  chain. It calls each expression against one validated layout with a
  single pending edit. Unsupported edits resume normal chain evaluation.
  The ordinary parallel file reader and ordered worker pool still run.
  This more general writer visits fields to emit canonical output. The
  ring's specialized splice can therefore beat it in CPU time.
* **Automatic chain** uses `RECS_BENCH_RING=auto` in the benchmark build.
  Adjacent processes discover one another as above. The first sends its
  regular input descriptor and a bounded list of operation IDs downstream.
  Only four fixed benchmark operations are eligible. No arbitrary argv
  or code is accepted. The last process prepares one borrowed chain,
  readiness propagates upstream, then commit propagates downstream.
  The last process reads the passed file with its own `-j` limit and
  writes its own stdout. Other stages wait for completion on their
  control sockets. There is no data relay. The input has to be a regular
  file in this prototype. Failures during setup can leave the ordinary
  byte path in use. No control bytes appear in user data.

Neither ring nor automatic chain is a general-purpose transport. In
particular the ring assumes these canonical fixtures, at most 768 bytes
per row and 32 bytes per edit. It has one lane per process and does not
implement intra-stage `-j`. Unsupported input after commitment can fail
and there is no safe replay of mutated batches. It must stay confined to
the benchmark. A production design would need immutable originals, edit
ownership, bounded replay and per-stage progress across cancellation.

## Controlled comparisons

Daro has six physical i5-9500 cores. I checked active processes and
services, found no recs-compare service, and sampled 93–100% idle before
the tests. Benchmarks ran sequentially, with other normal system services
still present. No Oracle instance was started and extra cloud spend was
$0. Input and output files were in tmpfs. The first executable was the
checksum-verified release. Local builds used locked release dependencies.
The older cached PR executable matched the previous release build in the
worktree, SHA-256 `0fc89762a4cb6f83cf3e27c036da6ad76fadc4ee16f0c87473c1c1b300b10b1f`.

The harness uses anonymous pipes, starts readers first, checks all exit
codes, and records wait4 user/system seconds and voluntary/involuntary
switches per stage. It hashes the whole output after timing. Three runs
per cell alternate mode order. The shared and automatic tests wait for
the expected listeners before launching each writer and include that
startup time. Normal shell startup may miss a listener. A missed
negotiation is a failed measurement. The early rebased control checked
initial negotiation only. The revised harness also rejects socket replay
traces. The synthetic rows contain no oversized values.

Narrow rows have id, team and value. Wide rows add 20 string fields.
A 4,096-row block repeats. The first stage sets team to "checked", the
second keeps value > 0 and every remaining stage repeats the assignment.
This stresses transport with a low-cost operator and stable projected
fields. It does not demonstrate a gain for arbitrary schemas, multiple
edits, aggregation, external programs or live streams.

For JSON and socket in the following table, and for both single-thread
controls, the executable is the rebased experiment at `bcb96b2f` or its
equivalent slot loop. Each shell process gets its own physical CPU.
The borrowed chain and fused loop each get one CPU. Shared ring timings
use the later shell-negotiated mapping. The automatic chain gets all
six cores and `-j 6` to measure its intended deployment. The table that
follows compares equal six-core budgets.

| Rows | Fields | Stages | Mode | Wall s | CPU s |
|---:|---:|---:|---|---:|---:|
| 500,000 | 3 | 3 | JSON | 0.135 (0.135–0.141) | 0.262 (0.260–0.272) |
| 500,000 | 3 | 3 | Socket | 0.285 (0.285–0.286) | 0.640 (0.638–0.640) |
| 500,000 | 3 | 3 | Borrowed chain | 0.192 (0.183–0.213) | 0.191 (0.183–0.213) |
| 500,000 | 3 | 3 | Shared ring | 0.083 (0.083–0.083) | 0.171 (0.171–0.172) |
| 500,000 | 3 | 3 | Same loop fused | 0.138 (0.138–0.141) | 0.138 (0.138–0.141) |
| 500,000 | 3 | 3 | Automatic chain | 0.056 (0.056–0.057) | 0.208 (0.207–0.210) |
| 500,000 | 3 | 6 | JSON | 0.146 (0.143–0.157) | 0.572 (0.561–0.609) |
| 500,000 | 3 | 6 | Socket | 0.309 (0.302–0.310) | 1.300 (1.287–1.304) |
| 500,000 | 3 | 6 | Borrowed chain | 0.275 (0.275–0.277) | 0.275 (0.275–0.276) |
| 500,000 | 3 | 6 | Shared ring | 0.097 (0.096–0.171) | 0.298 (0.297–0.309) |
| 500,000 | 3 | 6 | Same loop fused | 0.216 (0.210–0.219) | 0.215 (0.210–0.219) |
| 500,000 | 3 | 6 | Automatic chain | 0.088 (0.087–0.088) | 0.320 (0.318–0.321) |
| 500,000 | 23 | 3 | JSON | 0.526 (0.522–0.527) | 1.300 (1.296–1.303) |
| 500,000 | 23 | 3 | Socket | 4.249 (4.209–4.293) | 6.640 (6.607–6.674) |
| 500,000 | 23 | 3 | Borrowed chain | 0.576 (0.573–0.652) | 0.576 (0.572–0.580) |
| 500,000 | 23 | 3 | Shared ring | 0.298 (0.293–0.306) | 0.451 (0.443–0.453) |
| 500,000 | 23 | 3 | Same loop fused | 0.401 (0.400–0.402) | 0.401 (0.400–0.401) |
| 500,000 | 23 | 3 | Automatic chain | 0.124 (0.123–0.145) | 0.659 (0.656–0.666) |
| 500,000 | 23 | 6 | JSON | 0.571 (0.565–0.594) | 2.888 (2.859–2.900) |
| 500,000 | 23 | 6 | Socket | 4.831 (4.495–4.837) | 13.384 (13.358–13.432) |
| 500,000 | 23 | 6 | Borrowed chain | 0.685 (0.684–0.690) | 0.684 (0.683–0.690) |
| 500,000 | 23 | 6 | Shared ring | 0.328 (0.325–0.345) | 0.605 (0.604–0.610) |
| 500,000 | 23 | 6 | Same loop fused | 0.471 (0.470–0.472) | 0.471 (0.470–0.471) |
| 500,000 | 23 | 6 | Automatic chain | 0.150 (0.149–0.152) | 0.762 (0.760–0.762) |
| 5,000,000 | 3 | 3 | JSON | 1.317 (1.310–1.322) | 2.549 (2.536–2.553) |
| 5,000,000 | 3 | 3 | Socket | 2.826 (2.814–2.850) | 6.339 (6.301–6.405) |
| 5,000,000 | 3 | 3 | Borrowed chain | 1.735 (1.732–1.823) | 1.735 (1.732–1.745) |
| 5,000,000 | 3 | 3 | Shared ring | 0.730 (0.730–0.730) | 1.628 (1.623–1.637) |
| 5,000,000 | 3 | 3 | Same loop fused | 1.346 (1.346–1.382) | 1.346 (1.346–1.381) |
| 5,000,000 | 3 | 3 | Automatic chain | 0.333 (0.333–0.334) | 1.868 (1.854–1.871) |
| 5,000,000 | 3 | 6 | JSON | 1.385 (1.383–1.447) | 5.498 (5.498–5.504) |
| 5,000,000 | 3 | 6 | Socket | 3.072 (3.012–3.075) | 12.961 (12.855–13.045) |
| 5,000,000 | 3 | 6 | Borrowed chain | 2.766 (2.738–2.819) | 2.748 (2.737–2.765) |
| 5,000,000 | 3 | 6 | Shared ring | 0.777 (0.775–0.799) | 2.787 (2.784–2.796) |
| 5,000,000 | 3 | 6 | Same loop fused | 2.064 (2.060–2.090) | 2.063 (2.060–2.089) |
| 5,000,000 | 3 | 6 | Automatic chain | 0.519 (0.517–0.546) | 2.883 (2.879–2.911) |
| 5,000,000 | 23 | 3 | JSON | 5.198 (5.155–5.248) | 12.886 (12.832–12.909) |
| 5,000,000 | 23 | 3 | Socket | 42.296 (41.724–42.481) | 66.110 (65.505–66.399) |
| 5,000,000 | 23 | 3 | Borrowed chain | 5.800 (5.703–5.861) | 5.728 (5.702–5.860) |
| 5,000,000 | 23 | 3 | Shared ring | 2.826 (2.819–2.893) | 4.315 (4.308–4.432) |
| 5,000,000 | 23 | 3 | Same loop fused | 3.950 (3.940–3.969) | 3.950 (3.939–3.969) |
| 5,000,000 | 23 | 3 | Automatic chain | 1.049 (1.043–1.059) | 6.188 (6.169–6.248) |
| 5,000,000 | 23 | 6 | JSON | 5.607 (5.554–6.087) | 28.761 (28.338–28.822) |
| 5,000,000 | 23 | 6 | Socket | 46.860 (46.501–47.268) | 134.446 (134.392–134.616) |
| 5,000,000 | 23 | 6 | Borrowed chain | 6.840 (6.827–6.899) | 6.826 (6.826–6.839) |
| 5,000,000 | 23 | 6 | Shared ring | 2.970 (2.963–3.046) | 5.654 (5.650–5.729) |
| 5,000,000 | 23 | 6 | Same loop fused | 4.688 (4.657–4.727) | 4.687 (4.656–4.725) |
| 5,000,000 | 23 | 6 | Automatic chain | 1.247 (1.222–1.281) | 7.210 (7.180–7.299) |

### Multicore comparison

At `-j 2` with a disjoint pair of cores for each stage, 500,000 wide
rows through three stages took 0.461 (0.452–0.462) wall and 1.474
(1.449–1.483) CPU on JSON. Socket took 4.117 (4.091–4.304) and 6.455
(6.424–6.762). Its negotiated loop bypassed the pool. A two-core
borrowed chain took 0.300 (0.300–0.309) and 0.594 (0.593–0.609).
Increasing parallelism helps when the execution path can use it.

Here every command can use CPUs 0–5 and requests six jobs. A shell
pipeline can create several pools competing on those same cores.
In the automatic plan the first five processes used around 3 ms each
in the wide six-stage case. The sink used 0.746 CPU seconds in about
0.150 elapsed. A single pool does useful parallel work. The explicit
chain avoids the control sockets and waiting processes altogether.

| Fields | Stages | 500,000 rows, six cores | Wall s | CPU s |
|---:|---:|---|---:|---:|
| 3 | 3 | JSON | 0.117 (0.113–0.119) | 0.304 (0.300–0.308) |
| 3 | 3 | Stock chain | 0.088 (0.088–0.089) | 0.401 (0.399–0.404) |
| 3 | 3 | Borrowed chain | 0.051 (0.049–0.051) | 0.209 (0.204–0.209) |
| 3 | 3 | Automatic chain | 0.056 (0.056–0.057) | 0.208 (0.207–0.210) |
| 3 | 6 | JSON | 0.164 (0.163–0.170) | 0.618 (0.599–0.624) |
| 3 | 6 | Stock chain | 0.126 (0.125–0.128) | 0.596 (0.594–0.604) |
| 3 | 6 | Borrowed chain | 0.071 (0.070–0.071) | 0.308 (0.307–0.311) |
| 3 | 6 | Automatic chain | 0.088 (0.087–0.088) | 0.320 (0.318–0.321) |
| 23 | 3 | JSON | 0.432 (0.411–0.459) | 1.433 (1.420–1.461) |
| 23 | 3 | Stock chain | 0.450 (0.448–0.454) | 2.600 (2.599–2.607) |
| 23 | 3 | Borrowed chain | 0.117 (0.117–0.117) | 0.649 (0.646–0.651) |
| 23 | 3 | Automatic chain | 0.124 (0.123–0.145) | 0.659 (0.656–0.666) |
| 23 | 6 | JSON | 0.784 (0.784–0.789) | 2.989 (2.985–3.025) |
| 23 | 6 | Stock chain | 0.506 (0.504–0.543) | 2.932 (2.927–2.937) |
| 23 | 6 | Borrowed chain | 0.134 (0.134–0.134) | 0.753 (0.752–0.754) |
| 23 | 6 | Automatic chain | 0.150 (0.149–0.152) | 0.762 (0.760–0.762) |

## Why the faster paths remain experiments

I compared the public output bytes, process statuses and diagnostics
on Linux. The [status probe](../../native/bench/handoff_status.py)
uses a common stderr destination, converts signal deaths to shell status
numbers and reports the rightmost nonzero status as Bash pipefail does.
A passing fixture produced identical bytes in all three modes. Below,
`T` stands for the team transform and `F` for the positive-value filter.
The divide operation sets x to 1/value. Dashes mark unsupported cases.

| Pipeline | JSON statuses | Automatic | Ring |
|---|---|---|---|
| T, F, T with matches | 0 0 0 | 0 0 0 | 0 0 0 |
| T, F, T without matches | 0 1 0 | 0 0 0 | 0 1 0 |
| T, divide, T with a zero | 0 255 0 | 0 0 255 | — |
| T, divide, T with a zero then malformed input | 255 255 0 | 0 0 255 | — |
| T, F, T, head -n 1 on one row | 0 0 0 0 | 0 0 0 0 | 0 0 0 0 |
| Same with 500,000 rows | 141 141 141 0 | 141 141 141 0 | 141 141 141 0 |

Automatic conversion changed pipefail from 1 to 0 on a no-match filter.
It attributed a middle failure to the sink. In the double-error case
ordinary stderr contained a malformed-record diagnostic followed by a
division error. The chain emitted only the division error. Independent
writers can race on stderr, but omitting a diagnostic is an observable
change in any ordering. Even a status vector would require tracking the
rows each stage would have read after a later stage failed. A closed
control socket also cannot identify which waiting processes should
receive SIGPIPE. Passing these two head cases is insufficient.

A stronger test on 50,000 wide rows ran
`T < input | (T | head -n 1 >/dev/null; wc -l)`. Three ordinary runs
left 49,752 lines for wc with producer status 0. Three ring runs left
zero and the producer died with SIGPIPE. The exact ordinary suffix
depends on buffering. The ring discarded the entire unread suffix
because the next reader inherited only the shell pipe. A committed ring
cannot promise the requested JSON fallback on early exit. In contrast,
pre-commit tests with cat and the older release preserved ordinary bytes.

## Can macOS and Windows discover neighbors?

**Yes for the tested shells.** The experiments also transferred a shared
slot. Neither probe enables transport in the shipping CLI.

A universal in-band greeting fails before it can negotiate. A shell pipe
is one-way. A writer cannot know whether cat, head, jq, an older recs or
an SSH relay will consume the first bytes. Even whitespace changes the
observable stream. A reader cannot send an acknowledgement back through
that same pipe. Use the pipe as an identifier, keep public data clean
and exchange control messages over a separate channel.

* On an idle Apple Silicon Mac mini, `PROC_PIDFDPIPEINFO` returned
  reciprocal handle/peerhandle pairs. The private Unix socket probe
  checked LOCAL_PEERCRED and LOCAL_PEERPID, exchanged commit bytes and
  passed an unlinked shared file via SCM_RIGHTS. All nine direct, exec
  and stale-listener trials read slot 125 and exactly one ordinary
  `{}\n` on stdin. The stale test kills the listener before commitment.
  The same descriptor transfer could give a chain leader a file, subject
  to verifying peer executable and fd ownership and handling reuse.
* On the Windows runner via SSH in session zero, cmd.exe anonymous pipes
  returned empty FileNameInfo strings. NtQueryInformationFile with
  FileInternalInformation gave matching indices on both ends and distinct
  indices across three runs (40565, 40569, 40576). Each pair rendezvoused
  over a named duplex pipe, read 125 from a named memory mapping and
  verified an ordinary line on stdin. That index is a discovery hint.
  It does not authenticate the intended peer or establish uniqueness
  across time. Production use would require identity and access checks,
  bounded cancellation, safe handle duplication and more shell coverage.
  PowerShell adapters and redirected streams were not established by
  these cmd tests. No desktop session was used.

The explicit parallel chain needs no discovery, handle transfer, helper
processes or synthetic exit statuses on any of these platforms. The
automatic chain still needs all of them and equivalent cancellation and
broken-pipe semantics on every platform. I would prioritize a separate,
reviewable explicit-chain optimization and leave shell pipelines alone.

## Reproduce on Linux

Use Python 3.11 or later and the native release build prerequisites.
The opt-ins in the commands below are for controlled tests only.
On a six-core test host run from the checkout root.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo test --release --locked --manifest-path native/Cargo.toml --features handoff-bench
cargo build --release --locked --manifest-path native/Cargo.toml --features handoff-bench
bin=native/target/release/recs
bench=native/bench/handoff_pinned.py
RECS_TEST_RING=1 RECS_PREVIOUS=/path/to/v0.1.19/recs python3 native/tests/handoff.py
python3 native/bench/handoff_status.py "$bin"
python3 "$bench" "$bin" --runs 3
for case in mixed csv; do
  python3 "$bench" "$bin" --legacy "$case" --modes pipe,socket --rows 500000 --runs 3
done
python3 "$bench" "$bin" --jobs 6 --cores '0-5;0-5;0-5;0-5;0-5;0-5' \
  --modes pipe,auto,borrowed-chain --runs 3
python3 "$bench" "$bin" --jobs 2 --cores '0,1;2,3;4,5' --stages 3 \
  --modes pipe,socket,borrowed-chain --rows 500000 --runs 3
```

Run the released binary with `--modes pipe` or `--modes chain`.
Use `--jobs 0` only with the pre-multicore PR (one Rayon thread via
environment). In the CSV files stage usage arrays contain user seconds,
system seconds, voluntary and involuntary switches, in upstream order.
`extra_fields=-1` denotes the original mixed or CSV fixture. The
`rebased` build records the initial socket port and inherited mapping
at `bcb96b2f`. The `shell` build includes the descriptor handshake
and correctness fixes. The `parallel` build adds the automatic plan.
All 288 timed runs have matching output SHA-256 within each fixture
and length. Hashing alone says nothing about status or diagnostic parity.

The per-process perf wrapper uses sudo for perf on a restricted host
and drops back to the benchmark user before running the native commands.
Repeat with `--legacy mixed` to profile the original workload without
the shared mode. Use separate runs for counters, sampling and allocation.

```sh
for mode in stat record; do
  python3 "$bench" "$bin" --runs 1 --rows 500000 --widths 20 --stages 3 \
    --modes pipe,socket,shared --profile wide --instrument "$mode"
done
sudo perf report --stdio --no-children -g none --sort symbol -i wide-500000-20-3.socket.1.perf
cc -shared -fPIC -O2 native/bench/handoff_alloc.c -o alloc.so
LD_PRELOAD="$PWD/alloc.so" python3 "$bench" "$bin" --runs 1 --rows 500000 \
  --widths 20 --stages 3 --modes pipe,socket,shared
python3 native/bench/handoff_profile.py native-profile
cargo build --release --locked --manifest-path native-profile/Cargo.toml
python3 "$bench" native-profile/target/release/recs --runs 3 --rows 500000 \
  --legacy mixed --modes pipe
```

On the Mac run `bash native/bench/handoff_macos.sh <native/bench/handoff_macos.c`.
On Windows run `native/bench/handoff_windows.ps1` from a session-zero
PowerShell process. Both are standalone discovery probes.
