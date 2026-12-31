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
* A group can have up to 32 stages and an 8 KiB control plan. Unsupported
  options, language runtimes, named inputs and incompatible JSON modes can divide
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
  use the ordered row path described below.

## Which commands can join

The leader builds a plan before it sends the commit signal. A committed
automatic group never calls the general chain frame reader or writer.
The scalar and projected paths above still do their work in parallel.
For mixed operations workers decode JSON blocks ahead and the coordinator
moves records through the existing ordered callbacks. State changes and
end-of-stream callbacks stay in order. A callback that needs to retain
a row or emit several rows may clone fields. That path is not zero-copy.
Raw byte importers run their own parsers. Stateful grouping, pivoting
and sorting still retain data. The mixed-operation sort keeps owned
rows in memory. Only the projected sort has the external spill path.

| Role | Native commands |
| --- | --- |
| First stage | fromapache, fromarchive, fromarrow, fromparquet, fromatomfeed, fromcsv, fromdb (SQLite), fromfixed, fromjsonarray, fromkv, frommongo, frommultire, fromps, fromre, fromsplit, fromtcpdump, fromxferlog, fromxls, fromxml |
| Records | annotate, asofjoin, assert, collate, decollate, delta, expandjson, flatten, grep, join, normalizetime, parsedate, sort, stream2table, substream, topn, toptable with --records, validate, xform |
| Final rendering or storage | eval, toarrow, tochart, tocsv, todb (SQLite), tofiles, togdgraph, tognuplot, tohtml, toindex, tojsonarray, tojsonl, toparquet, toprettyprint, toptable, totable |
| Explicit chain inside a pipe | Native scalar and projected sort or aggregate plans can be flattened into the outer group. |

This table describes command families. Options still have to compile.
For example, the SQLite shorthand takes native rows in a transaction.
An index or shard validates the actual bytes to be stored. Arrow and
Parquet writers pull typed rows from a bounded queue, with an explicit
end marker before publication. An array importer retains the current
array until its closing bracket because a truncated last array must be
discarded even when it contains complete objects.

### Remaining boundaries

* `generate` runs an arbitrary command per row, potentially inheriting
  stdin. `multiplex` creates independent per-bucket subpipelines with
  private identities and arbitrary programs. Their existing contracts
  do not expose a native row callback for the whole operation.
* Arbitrary Perl or JavaScript, explicit language modes, dynamic
  aggregators and clumpers, join callbacks and general `chain` programs
  can require interpreter state and object identity. They stay outside
  the typed plan. A neighbouring pair of eligible stages can still join.
* `fromarrow` and `fromparquet` accept single regular files with projected
  Int64, Float64, Boolean or UTF-8 columns. The leader checks the schema
  on an open file before commit. Probing a non-seekable Arrow stream
  would consume its header. Partitioned inputs and arbitrary third-party
  schemas, including dictionary, nested and temporal columns, still use
  Arrow's JSON writer. Remote SQL drivers lack the SQLite row interface. These are
  implementation gaps. There is no requirement that future versions
  use intermediate JSON for these cases.
* A source may only start a group. A renderer or storage command must
  end one. Ordinary record commands with separate positional input files
  and unsupported filename or driver options keep their own input scope.
  The TypeScript CLI has different key and number semantics and does
  not opt in. Help, examples, story, aliases, Explorer and database
  driver help are not streaming record operations.

Keep the switch opt-in. The timing matrix measures the parallel paths,
not a speed guarantee for every callback. It uses a repeating 4,096-row
block with 128 distinct input values. For a bound expression with a
single integer dependency each worker can reuse up to 256 edit sets.
Each hit validates the current record and copies untouched fields from
that record. Collisions and other scalar types use ordinary evaluation.
High-cardinality input will see fewer hits. Adjacent equal keys in a
count-only projected group can also share one bucket update. Sums,
eviction, incremental output and custom clumpers do not use that shortcut.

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

## Three-way measurements

