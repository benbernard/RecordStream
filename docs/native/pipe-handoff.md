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

The first command runs the borrowed chain with its own thread budget.
One validated record layout and a pending field edit suffice across all
stages. The shell still owns each process. A filter returns 1 if no row
passed it, even when a later transform returns 0. For these operations
the furthest stage any row reached tells us which filters emitted a row.

## When it switches

* Direct shell siblings using the same native executable can negotiate
  up to 32 stages of simple scalar grep tests and literal string
  assignments. Referenced keys must exist exactly. The fast evaluator
  handles one distinct edited field per row.
* The source needs seekable regular-file stdin. Both input and final
  output must fit within 512 MiB each. The sink accepts an empty regular output at offset zero for which
  space can be reserved. Unix also accepts a terminal or null device. The optimizable links must all be ordinary
  anonymous pipes. An intermediate redirect, pipe shared with stderr,
  tee, an old binary, another program or an unknown endpoint prevents
  negotiation. No shell command text is executed on behalf of a peer.
* The source reads by offset, leaving the shared cursor untouched.
  Workers return batches in order. Only final stdout bytes are staged in
  a sealed memory file on Linux, an unlinked file on macOS or a
  read-only file mapping on Windows. Unix passes a descriptor and
  Windows passes a fresh mapping name over the private channel. No intermediate record crosses a process boundary.
  The sink reserves space before voting ready. Each ready process waits
  for a commit or a closed channel. The source advances the cursor only
  after all stages are ready.
* Any unsupported expression, layout miss that cannot be learned, bad
  record, handshake failure or resource limit detected before commit
  leaves the ordinary processes to run. Each then writes its own output
  and diagnostics, including multiple failures. A pipe to `head` never
  qualifies, preserving SIGPIPE and any suffix for a later reader.
  After commitment a broken connection is an error. Restarting could
  duplicate visible output.

This trades memory and time to first output for lower total work.
Prefer an explicit parallel `recs chain` when possible. It can stream,
avoids the final staging copy and has the status of its last operation.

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
