# Opt-in collapse of native shell pipelines

On Linux, macOS and Windows, set `RECS_PIPE_HANDOFF=1` for the **whole** pipeline. The default
remains ordinary JSON. Use `RECS_TRACE_HANDOFF=1` to see one
`recs-collapse` line per participating process on its own stderr after
commit. No trace means the commands ran separately.

```sh
(
  export RECS_PIPE_HANDOFF=1 RECS_TRACE_HANDOFF=1
  recs xform -j 6 '{{team}}="checked"' < rows.jsonl |
    recs grep -j 6 '{{value}}>0' |
    recs xform -j 6 '{{team}}="ready"' > result.jsonl
)
```

The first process of each group runs one parallel chain with its
own thread budget. The shell still starts all the processes. They
negotiate over separate control channels before reading any input. The
last participant passes a duplicate of its actual stdout upstream using
SCM_RIGHTS on Unix or DuplicateHandle on Windows. Once the leader commits, it writes directly to that descriptor.
Only the plans, descriptors, commit and final status use the control
channels. No record bytes pass through bypassed shell pipes.

## Behavior

* Input may be stdin, a pipe or a file that grows before EOF. The reader
  flushes completed work before a blocking read. A short reader can close
  the final pipe at any time. For long file inputs a chain starts with
  small writes so a broken pipe can stop work before a full window of
  parallel reads. There is no whole-output staging or size cap.
* The leader returns the chain result to all participants. A final grep
  with no matches returns 1. An earlier grep that drops every row can be
  followed by a successful transform, so the result under pipefail can
  differ from ordinary pipes. A failure stops the group. Its diagnostic
  goes to the leader's stderr. A broken pipe stops output and the exact
  signals and input read-ahead can differ from separate processes.
  A projected sort checks the leading key for missing or nonnumeric
  values only when there are at least two records to compare.
* Participating commands include native scalar grep and xform, terminal
  eval and tocsv, sort, and simple collate aggregations. A group can have
  up to 32 stages and an 8 KiB control plan. Other operations, explicit
  language runtimes, named inputs and incompatible JSON modes can divide
  the pipeline into independent groups. Unverified links carry regular
  bytes. A non-recs receiver such as head or cat always sees public output.
* Scalar chains borrow validated fields and can overlay four edited
  fields before using the owned evaluator. A computed fractional value
  retains the same precision as its public spelling. In particular,
  dividing 1 by 3 then multiplying by 3 in another stage still gives the
  ordinary comparison result. No rounding change was necessary.
* For each flat sort among scalar stages, workers calculate keys
  from edited records. The stable sorter keeps the original input with
  the key, spilling ordered runs at its usual 64 MiB threshold. The
  next parallel pass reapplies the pure prefix to the sorted input
  and binds later expressions in sorted order. This can feed further
  sorts or a terminal aggregation without encoding the edited rows. This trades some repeated
  evaluation for avoiding an intermediate encoding. Non-object inputs
  that acquire generated field names are normalized once. Terminal
  collate can project grouping and aggregate operands directly from the
  edited layout and update buckets in input order. More complex groups
  can use the general chain engine, which still has internal frames.

## Why the transport matters

The socket prototype still encoded and decoded typed frames. It saved
some JSON work but kept per-stage copies and wakeups. The later Linux
relay preserved the exact buffering of every original pipe by passing
blocks through every participant. On six narrow stages that took 96 ms
versus 37 ms ordinarily with head, and 276 ms versus 146 ms with cat.
Moving the final descriptor removes that relay. A six-stage wide file
run previously took 0.223 s with the private output socket.

Stateful stages also needed changes inside the explicit chain. On the
same 500,000 wide rows, the earlier general chain took 12.724 s for
sort and 6.688 s for collate. Moving just the shell processes into that
engine would have slowed down both workloads.

## Linux measurements

Run `python3 native/bench/collapse.py native/target/release/recs` with
Python 3.9 or newer. On idle daro (Core i5-9500, six cores), five runs
per mode with alternating order, 500,000 rows and `-j 6` gave the wall
and total child CPU seconds below. Entries show median (min–max).
Narrow records have id, value and team. Wide records add 20 strings.
Head, cat and file use the same six assignments and filters. Sort sits
between two pairs, collate follows an assignment and filter, and math
assigns value divided by three, doubles that result and filters.
SHA-256 output hashes matched in all three modes.

