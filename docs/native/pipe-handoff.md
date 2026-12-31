# Passing records between native stages

**Recommendation.** Try an opt-in, out-of-band Unix socket for adjacent
Linux processes. Keep one process per stage and the original pipe for
plain JSON, EOF and broken-pipe handling. Both ends must opt in. There is
no change to the command syntax, default transport or public record format.

```sh
export RECS_PIPE_HANDOFF=1 RECS_TRACE_HANDOFF=1
recs fromcsv -k team,value < sales.csv |
  recs xform '{{adjusted}} = {{value}} + 1' |
  recs grep '{{value}} > 9' |
  recs collate -k team -a count -a sum,adjusted
```

Each participating process reports the direction and mode on stderr.
`RECS_NO_HANDOFF=1` overrides both opt-ins. Remove the trace variable
to silence it. `RECS_CHAIN_HANDOFF=1` is a separate, portable experiment
for explicit chains. Neither optimization is enabled by default.

The Linux experiment supports native single-operation stream plans for
`grep`, `xform`, `fromcsv` and `fromsplit` as writers. Native stream
`grep` and `xform`, and bulk grouping and table plans can receive records
on stdin. Aggregates that use snippet interpreters, including nested
functions and grouping keys, and all multiplex plans stay on JSON.
Their snippets or child processes can read fd 0. Waiting there for EOF
while the source waits for a socket acknowledgement would deadlock.
Sort keeps its original line reader. A file argument never
registers a reader. Arbitrary snippets, fast-language plans, TS mode,
unsupported flags and unrelated commands stay on their existing paths.
The negotiated loop runs one lane per process. Benchmark file inputs
separately if the default Rayon file parallelism matters.

## Shared layout for the parser and the pipeline

A shape describes **decoded keys in encounter order**, with a separate
permutation for canonical output (the current Row is a BTreeMap). Match
the complete key sequence, including length, before reusing slot numbers.
Keep expected token kinds and raw key spellings as optional parser hints.
They cannot substitute for checking each value. Escaped aliases, duplicate
keys, missing fields, changed order and extra keys must preserve the active
backend's normal validation and duplicate policy. On a miss, restart from
the original line before evaluating any expression.

A parser can own a small bounded cache of shared immutable shapes with
slot lookup by name. Each record owns its values, or borrows validated spans
only until the input buffer is reused. Promote retained data before sorting,
grouping or buffering. Preserve null versus absent, signed zero, literal
number spellings, comparison versus boolean, nesting and Unicode. An
assignment that changes the shape can materialize an ordinary Row.
The first implementation uses the existing owned Row at the operator
boundary. A new top-level shape sends all keys in canonical order with
their values. The next record may reuse that shape only after comparing
every key. The decoder borrows names from the current frame and builds
an owned Row lazily, one record at a time. The previous shape is the
entire dictionary and expires at every frame. A parser with cached
layouts can reuse the canonical permutation and the same slot iteration
without exposing pointers or assigning process-global shape IDs.

## Can an ordinary shell pipe identify its reader?

I tested the proposed out-of-band rendezvous first. On Linux, fstat on
a fresh pipe returned device 16, inode 62974506 at both ends. In a shell
pipeline with an intervening `sh -c 'exec ...'`, the two processes reported
(16, 62974510) and (16, 62974510). Reproduce with

```sh
python3 -c 'import os,sys; s=os.fstat(1); print(s.st_dev,s.st_ino,file=sys.stderr)' |
  sh -c 'exec python3 -c "import os; s=os.fstat(0); print(s.st_dev,s.st_ino)"'
```

### Discovery, commitment and recovery

1. Only a stage about to read records from its own fd 0 listens. Require
   an anonymous pipe (`pipe:[inode]` in procfs), the correct access mode,
   matching pipe owner and real/effective credentials, and no set-ID
   transition. Bind an abstract socket named by version, uid, device,
   inode and JSON backend. Poll the listener and stdin together. Data or
   EOF on the pipe wins and permanently selects normal stdin.