Run `python3 native/bench/collapse.py native/target/release/recs --trials 5`.
Each trial alternates the order of ordinary pipes, automatic groups and
explicit chains. Every mode uses 500,000 rows and `-j 6`. Wide rows add
20 strings to id, team and value. The six-stage pipeline runs one
assignment, a filter and four more assignments ending in head, a copying
program or a file. Sort runs between pairs of filters and assignments.
Collate counts by the assigned team. Math divides value by three,
doubles the result and filters. Combined divides, filters, sorts by the
computed score, doubles the score and sums by team.

Each cell gives median elapsed seconds (range) / median total child CPU
seconds (range). The harness checks matching SHA-256 output hashes in all
three modes, even when discovery fails. Every case matched. These runs
measure the scalar and projected engines. The later binary and renderer
adapters have separate byte comparisons.

### Linux

Idle daro, Core i5-9500, six cores. Two narrow sort runs used plain pipes. All other runs formed one group. Both misses are included.

| Rows | Case | Ordinary | Automatic | Explicit |
| --- | --- | ---: | ---: | ---: |
| Narrow | sort | 0.3613 (0.3457-0.3776) / 0.7104 (0.6856-0.7178) | 0.2254 (0.2212-0.3709) / 0.5078 (0.4976-0.7195) | 0.2162 (0.2149-0.2402) / 0.4688 (0.4599-0.5017) |
| Narrow | collate | 0.1139 (0.1095-0.1180) / 0.3021 (0.2939-0.3131) | 0.0311 (0.0309-0.0313) / 0.1476 (0.1469-0.1480) | 0.0278 (0.0276-0.0278) / 0.1352 (0.1338-0.1355) |
| Narrow | combined | 0.4331 (0.4285-0.4748) / 0.9981 (0.9913-1.0208) | 0.2007 (0.1997-0.2253) / 0.7646 (0.7592-0.7744) | 0.1973 (0.1964-0.2454) / 0.7436 (0.7411-0.7534) |
| Narrow | math | 0.2100 (0.1732-0.2785) / 0.6045 (0.5947-0.6087) | 0.0390 (0.0386-0.0393) / 0.1410 (0.1409-0.1424) | 0.0356 (0.0349-0.0362) / 0.1303 (0.1291-0.1320) |
| Narrow | head | 0.0242 (0.0218-0.0265) / 0.1005 (0.0984-0.1098) | 0.0103 (0.0102-0.0111) / 0.0368 (0.0361-0.0373) | 0.0044 (0.0044-0.0045) / 0.0067 (0.0067-0.0068) |
| Narrow | cat | 0.1722 (0.1679-0.1806) / 0.6298 (0.6078-0.6472) | 0.0772 (0.0748-0.0824) / 0.3131 (0.3119-0.3163) | 0.0704 (0.0702-0.0733) / 0.2870 (0.2869-0.2876) |
| Narrow | file | 0.1674 (0.1641-0.1703) / 0.6136 (0.6029-0.6231) | 0.0704 (0.0694-0.0739) / 0.3114 (0.3048-0.3133) | 0.0657 (0.0653-0.0665) / 0.2808 (0.2791-0.2836) |
| Wide | sort | 1.0048 (0.9838-1.0524) / 2.5614 (2.5416-2.5867) | 0.5270 (0.5159-0.5416) / 1.2587 (1.2427-1.2907) | 0.5109 (0.5094-0.5191) / 1.2203 (1.2169-1.2271) |
| Wide | collate | 0.3256 (0.3164-0.3269) / 1.2034 (1.1879-1.2058) | 0.0596 (0.0589-0.0636) / 0.3160 (0.3150-0.3178) | 0.0559 (0.0557-0.0561) / 0.3036 (0.3032-0.3044) |
| Wide | combined | 1.0636 (1.0330-1.0698) / 3.0704 (3.0585-3.0858) | 0.4628 (0.4585-0.4740) / 1.3555 (1.3447-1.3777) | 0.4520 (0.4468-0.5067) / 1.3333 (1.3122-1.3424) |
| Wide | math | 0.5402 (0.5305-0.5491) / 1.8751 (1.8528-1.9062) | 0.1112 (0.1089-0.1116) / 0.5992 (0.5977-0.6030) | 0.1080 (0.1066-0.1585) / 0.5892 (0.5857-0.6059) |
| Wide | head | 0.0155 (0.0138-0.0167) / 0.0595 (0.0586-0.0632) | 0.0103 (0.0090-0.0107) / 0.0358 (0.0349-0.0372) | 0.0044 (0.0043-0.0045) / 0.0065 (0.0065-0.0066) |
| Wide | cat | 0.8139 (0.7957-0.9142) / 3.0705 (3.0471-3.0870) | 0.1934 (0.1679-0.1972) / 0.8286 (0.8215-0.8357) | 0.1793 (0.1683-0.1873) / 0.8064 (0.8012-0.8087) |
| Wide | file | 0.7779 (0.7744-0.8027) / 2.9973 (2.9847-3.0101) | 0.1305 (0.1298-0.1382) / 0.7362 (0.7333-0.7414) | 0.1306 (0.1275-0.1390) / 0.7220 (0.7180-0.7472) |