| Rows | Wall (s) | Ordinary | Automatic | Explicit chain |
| --- | --- | --- | --- | --- |
| Narrow | sort | 0.3583 (0.3532–0.3622) | 0.2233 (0.2211–0.2325) | 0.2202 (0.2167–0.2236) |
| Narrow | collate | 0.1220 (0.1180–0.1278) | 0.0495 (0.0465–0.0501) | 0.0458 (0.0443–0.0463) |
| Narrow | math | 0.1870 (0.1827–0.2624) | 0.1092 (0.1091–0.1268) | 0.1070 (0.1058–0.1183) |
| Narrow | head | 0.0230 (0.0218–0.0239) | 0.0098 (0.0092–0.0112) | 0.0046 (0.0046–0.0047) |
| Narrow | cat | 0.1652 (0.1642–0.1753) | 0.0764 (0.0745–0.0797) | 0.0705 (0.0696–0.0732) |
| Narrow | file | 0.1598 (0.1590–0.1641) | 0.0708 (0.0702–0.0721) | 0.0663 (0.0660–0.0664) |
| Wide | sort | 1.0110 (0.9984–1.0336) | 0.5319 (0.5275–0.5496) | 0.5258 (0.5144–0.5435) |
| Wide | collate | 0.3242 (0.3223–0.3378) | 0.0717 (0.0708–0.0721) | 0.0677 (0.0675–0.0683) |
| Wide | math | 0.5503 (0.5455–0.5641) | 0.1658 (0.1652–0.1670) | 0.1643 (0.1636–0.1675) |
| Wide | head | 0.0162 (0.0160–0.0173) | 0.0103 (0.0088–0.0110) | 0.0045 (0.0045–0.0046) |
| Wide | cat | 0.8313 (0.8128–0.9406) | 0.1745 (0.1575–0.1968) | 0.1693 (0.1594–0.1863) |
| Wide | file | 0.8058 (0.7954–0.8191) | 0.1349 (0.1333–0.1389) | 0.1324 (0.1307–0.1811) |

| Rows | CPU (s) | Ordinary | Automatic | Explicit chain |
| --- | --- | --- | --- | --- |
| Narrow | sort | 0.6835 (0.6725–0.6867) | 0.6425 (0.6403–0.6508) | 0.6286 (0.6193–0.6294) |
| Narrow | collate | 0.2980 (0.2932–0.3145) | 0.2070 (0.1993–0.2099) | 0.1886 (0.1879–0.1981) |
| Narrow | math | 0.5868 (0.5770–0.6005) | 0.4658 (0.4646–0.4697) | 0.4592 (0.4536–0.4638) |
| Narrow | head | 0.1007 (0.0950–0.1022) | 0.0364 (0.0353–0.0373) | 0.0068 (0.0067–0.0069) |
| Narrow | cat | 0.5951 (0.5867–0.6205) | 0.3171 (0.3164–0.3209) | 0.2875 (0.2866–0.2989) |
| Narrow | file | 0.5977 (0.5828–0.6090) | 0.3107 (0.3102–0.3114) | 0.2817 (0.2798–0.2822) |
| Wide | sort | 2.6114 (2.5894–2.6227) | 1.4369 (1.4264–1.4556) | 1.4119 (1.4008–1.4631) |
| Wide | collate | 1.2192 (1.2067–1.2216) | 0.3550 (0.3547–0.3575) | 0.3449 (0.3441–0.3496) |
| Wide | math | 1.9192 (1.9137–1.9425) | 0.9279 (0.9269–0.9290) | 0.9305 (0.9262–0.9332) |
| Wide | head | 0.0614 (0.0589–0.0621) | 0.0352 (0.0350–0.0368) | 0.0066 (0.0065–0.0067) |
| Wide | cat | 3.1633 (3.1374–3.1809) | 0.8424 (0.8321–0.8455) | 0.8111 (0.8061–0.8225) |
| Wide | file | 3.0818 (3.0671–3.0965) | 0.7576 (0.7550–0.7621) | 0.7328 (0.7312–0.7527) |

A shell must launch every command before the participants can negotiate.
In 31 empty-input trials ending in head, one ordinary recs process took
4.3 ms and six took 6.6 ms before enabling discovery. That alone exceeds
a 20% margin for a roughly 4.5 ms explicit chain. The one-line case
benefits from direct output but cannot amortize the extra launches and
peer checks. Keep automatic mode opt-in. For a known chain with a very
short reader, invoke it explicitly.

## Apple Silicon measurements