2. The writer waits for readable input before choosing its output path,
   or until its first output row when receiving socket records. An
   explicit file source can try immediately. Try a nonblocking connect,
   retry once after 2 ms to cover an exec race, then stay with JSON.
   Missing a slow reader is safe. No late upgrade is attempted.
3. Both ends require SO_PEERCRED, the same uid and a positive peer PID.
   Inspect only that PID's executable and opposite standard descriptor
   through procfs. Match executable device and inode, pipe device and
   inode and direction. Even a copy of the same binary on another inode
   falls back. A guessed address or a matching uid alone is insufficient.
   The writer sends the version, the reader offers a progress descriptor
   and the two exchange commit bytes. Control reads and writes have
   250 ms timeouts. Before agreement, any error selects normal I/O.
   There are no protocol bytes on the pipe, including after commitment.
4. Each private frame has a little-endian u32 byte count and at most
   256 records. Target 32 KiB and reject frames above 64 KiB. Strings
   are length-delimited UTF-8. Validate lengths, tags and nesting, and
   loop on short reads and writes. Retain one outstanding encoded frame
   and build the next while the reader works. A complete frame is read
   before any of its rows are delivered. An ACK releases the previous
   frame. A zero-length socket frame propagates a source flush. Keeping
   transport batches separate from flushes lets a short writer finish
   before head closes and still delivers live records before EOF.
   File sources use the normal reader's 4 MiB buffer and batch arithmetic
   to flush when the parallel prefix would give way to the buffered tail.
   This matters for a large file filtered down to a handful of records.
   In addition, propagate an implicit flush when public output reaches
   the smaller of the normal 128 KiB stdout buffer and the current pipe
   capacity (F_GETPIPE_SZ, 64 KiB on the test host). Count the byte lengths
   of keys, punctuation, escapes, integer digits and number tokens even
   when keys are omitted. A dense source feeding a rare filter can then
   stop promptly on head. The flush occurs at a record boundary. Kernel
   pipe capacity, the grouping of writes and scheduling can still affect
   which stages finish before a downstream reader exits.
   Slow consumers have no transfer timeout.
5. The reader creates a four-byte memfd, maps it writable and seals it
   against resizing and new writable mappings. The authenticated writer
   opens it read-only via procfs, verifies its seals and size and maps
   it before commitment. This counter carries **no records**. The reader
   publishes each row just before handing it to the operator. If the
   socket disappears before the ACK, the writer reads the cursor and
   replays only the undelivered suffix in public JSON on stdout, then
   continues in JSON. Subtraction wraps modulo 2³² with at most 256
   outstanding rows. If nobody holds the read end, the normal write
   path observes EPIPE/SIGPIPE. No extra pipe end is retained. On an
   orderly mid-frame error the reader signals an early stop, then keeps
   fd 0 open until the writer flushes or 250 ms elapse. This gives short
   producers room for their last buffered write without reading the
   suffix intended for a later consumer. A full pipe or a live source
   cannot make the exiting reader wait indefinitely.
6. Between frames the reader polls both stdin and the socket. Ordinary
   pipe data from a second writer retires the socket immediately. The
   connected writer can then replay unconsumed records on the same pipe,
   so a long-lived source cannot starve another writer. Socket EOF also
   returns the reader to fd 0. A short frame is discarded
   before delivery. Oversized rows, excessive depth, nonfinite values
   and delimited input requiring the stateful scanner finish prior work
   and switch to JSON. A killed producer leaves no stale socket name,
   mapping or service. A killed consumer can lose work it already took
   responsibility for, just as a process can die after read(2). Delivery
   means transfer to a reader, not a transaction on its eventual output.

Public shell boundaries can round or reclassify numbers. Preserve the
sender's exact spelling for replay. Stable small integers use binary
slots. Default-backend doubles with magnitude below 10¹⁵ use the same
15-significant-digit conversion as public output. The sender computes
the width and the rounded binary slot together, including fractions that
round to integer spellings. Other numbers use the public token and the
existing number parser. Nested maps,
arrays, strings and null are typed. Comparison results become public
booleans. No field is reserved.