### Apple Silicon

M4 Mac mini, idle user session, /bin/bash. All 70 runs formed one group. A 0.30 second pause between samples allowed disk writeback outside the timed interval. In an earlier run without pauses wide math varied from 0.090 to 0.685 s automatically and one trial split the group.

| Rows | Case | Ordinary | Automatic | Explicit |
| --- | --- | ---: | ---: | ---: |
| Narrow | sort | 0.1665 (0.1612-0.1678) / 0.5039 (0.4892-0.5045) | 0.1175 (0.1165-0.1184) / 0.3470 (0.3429-0.3485) | 0.1186 (0.1164-0.1191) / 0.2970 (0.2878-0.3005) |
| Narrow | collate | 0.0781 (0.0752-0.0798) / 0.3189 (0.3091-0.3202) | 0.0538 (0.0518-0.0549) / 0.1936 (0.1852-0.1988) | 0.0517 (0.0498-0.0530) / 0.1580 (0.1548-0.1606) |
| Narrow | combined | 0.1671 (0.1618-0.1781) / 0.7324 (0.7150-0.7394) | 0.1410 (0.1395-0.1428) / 0.5501 (0.5481-0.5587) | 0.1386 (0.1358-0.1406) / 0.4973 (0.4879-0.5070) |
| Narrow | math | 0.0979 (0.0954-0.1024) / 0.5076 (0.5000-0.5264) | 0.0589 (0.0564-0.0600) / 0.1831 (0.1792-0.1904) | 0.0567 (0.0537-0.0578) / 0.1553 (0.1485-0.1641) |
| Narrow | head | 0.0477 (0.0457-0.0535) / 0.1806 (0.1754-0.1839) | 0.0322 (0.0296-0.0366) / 0.0929 (0.0890-0.0938) | 0.0288 (0.0277-0.0295) / 0.0272 (0.0255-0.0287) |
| Narrow | cat | 0.0958 (0.0815-0.0976) / 0.6245 (0.5670-0.6340) | 0.0840 (0.0829-0.0871) / 0.3504 (0.3401-0.3607) | 0.0837 (0.0826-0.0851) / 0.2927 (0.2822-0.2967) |
| Narrow | file | 0.0969 (0.0933-0.0996) / 0.6162 (0.6041-0.6265) | 0.0818 (0.0801-0.0831) / 0.3411 (0.3278-0.3426) | 0.0793 (0.0778-0.0819) / 0.2754 (0.2743-0.2914) |
| Wide | sort | 0.5576 (0.5574-0.5792) / 2.0396 (2.0312-2.0481) | 0.3005 (0.2962-0.3030) / 0.9244 (0.9021-0.9352) | 0.2954 (0.2895-0.3025) / 0.8552 (0.8486-0.8744) |
| Wide | collate | 0.2096 (0.2049-0.2118) / 1.0837 (1.0648-1.1075) | 0.0875 (0.0856-0.0884) / 0.3970 (0.3879-0.3981) | 0.0855 (0.0831-0.0863) / 0.3583 (0.3521-0.3598) |
| Wide | combined | 0.5484 (0.5428-0.5650) / 2.5712 (2.5556-2.5920) | 0.2888 (0.2864-0.2976) / 0.9068 (0.8894-0.9337) | 0.2921 (0.2884-0.2972) / 0.8691 (0.8535-0.8822) |
| Wide | math | 0.2817 (0.2724-0.3007) / 1.6076 (1.6015-1.6238) | 0.1191 (0.1171-0.1829) / 0.5635 (0.5457-0.5744) | 0.1152 (0.1140-0.1176) / 0.5329 (0.5226-0.5445) |
| Wide | head | 0.0379 (0.0361-0.0444) / 0.1408 (0.1396-0.1506) | 0.0323 (0.0302-0.0342) / 0.0970 (0.0926-0.1000) | 0.0283 (0.0262-0.0305) / 0.0271 (0.0249-0.0288) |
| Wide | cat | 0.4183 (0.4032-0.4336) / 3.0375 (2.9996-3.0512) | 0.1445 (0.1392-0.1605) / 0.7400 (0.7342-0.7844) | 0.1401 (0.1379-0.1443) / 0.6840 (0.6737-0.6969) |
| Wide | file | 0.4052 (0.3995-0.4056) / 2.9382 (2.9096-2.9447) | 0.1300 (0.1249-0.1341) / 0.6560 (0.6378-0.6732) | 0.1291 (0.1277-0.1317) / 0.6018 (0.5845-0.6163) |