The same benchmark on an idle M4 Mac mini under /bin/bash produced
matching hashes in all five rounds. Of 60 automatic runs, 57 formed one
complete group. One wide run each of arithmetic, cat and file split into
smaller groups. The medians below include those runs. Wide file ranged
from 0.1033 to 0.8427 seconds in automatic mode. Narrow arithmetic used
0.2748 CPU seconds versus 0.3745 for ordinary pipes, with no wall time gain.

| Median wall seconds | Ordinary | Automatic | Explicit |
| --- | ---: | ---: | ---: |
| Narrow sort | 0.1317 | 0.0982 | 0.0950 |
| Narrow collate | 0.0417 | 0.0284 | 0.0268 |
| Narrow math | 0.0624 | 0.0640 | 0.0625 |
| Narrow head | 0.0180 | 0.0104 | 0.0067 |
| Narrow cat | 0.0621 | 0.0482 | 0.0448 |
| Narrow file | 0.0606 | 0.0463 | 0.0435 |
| Wide sort | 0.5142 | 0.2784 | 0.2825 |
| Wide collate | 0.1759 | 0.0534 | 0.0530 |
| Wide math | 0.2495 | 0.1260 | 0.1277 |
| Wide head | 0.0142 | 0.0097 | 0.0068 |
| Wide cat | 0.4332 | 0.1299 | 0.1262 |
| Wide file | 0.3788 | 0.1071 | 0.1117 |

## Windows measurements

The Windows x64 session-zero runner repeated the same matrix with the
native pipe launcher described below. All 60 automatic trials formed a
complete group and all hashes matched. Narrow arithmetic is slower even
in the explicit chain. The automatic mode saves CPU there (0.6406 s
versus 0.7344 s) but the single parallel chain takes longer than three
processes with independent worker budgets. These results and the short
reader startup cost are reasons to keep the feature opt-in.

| Median wall seconds | Ordinary | Automatic | Explicit |
| --- | ---: | ---: | ---: |
| Narrow sort | 0.3746 | 0.3063 | 0.2881 |
| Narrow collate | 0.1042 | 0.1025 | 0.0937 |
| Narrow math | 0.1096 | 0.1488 | 0.1487 |
| Narrow head | 0.0668 | 0.0613 | 0.0437 |
| Narrow cat | 0.2008 | 0.1862 | 0.1644 |
| Narrow file | 0.1753 | 0.1431 | 0.1160 |
| Wide sort | 1.6573 | 1.0285 | 0.9140 |
| Wide collate | 0.3310 | 0.1698 | 0.1678 |
| Wide math | 0.7882 | 0.2592 | 0.2460 |
| Wide head | 0.0595 | 0.0588 | 0.0402 |
| Wide cat | 0.8581 | 0.3443 | 0.3249 |
| Wide file | 0.7409 | 0.2349 | 0.2201 |

## Sorting and grouping in the same pipeline

The combined case divides value by three, filters, sorts numerically on
the computed score, doubles the score and sums by team. The 500,000-row
wide sort spills to disk. All three modes gave the same output hash on
all three platforms. Each cell gives median wall / total child CPU
seconds, with the range over five trials. One narrow Linux trial fell
back to JSON and is included in the range.

| Platform | Rows | Ordinary | Automatic | Explicit |
| --- | --- | ---: | ---: | ---: |
| Linux | Narrow | 0.4699 (0.4324–0.4944) / 1.0298 (1.0118–1.0434) | 0.2144 (0.2122–0.4539) / 0.8651 (0.8620–1.0431) | 0.2098 (0.2094–0.2114) / 0.8457 (0.8416–0.8684) |
| Linux | Wide | 1.1293 (1.0991–1.1727) / 3.1803 (3.1566–3.2271) | 0.4700 (0.4595–0.4732) / 1.4636 (1.4224–1.4762) | 0.4629 (0.4614–0.4654) / 1.4468 (1.4336–1.4573) |
| macOS | Narrow | 0.1315 (0.1295–0.1365) / 0.5996 (0.5951–0.6060) | 0.1149 (0.1142–0.1184) / 0.4731 (0.4696–0.4758) | 0.1127 (0.1122–0.1141) / 0.4497 (0.4479–0.4541) |
| macOS | Wide | 0.5147 (0.5096–0.5174) / 2.4583 (2.4206–2.4625) | 0.2588 (0.2535–0.2673) / 0.9193 (0.8890–0.9233) | 0.2552 (0.2530–0.2704) / 0.8922 (0.8871–0.9049) |
| Windows | Narrow | 0.4233 (0.4051–0.4588) / 1.3594 (1.2500–1.5000) | 0.3394 (0.3227–0.3474) / 1.3125 (1.1875–1.3594) | 0.3293 (0.3105–0.3475) / 1.2344 (1.1875–1.2812) |
| Windows | Wide | 1.7640 (1.6814–2.1071) / 3.9531 (3.7812–4.0781) | 1.0395 (0.7505–1.6102) / 2.1562 (2.0625–2.2812) | 0.7803 (0.7662–1.2489) / 2.1250 (1.9844–2.2812) |