In `producer | (recs grep 1 </dev/null; cat)` there is no listener on
the pipe. In `producer | (head -n 1; recs grep 1)` the writer has already
chosen JSON by the time head can return. A later reader after a committed
consumer gets the undelivered suffix. Ordinary buffered readers can
already consume part of the next line before exiting, so sequential
readers have no fixed byte split. Concurrent readers compete
nondeterministically. Only one recs can commit to a given listener.

### Why identity alone is insufficient

The checks assume normal same-user processes and a trustworthy kernel
and procfs. They do not defend against a process with the ability to
modify another process's memory. A pidfd pins a process identity across
PID reuse, without freezing its program or its descriptor table.
pidfd_getfd requires permission and takes another reference. SCM_RIGHTS
can prove possession of a descriptor but holding the duplicate could
suppress SIGPIPE. The controlled IPC prototype checks a passed read end
and closes it immediately. The implementation avoids taking a duplicate.
See [unix(7)](https://man7.org/linux/man-pages/man7/unix.7.html),
[pipe(7)](https://man7.org/linux/man-pages/man7/pipe.7.html) and
[pidfd_getfd(2)](https://man7.org/linux/man-pages/man2/pidfd_getfd.2.html).

* On macOS [XNU's pipe implementation](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/kern/sys_pipe.c)
  derives st_ino from the individual endpoint. Do not assume matching
  fstat results. proc_pidfdinfo with PROC_PIDFDPIPEINFO exposes
  [pipe_handle and pipe_peerhandle](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/sys/proc_info.h)
  for cross-matching where permitted. Handles can be recycled. Linux
  abstract sockets, eventfd and memfd would need replacements.
* Windows [CreatePipe](https://learn.microsoft.com/en-us/windows/win32/api/namedpipeapi/nf-namedpipeapi-createpipe)
  uses a uniquely named pipe internally and permits duplicate handles.
  [GetNamedPipeClientProcessId](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getnamedpipeclientprocessid)
  targets a CreateNamedPipe server handle. It cannot prove the future
  reader of inherited shell handles. Use the normal text path.
* An exec wrapper may inherit a direct connection. A shell that remains
  alive may retain duplicates. sudo can change credentials or insert a
  pty. ssh, tee and pv are themselves readers and create different edges.
  Process substitutions can use /dev/fd, a pipe or a FIFO. Named pipes can
  acquire new readers, while ordinary files and terminals have no exclusive
  peer. Containers may isolate sockets, credentials and /proc separately.
  A direct inherited anonymous pipe can negotiate when both native
  endpoints pass every check. Otherwise use JSON/text. This includes
  older binaries, Perl and TS, denied procfs access, unavailable sealing,
  mismatched namespaces or backends, named pipes, files and terminals.
* An in-band hello is observable. jq sees an extra property or object,
  cat and tee copy it literally, head can return just the hello, and ssh
  forwards it. A legitimate user key can collide. Whitespace changes bytes
  too. Checking for a pipe rather than a tty or file is insufficient.
  A server address in a record would also let input data direct connections.
  No field is reserved or stripped.
* A per-pipeline server could own private endpoints but adds scheduling,
  relay and startup costs to the direct design. Only anonymous resources
  tied to open descriptors would be acceptable on SIGKILL. A server
  retaining extra pipe ends could stall EOF or suppress SIGPIPE. The
  direct experiment needs no daemon, files or named segments.

### Real macOS rendezvous test

**The handles matched.** I ran the [C probe](../../native/bench/handoff_macos.c)
on Apple Silicon running macOS 26.7, from a noninteractive SSH shell.
The product still uses ordinary streams on Darwin. This is a discovery
and recovery test, with no macOS throughput measurements.

Each endpoint independently called
`proc_pidfdinfo(getpid(), fd, PROC_PIDFDPIPEINFO, &info, sizeof(info))`
on its own standard descriptor. The writer used fd 1 and the reader fd 0.
In every case the writer's `pipe_peerhandle` equalled the reader's
`pipe_handle`, and the reader's `pipe_peerhandle` equalled the writer's
`pipe_handle`. Both were nonzero and distinct within each pipe.

| Shell arrangement | Reciprocal handles | UID and PID checks at both ends |
|---|---:|---:|
| Direct writer to reader | 3/3 | 3/3 |
| Reader via `sh -c 'exec ./probe read'` | 3/3 | 3/3 |
| Kill a listening reader with SIGKILL, replace it on the same fd | 3/3 | 3/3 |

Order the pair as (writer handle, reader handle). This is (own, peer)
at the sender and (peer, own) at the receiver. Both derived the same
filesystem socket name from two 16-digit hex handles. In these nine
pipelines there were only five distinct ordered pairs. **Reuse is real.**
Do not use a handle as a credential. Each endpoint verified the effective
UID in `LOCAL_PEERCRED` and compared `LOCAL_PEERPID` to the PID sent by
the other process on the socket. Production also needs executable and
opposite-fd validation, a version handshake, progress recovery and a
fail-closed path if access is denied. No information travelled over
the shell pipe itself.

The [runner](../../native/bench/handoff_macos.sh) creates a private
directory under the user's TMPDIR, compiles there, and uses relative
socket names to stay within sun_path. For unrelated launchers both ends
would need the same verified owner-only runtime directory, a versioned
name and a per-pair lock. Reject overlong paths, untrusted parents and
symlinks. The probe holds an advisory lock while binding. SIGKILL drops
the lock even though the socket pathname remains. The successor checks
the type and owner with lstat, requires ECONNREFUSED from a trial connect,
then unlinks and rebinds under the lock. All three replacement listeners
recovered the stale socket. A successful accept unlinks the name. The
runner verified no sockets remained and removed its entire directory.
For production, a bounded sweep under the same locks would also need
to reclaim abandoned addresses that are never reused.

Reproduce on macOS from the repository root with the command below.
It deliberately kills only a disposable probe subprocess.

```sh
bash native/bench/handoff_macos.sh < native/bench/handoff_macos.c
```

## Transport measurements

On Linux x86-64, Core i5-9500, affinity 2–5, the IPC benchmark moved
2,097,152 four-field rows between forked processes. These are medians of
five runs with reversed ordering on alternate trials. The source repeats
a pre-encoded block. The consumer checks its CRC and byte count. Times
include fork, setup, traffic and wait. This isolates movement from codecs.
The machine was heavily shared, with load often above 40 on six cores.
CPU is far more repeatable than elapsed time. In particular the hello
cannot materially accelerate the same JSON stream by adding 41 bytes.

| Private experiment | MB | Wall s | Total CPU s | CPU ratio vs JSON |
|---|---:|---:|---:|---:|
| Ordinary pipe, 64 KiB | 134.62 | 2.170 | 0.211 | 1.00× |
| One extra hello record | 134.62 | 1.407 | 0.207 | 1.02× |
| F_SETPIPE_SZ to 1 MiB | 134.62 | 0.600 | 0.098 | 2.14× |
| Shape once, packed slots on pipe | 65.97 | 0.676 | 0.095 | 2.23× |
| Same packed slots on pipe-ID socket | 65.97 | 0.537 | 0.069 | 3.04× |
| Four-slot memfd ring | 65.97 | 0.513 | 0.040 | 5.29× |

The wall columns record host contention and should not be used to infer
speedups. The ring prototype passes a memfd and an eventfd via SCM_RIGHTS
and uses a private pipe for block notifications. Such notifications must
stay off a public pipe. The ring saves only about 0.03 CPU seconds versus the
socket across two million records. It still needs a transferable layout.
The IPC fixture uses a fixed little-endian integer/string schema. The
separate Rust codec test uses three u32 fields and a length-prefixed string.
Both specialize to the known shape and omit general shape changes.
For 524,288 rows in memory the Rust JSON write/read control used 0.271
CPU seconds versus 0.105 for packed slots and rebuilding an owned Row
(2.59×). For a predicate and canonical output, owned parsing used 0.316
CPU seconds versus 0.171 with PR 111's borrowed Flat fields (1.85×).
These are medians of five trials on the same host.
These microbenchmarks measure different work. Their ratios cannot be
multiplied together.

| Option | Cost, failure and portability |
|---|---|
| Shape frames | Moderate codec work, high negotiation risk. Bound lengths, shape count and nesting. Loop on partial reads and writes. Truncated frames fail. Ordinary pipe backpressure, EOF and SIGPIPE still work, but any accidental reader sees binary. Portable only on private endpoints. |
| Pipe-ID socket | Additional Linux-specific discovery, authentication, framing and commit state. Bound socket buffers. The cursor distinguishes a lost ACK from an unconsumed row. Backpressure can change which short writers finish before head closes. |
| Shared ring | Highest complexity. Four 64,426-byte slots, eventfd credits, pipe EOF. Consumers release a slot only after finishing it. Poll peer death with credits or a dead reader strands a writer. A writer dying before publication must leave the unfinished slot invisible. Anonymous mappings and abstract names die with the last reference, even after SIGKILL. Other kernels need different primitives. |
| Bigger pipe | Low Linux-only effort. May fail due to quotas or permissions. More unsent data can accumulate before head closes, affecting how much work completes and whether a short writer sees EPIPE. No codec savings. splice is useful for a relay, but transforms need the values. vmsplice adds page lifetime constraints. Only resizing was timed. |
| Explicit fusion | Portable, no negotiation. Move one owned record, keep existing group/sort memory bounds, flush points, shell boundaries and final SIGPIPE path. One process loses pipeline parallelism and has the existing chain's exit semantics. |
| Lazy fields | Portable for the validated grammar. Retention requires copying borrowed bytes. Validate unused fields before output. Unsorted keys, escapes, duplicate names, numeric conversion and mutable fields preclude blind byte forwarding. No change to EOF or backpressure. |

## End-to-end profile and recommendation

The pipe-ID socket is the lead design. Keep the ring as a prototype.
Automatically running another process's argv would duplicate side effects
and change credentials, job control, signal handling and per-stage exit
status. Explicit chains avoid discovery but lose stage parallelism.

The PR 111 baseline was 0daf28f5, locked release build, one Rayon worker
per process. I reused the mixed fixture from bench/run.py for 500,000
rows per case, with three runs per mode. Mixed JSONL (127,318,530 bytes)
uses grep on value > 9, xform to add one, then collate count and sum by
team. CSV (41,649,399 bytes) uses fromcsv, xform, grep, the same collate,
sort by team and totable. Perl 5.40.1 used Cpanel::JSON::XS 4.40,
Text::CSV_XS 1.61 and HARNESS_ACTIVE. No macOS or Windows timing. Treat all loaded wall observations as diagnostic only.

| Pipeline | Native shell wall / CPU s | 1 MiB pipes | Native chain before | Perl shell |
|---|---:|---:|---:|---:|
| Mixed, three stages | 20.913 / 4.565 | 13.573 / 4.554 | 15.379 / 4.029 | 84.728 / 33.024 |
| CSV, six stages | 11.691 / 2.794 | 12.811 / 2.807 | 16.980 / 3.173 | 75.008 / 34.091 |

Larger pipes changed CPU by less than 1% in either direction. The old
general chain still builds private JSON even though it never goes through
a kernel pipe. PR 111 already fuses simple grep/xform-only plans. For
both decimal fixtures the original native shell and Perl shell hashes
agree. The original native **chain** hashes differ from the shell ones.
The private encoder preserves operand precision and comparison tags.
Substituting one CLI for the other automatically would change results.

In a separate instrumented run I sampled every 127th call to decode,
Flat parse/write, stream JSON output and the output part of simple CSV
import, subtracting an adjacent empty thread-clock interval. I excluded
initial JSON parsing. Only 16 groups reach sort/table, below the sampling
stride. No pipe waits or final text formatting count as codec work.

| Pipeline | Parse CPU s | Write CPU s | Combined / instrumented CPU s | CPU ceiling | Ideal wall reduction |
|---|---:|---:|---:|---:|---:|
| Mixed | 1.305 | 1.399 | 2.704 / 4.761 | 56.7% | 0.723 s (40.5%) |
| CSV | 0.734 | 0.597 | 1.332 / 2.927 | 45.3% | 0.588 s (47.5%) |

The wall column models a continuously fed pipeline with one dedicated
core per busy stage. For each trial subtract the largest remaining stage
CPU from the original largest stage CPU, then take medians. This is an
optimistic service-time estimate. Wall seconds on the loaded host include
descheduling, pipe waits and overlapping stages, so adding CPU samples
or multiplying them by elapsed time would misattribute that cost. Measured
instrumented elapsed medians were 25.059 and 12.043 s. The ceilings are
large enough to continue, but a serial chain may lose wall time on an
otherwise idle multicore machine.

## Paired implementation results

### Current codec

After the early-exit checks, the sender counts public scalar widths while
packing the frame. Named, unquoted CSV fields use the native importer's
existing validation and canonical column order. They go directly into
typed string slots without building an intermediate map. An irregular
row switches to a full shape. Quoted input can still switch to the
stateful scanner and ordinary JSON.

Three alternating pairs on the same Linux host, built on dc16175b, gave
the following medians in seconds. All 15 eligible connections negotiated,
and the outputs matched native JSON and Perl. CSV source CPU alone was
0.150 s with direct slots versus 0.108 s with the native JSON fast path.
The parser and operators still allocate maps downstream. This accounts
for part of the gap from the 45–57% ceiling.

| Pipeline | JSON CPU | Socket CPU | CPU saved | JSON wall | Socket wall |
|---|---:|---:|---:|---:|---:|
| Mixed | 4.104 | 3.713 | 9.5% | 4.208 | 3.321 |
| CSV | 2.416 | 2.082 | 13.8% | 1.481 | 1.768 |

Host load exceeded the six available cores. The elapsed results, including
the slower CSV runs, do not establish a general speedup. See the
[per-trial CPU, wall times and hashes](results/pipe-handoff.csv), under
`direct-slots`. A short pipeline can also encounter different schedules
when the final consumer exits. For example, in a 200 KB float-heavy
filter into head, the middle stage received SIGPIPE while the source
sometimes finished before closure. Both source statuses also occurred
with handoff disabled. Do not depend on a particular split of buffered
data between competing readers.

### Repeat after bounding flushes by pipe capacity

I ran five alternating pairs per pipeline on each of two subsequent
PR 111 bases. Each set matched the original hashes on all 20 runs.
The CPU savings varied with the base and scheduling. At a load of 9–14
on six cores, 22 of 25 eligible connections negotiated. The next set
had 24 of 25 at a load of 7.4. The other connections stayed on JSON.
See the `pipe-cap-` rows in the results file. In particular, both
pipelines took longer by elapsed time in the second set. Keep this
experiment off by default.

| Base | Pipeline | JSON CPU | Socket CPU | CPU saved | JSON wall | Socket wall |
|---|---|---:|---:|---:|---:|---:|
| d35bd7a4 | Mixed | 4.018 | 3.764 | 6.3% | 3.956 | 3.615 |
| d35bd7a4 | CSV | 2.475 | 2.223 | 10.2% | 1.705 | 2.312 |
| 67348023 | Mixed | 3.875 | 3.728 | 3.8% | 3.224 | 3.380 |
| 67348023 | CSV | 2.332 | 2.095 | 10.2% | 1.152 | 1.509 |

### Earlier implementation and quieter repeat

On the same six-core Linux host, the earlier release binary built on 4ffe62b8
ran the two shell cases with the feature off and on in alternating order.
The table reports medians of three runs, in seconds. The shell matched
both PR 111 and Perl byte for byte. The trace confirmed all 15 eligible
edges across the six enabled runs. The remaining edges carry JSON or
table output. See the [individual runs and hashes](results/pipe-handoff.csv).

| Pipeline | JSON CPU | Socket CPU | CPU saved | JSON wall | Socket wall |
|---|---:|---:|---:|---:|---:|
| Mixed | 4.291 | 3.672 | 14.4% | 6.327 | 4.792 |
| CSV | 2.394 | 2.211 | 7.7% | 1.592 | 2.093 |

These are CPU savings below the 45–57% ceiling. The codec still creates
owned maps, copies values, rounds numbers, verifies shapes and tracks
delivery. CSV import in particular takes about 0.32 CPU seconds with
owned rows versus 0.10 with direct JSON generation. Host load was still
above the core count. Wall readings are included to make the trials
auditable and do not establish a wall-clock speedup. The earlier,
much more heavily contended PR 111 and Perl trials are separate controls.

I repeated five pairs per case on the same machine after the one-minute
load fell to 4.37. It reached 6.52 by the end on six cores. All 25
eligible edges negotiated and hashes still matched. Median mixed elapsed
time fell from 2.896 to 2.401 s (17.1% faster by elapsed time), while
CSV rose from 1.135 to 1.196 s (5.4% longer). Median CPU fell from
3.832 to 3.325 s and 2.320 to 2.045 s respectively. The CSV result is
a reason to keep this opt-in. Even the quieter repeat was shared, so
neither elapsed result should be treated as an isolated-machine estimate.

For the secondary explicit-chain experiment, enabling direct owned
records between compatible delimited input, transforms and grouping
reduced CPU from 3.836 to 1.369 s on mixed input and from 2.904 to
1.365 s on CSV in three paired trials. Both matched their disabled chain
hashes. Unstable scalar representations and unsupported stages retain the
chain's own adapters. External programs are still byte boundaries.

## Verification and reproduction

The Linux integration suite checks stdout and individual statuses,
including snippet and child reads from stdin, empty output, late parse
errors, invalid UTF-8, changing shapes,
nested Unicode, three numeric backends, oversized rows, multiline CSV,
live delivery before EOF, concurrent writers, short and long head
pipelines, a failing receiver in the middle of a frame,
SIGKILL with a later reader, a same-uid socket squatter, late exec,
ignored stdin and early head/SIGPIPE. Local controls also included cat,
tee, jq, Perl recs, the TS executable, a previous native build and an
isolated SSH client/server with a forced cat command. No remote shell or
SSH credentials are required in CI.

Run from the checkout root with the normal native build prerequisites,
Python 3.12 and Perl dependencies. The `large` and ring experiments need
permission to resize pipes and use Linux memfd/eventfd. The external
compatibility checks accept optional `RECS_PREVIOUS`, `RECS_TEST_TS` and
`RECS_TEST_SSH` paths. The last must be a local executable that transports
stdin through SSH and returns stdout verbatim.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo build --release --locked --manifest-path native/Cargo.toml
cargo test --release --locked --manifest-path native/Cargo.toml
python3 native/tests/handoff.py
taskset -c 2-5 python3 native/bench/handoff.py --runs 3 \
  --modes pipe,socket,large,chain,off,perl > runs.csv 2> trace.log
python3 native/bench/handoff_ipc.py
cargo run --release --locked --manifest-path native/Cargo.toml --example handoff
```

For the profile use a fresh disposable sibling of `native` so the relative
include paths still resolve. The instrumenter copies the checked-out
sources. To measure an older baseline, run the script against a checkout
of that revision. The harness records user plus system CPU via wait4 and
getrusage and elapsed time via perf_counter. Group stderr by pipeline and
trial, exclude the first stage's input parsing, and sum the sampled
parse_ns and write_ns before taking medians.

```sh
python3 native/bench/handoff_profile.py native-profile
cargo build --release --locked --manifest-path native-profile/Cargo.toml
python3 native/bench/handoff.py --binary native-profile/target/release/recs \
  --modes pipe --runs 3 > profile.csv 2> samples.log
```