### Windows

x64 runner in session zero, one native handle owner per endpoint. All 70 runs formed one group. Python stands in for head and cat in every mode. The closest full-read limit was narrow math, 57.1 ms versus 47.3 ms explicit (+20.7%). Before caching repeated numeric edits the same comparison was 135.5 versus 122.5 ms, with ordinary pipes at 107.1 ms.

| Rows | Case | Ordinary | Automatic | Explicit |
| --- | --- | ---: | ---: | ---: |
| Narrow | sort | 0.3240 (0.3021-0.4022) / 0.9219 (0.6875-1.1250) | 0.2603 (0.2534-0.3038) / 0.7344 (0.7031-0.8750) | 0.2860 (0.2456-0.3240) / 0.6562 (0.6094-0.7031) |
| Narrow | collate | 0.0991 (0.0898-0.1085) / 0.4062 (0.3594-0.5156) | 0.0642 (0.0595-0.0683) / 0.2969 (0.2188-0.3125) | 0.0597 (0.0511-0.0735) / 0.2031 (0.2031-0.3750) |
| Narrow | combined | 0.4189 (0.3937-0.4638) / 1.3594 (1.1562-1.5469) | 0.3143 (0.3128-0.3259) / 1.1875 (1.1250-1.2969) | 0.2983 (0.2959-0.3109) / 1.0625 (1.0469-1.1250) |
| Narrow | math | 0.1093 (0.1054-0.1138) / 0.8750 (0.7031-1.0469) | 0.0571 (0.0503-0.0594) / 0.2188 (0.1875-0.2812) | 0.0473 (0.0472-0.0491) / 0.1719 (0.1250-0.2031) |
| Narrow | head | 0.0563 (0.0550-0.0616) / 0.1406 (0.1094-0.1719) | 0.0558 (0.0551-0.0559) / 0.1562 (0.0938-0.1719) | 0.0362 (0.0341-0.0398) / 0.0312 (0.0312-0.0938) |
| Narrow | cat | 0.1873 (0.1709-0.2074) / 1.0938 (0.8281-1.1250) | 0.1755 (0.1662-0.1855) / 0.7500 (0.5781-0.7969) | 0.1622 (0.1496-0.1878) / 0.5781 (0.5312-0.7344) |
| Narrow | file | 0.1412 (0.1340-0.1827) / 0.9531 (0.7812-1.1719) | 0.1300 (0.1120-0.1461) / 0.5625 (0.4844-0.6094) | 0.1135 (0.1128-0.1199) / 0.5156 (0.5000-0.5312) |
| Wide | sort | 1.2128 (1.1338-1.4366) / 3.2344 (3.0000-3.5156) | 0.8144 (0.7765-0.9165) / 1.9219 (1.7812-1.9844) | 0.7999 (0.7805-0.8099) / 1.8125 (1.7812-1.8281) |
| Wide | collate | 0.3081 (0.2969-0.3341) / 1.5781 (1.4844-1.7188) | 0.1040 (0.1009-0.1099) / 0.5156 (0.4531-0.5781) | 0.0957 (0.0927-0.1053) / 0.4844 (0.4688-0.5469) |
| Wide | combined | 1.7916 (1.7480-1.8426) / 4.0938 (3.8750-4.3750) | 0.8728 (0.7922-0.8875) / 2.0000 (1.8906-2.2188) | 0.7662 (0.7250-0.9680) / 1.8594 (1.8125-1.9688) |
| Wide | math | 0.7676 (0.7263-0.8034) / 2.5781 (2.3906-2.8125) | 0.1898 (0.1843-0.1999) / 0.9062 (0.7812-1.0312) | 0.1857 (0.1739-0.2047) / 0.8906 (0.6562-0.9375) |
| Wide | head | 0.0594 (0.0554-0.0633) / 0.1094 (0.0781-0.2031) | 0.0594 (0.0547-0.0621) / 0.1406 (0.1094-0.3281) | 0.0377 (0.0337-0.0429) / 0.0469 (0.0312-0.0625) |
| Wide | cat | 0.7355 (0.7066-0.8306) / 3.9531 (3.4844-4.2188) | 0.2913 (0.2812-0.3196) / 1.4062 (1.3438-1.5156) | 0.2977 (0.2936-0.3113) / 1.3750 (1.2969-1.4375) |
| Wide | file | 0.6876 (0.6556-0.7841) / 4.1250 (3.5000-4.2812) | 0.2278 (0.2208-0.2374) / 1.2500 (1.1094-1.3594) | 0.2236 (0.2030-0.2284) / 1.2188 (1.0625-1.2500) |