## Can two shells have the same pipe ID?

Treat every lookup key as a hint. A number can be reused after close.
An endpoint name alone never proves the identity or exclusivity of a pipe.

**Linux.** A pipefs device and inode identify the live pipe for lookup.
An abstract Unix socket name also includes the UID and JSON mode.
Both peers check kernel credentials, executable identity, the same
direct shell parent, matching PID, user, network and mount namespaces,
opposite descriptor directions and the actual pipe behind each fd.
A fresh one-byte advisory open-file-description lock on stdout must be
visible via stdin at the exact chosen offset. This tests the live inode
without sending a probe byte through the pipeline. A stale or occupied
socket name cannot authorize a switch.

The reader checks the parent and every visible same-user process new enough to have inherited the pipe, including writers that reopened it through procfs. Only the two expected descriptors may be present.
A grandchild can outlive that tree. Each participant watches its original
end with epoll and opens a second description of the same pipe before
replacing the first. The watch disappears only on the final close of
the original description. A surviving watch detects an inherited or
duplicated end even in another process namespace. The replacement keeps
the pipe continuously open. Failure to verify means JSON.

**macOS.** Darwin provides reciprocal live pipe handles through
`PROC_PIDFDPIPEINFO`, peer PID and UID on a Unix socket and a shared
descriptor via SCM_RIGHTS. The kernel's `PROC_FP_SHARED` bit identifies
a subshell retaining stdin. Numeric handles can be recycled. Both peers
verify the reciprocal handles, executable, credentials and common shell
parent before accepting a connection. A socket in the private per-user
directory that already exists is left untouched and causes JSON fallback.

**Windows.** The anonymous pipe can have an empty name. Its
`FileInternalInformation` index is a lookup hint only. The reader creates
a local-only named control pipe and publishes a fresh random name component
on the original kernel connection using `FSCTL_PIPE_SET_CONNECTION_ATTRIBUTE`.
Only the live client end can obtain that hint for the handshake.
An existing attribute causes fallback. The peers check server and client
roles, process IDs from the control pipe, user SID, session and executable
path. Both ends need a single kernel handle. An unsupported query, a
PowerShell text adapter or an inherited extra handle keeps ordinary IO.
In particular, cmd.exe can leave extra read handles in later children.
Two-stage cmd.exe pipelines and longer pipelines with one owner per end
can switch. Do not assume a longer cmd.exe pipeline will switch.

The upstream client holds a process handle for its verified downstream
peer while duplicating the destination. The peer keeps that destination
open until commitment. Only disk and pipe handles can be transferred.
This avoids the old temporary file, memory mapping and 512 MiB staging
limit. Each participant blocks on the control channel for completion.

To try it from cmd.exe, run

```bat
set RECS_PIPE_HANDOFF=1
set RECS_TRACE_HANDOFF=1
recs grep 1 <rows.jsonl | recs grep 1 >result.jsonl
```

## Verification

Run `python3 native/tests/collapse.py native/target/release/recs` on Linux or macOS.
It checks output, stderr, Bash PIPESTATUS, pipefail and the unread suffix.
On both systems it checks chain status and a single diagnostic on errors. Cases include competing
shells, a squatted discovery address, retained and reparented writers,
redirection, limited output, malformed input and short and long consumers.

On Windows run `python native/tests/collapse_windows.py`. The suite uses
cmd.exe for concurrent shell runs. Since cmd.exe lacks PIPESTATUS, the
harness also launches native children with dedicated pipes and records
each exit code and the rightmost nonzero code. It checks stale attributes,
retained handles, output bytes, stderr and the remaining input after a
short reader exits. A live input test requires the first row to reach
the output before the writer sends its second row.

For Windows timings, run `py -3 native/bench/collapse.py native/target/release/recs.exe`.
The launcher gives each child its own end of a native pipe. Python readers
stand in for head and cat, so their startup cost is part of all three
modes. CPU time sums the children's kernel and user time via GetProcessTimes.
