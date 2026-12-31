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

The first command of each group runs the chain with its own thread budget.
Simple predicates and a single pending edit share a borrowed record layout. The shell still owns each process. A filter returns 1 if no row
passed it, even when a later transform returns 0. For these operations
the furthest stage any row reached tells us which filters emitted a row.

## When it switches

* Direct shell siblings using the same native executable can negotiate
  up to 32 stages of simple scalar grep tests and literal string
  assignments. Referenced keys must exist exactly. The fast evaluator
  handles one distinct edited field per row.
* Linux also accepts arithmetic, multiple assignments, scalar functions
  and inverted filters. Those groups use one owned record with the same
  numeric rounding as a public JSON boundary. A short-circuit expression,
  nested path or ambiguous binding can require the ordinary evaluator.
* Other native operations keep their own process, state, diagnostics
  and standard streams. A verified neighbour that needs JSON answers
  with an empty plan. This ends the group immediately before it.
  For example, `xform | grep | sort | grep | xform` can run as two
  parallel pairs separated by a normal sort. The two links touching
  sort carry real JSON. Each group discovers its neighbours independently.
  Explicit language selection, short-circuit predicates and interpreted
  transforms also keep their own JSON boundaries. Multiple such commands
  can separate independent groups within a single shell pipeline.
  A named input stays with its owner. Nothing attempts to consume a
  shell pipe on behalf of a command that opens a different file.
* On Linux the first stage reads stdin directly, including pipes and
  files that grow while it reads. As in a normal command, EOF ends input.
  The sink can write to a regular file, a terminal or the null device.
  Unknown downstream consumers such as `head` still use ordinary pipes.
  The source uses a bounded window of ordered work and sends only final
  stdout bytes over a private socket to the sink. Each complete batch is
  flushed before waiting for more input. There is no whole-file staging,
  seek or size limit. An individual record must fit in memory.
* If a worker encounters an unfamiliar shape or bad input, it hands
  the first unpublished piece and all read-ahead back to the first
  process. Each stage resumes on its original descriptors with its
  previous filter status and key binding. A bad line is diagnosed by
  the stage that read it. Completed output is never replayed.
* macOS still reads seekable stdin by offset and stages the final bytes
  in an unlinked temporary file. Input and output are limited to 512 MiB
  each. The sink accepts an empty regular file with reservable space, a
  terminal or the null device. The source advances the shared offset
  only after all stages are ready.
* Windows also needs regular input and an empty regular output and
  uses the same 512 MiB limits. The leader retains a read-only mapping
  of final bytes until the sink finishes. Both Windows and macOS keep
  ordinary streams for early consumers and stateful operations.
* Only verified, exclusive anonymous pipes can be bypassed. A redirect,
  shared pipe, non-native program or old binary keeps its ordinary byte
  stream. No shell command text is executed on behalf of a peer.

On idle daro, five runs of six stages with 500,000 wide records at
`-j 6` gave these medians and ranges in seconds. All output hashes matched.

| Mode | Wall | CPU |
| --- | --- | --- |
| Ordinary JSON | 0.800 (0.798–0.817) | 3.041 (3.027–3.045) |
| Linux streaming collapse | 0.223 (0.210–0.259) | 0.923 (0.910–0.938) |
| Explicit chain | 0.130 (0.129–0.131) | 0.727 (0.724–0.733) |

On 500,000 narrow rows, the benefit varies with the work. Five runs on
the same machine at `-j 6` gave the following medians in seconds with
matching hashes. The arithmetic group spends more CPU on owned values
and public numeric conversions. Keep the switch opt-in.

| Operations | Ordinary wall / CPU | Grouped wall / CPU |
| --- | --- | --- |
| Two pairs around sort | 0.357 / 0.691 | 0.398 / 0.653 |
| Divide, multiply, filter | 0.217 / 0.604 | 0.226 / 1.284 |
| Assign, filter, collate | 0.116 / 0.304 | 0.104 / 0.278 |

## Why unknown consumers stay on JSON

A reader can exit after any byte. Changing the available buffer space
changed which writers got SIGPIPE. The relay in v0.1.25 kept the pipes
but evaluated blocks again and copied them through every process. With
six narrow stages and `head -n1` that took 0.096 seconds versus 0.037
ordinarily. With `cat` it took 0.276 versus 0.146.

Linux now starts discovery from the sink. A stage opens its input
listener only after locating its downstream socket or identifying an
eligible output. An unknown consumer leaves the processes on ordinary
pipes, including their original buffering and exit handling. The 4 ms
retry intervals overlap. That startup cost is visible for short jobs.

Five alternating trials on idle daro, 500,000 records, six commands
at `-j 6`. The commands assign team, filter positive values and repeat
the assignment four times. Each cell gives median wall / CPU seconds.
All three modes matched hashes. The two shell modes also matched
every exit status. Only regular output triggered automatic collapse.

| Records and reader | Ordinary | Automatic | Explicit chain |
| --- | --- | --- | --- |
| Narrow, head | 0.0245 / 0.1030 | 0.0275 / 0.1029 | 0.0325 / 0.1580 |
| Narrow, cat | 0.1660 / 0.6139 | 0.1736 / 0.6141 | 0.0669 / 0.2698 |
| Narrow, file | 0.1681 / 0.6155 | 0.0572 / 0.2986 | 0.0622 / 0.2608 |
| Wide, head | 0.0169 / 0.0594 | 0.0208 / 0.0618 | 0.0125 / 0.0486 |
| Wide, cat | 0.8383 / 3.1188 | 0.8300 / 3.1366 | 0.1788 / 0.8078 |
| Wide, file | 0.7995 / 3.0473 | 0.2148 / 0.9094 | 0.1288 / 0.7195 |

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

The peers check the parent and every visible same-user process new enough to have inherited the pipe, including writers that reopened it through procfs. Only the two expected descriptors may be present.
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

To try it from cmd.exe with a regular input and an empty output, run

```bat
set RECS_PIPE_HANDOFF=1
set RECS_TRACE_HANDOFF=1
recs grep 1 <rows.jsonl | recs grep 1 >result.jsonl
```

## Verification

Run `python3 native/tests/collapse.py native/target/release/recs` on Linux or macOS.
It compares output, per-stage stderr, Bash PIPESTATUS, pipefail and the
unread suffix, then checks commitment separately. Cases include competing
shells, a squatted discovery address, retained and reparented writers,
redirection, limited output, malformed input and short and long consumers.

On Windows run `python native/tests/collapse_windows.py`. The suite uses
cmd.exe for concurrent shell runs. Since cmd.exe lacks PIPESTATUS, the
harness also launches native children with dedicated pipes and records
each exit code and the rightmost nonzero code. It checks stale attributes,
retained handles, output bytes, stderr and the remaining input after a
short reader exits.