The shell launches a process per stage before negotiation. Head can
finish before the saved work repays those launches. On Windows the wide
head medians tied at 59.4 ms, and the explicit chain took 37.7 ms.
A small median difference within overlapping ranges does not establish
a reliable improvement.

### Windows shell probes

`py -3 native/bench/windows_shells.py native/target/release/recs.exe`
runs 50,000 narrow rows through two, three and six pass-through filters.
It checks hashes, counts participants and includes shell startup.
The shell timings below are medians of three runs in seconds. The
explicit-chain timing in the main table uses a different workload.

| Shell | Stages | Ordinary | Opt-in | Joined stages |
| --- | ---: | ---: | ---: | ---: |
| cmd.exe | 2 | 0.0497 | 0.0538 | 2 |
| cmd.exe | 3 | 0.0506 | 0.0626 | 0 |
| cmd.exe | 6 | 0.0678 | 0.0701 | 0 |
| powershell.exe | 2 | 1.061 | 1.0271 | 0 |
| powershell.exe | 3 | 1.848 | 1.8158 | 0 |
| powershell.exe | 6 | 4.1253 | 4.0085 | 0 |

Before the guard, only one pair joined in longer cmd.exe pipelines.
Three stages took 57.9 ms compared with 46.0 ms ordinary and six took
75.6 ms compared with 69.4 ms. Intermediate cmd.exe processes now
decline discovery. Endpoints can still spend time looking for a peer.
Windows PowerShell inserted text adapters. No stages joined. PowerShell
7 was unavailable on this runner. Two-stage cmd.exe remains eligible
but this small workload has no dependable gain.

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
Two-stage cmd.exe pipelines and longer native pipelines launched with
single-owner handles can switch. Intermediate cmd.exe and PowerShell
links are deliberately excluded as described above.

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

Run `python3 native/tests/collapse_rows.py` on all three systems. It
compares stdout, database contents and output files, and requires one
leader and a trace from every process. A silent fallback cannot pass.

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
