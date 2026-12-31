# Native recs

**Opt-in implementation.** The release build produces a
single Rust executable. Neither the Perl nor the TypeScript recs CLI is
bundled or invoked. There is no input replay. The reference implementations
are required for the differential tests.

* [Opt-in shell pipeline collapse](pipe-handoff.md) explains discovery, fallback and per-stage status.
* [Intentional differences from Perl](intentional-differences.md) explain
  numeric accuracy, join keys, Unicode and process-dependent behavior.
* [Database commands](databases.md) include SQLite creation with
  `recs todb sales.db`, PostgreSQL and MySQL.
* [Command examples and three-way differences](coverage.md) cover 44 Perl
  command names. The [option ledger](results/options.csv) lists the engine,
  reference status, native status and test method for 638 flag spellings.
  [Review notes](review.md) distinguish live comparisons from plan tests.
* [Streaming JSON measurements](json-stream.md) cover repeated layouts,
  changing keys, full validation, CLI timings and shell pipelines.
* [Using more than one core](multicore.md) describes `-j N`, which commands
  run on several threads, what each core buys and what stays on one.
* [Native against Perl and TypeScript](comparison.md) times the three
  implementations on the same inputs on an idle machine, with CPU seconds,
  peak memory and a record-by-record comparison of their outputs.
* [Parser research](parsing.md) compares Rust and handwritten SIMD.
  [Performance and reproduction](performance.md) tracks small invocations,
  the 1 GB and 10 GB corpora, memory use and the separate integer control.
* The local run recorded at `73e0610b` passed 1,073 comparisons with
  JSON::PP and 734 data cases with each XS decoder. Those totals include 12 intentional arithmetic
  differences with PP, 30 with Cpanel::JSON::XS and 20 with JSON::XS.
  All 66 optional driver cases passed.
  The [isolated mixed-input checks](../../native/tests/mixed.py) passed
  38/38 with no executables on PATH, including no snippet interpreter.
  The [isolated install](results/isolated.json) passed 54/54 checks
  covering all 44 Perl commands, the four additional TS data commands,
  TS aliases, help, version and Explorer sessions. The suites overlap.
  The [original test mapping](tests.md) reports
  2,564 checks across 75 Perl files and 1,898 TS cases in 100 files.
  Only 909 of the mapped rows are labeled plain CLI checks. The rest
  include adapter, registry, source inspection, error and Rust unit checks.

## What passed

The [recorded run](coverage.md) at `73e0610b` covered 1,139 main and driver
cases. **997 matched Perl** on stdout, diagnostic category and exit
status. The other **142** passed a specific
exception check. They include 70 TS extensions, 24 help differences,
29 Unicode and packet encoding cases, 12 arithmetic cases, three
decoder differences and four checks involving changing addresses.
[The case ledger](coverage.md#case-ledger) marks each one. TS differed
from Perl in 945 of the 1,139 cases, including all 301 help cases.
These counts depend on installed Perl modules. For example, the two
`fromatomfeed` help comparisons match when Perl can load its feed
reader. Without the required modules, Perl reports a dependency error.

All 1,139 comparisons used Rust for command processing. Of those,
1,113 needed no snippet interpreter. The others evaluated user programs
in Perl (14), Node (7) or Python (5).
The [option audit](review.md#command-line-and-option-audit) checks a
representative use of each of 638 flag spellings. Four have plan checks
only, covering Oracle and MongoDB credentials. The [original suites](tests.md)
are counted separately from the three-way CLI comparisons.

## Measured performance

The [full comparison](results/tables.md) covers 15 operations and
[224 measured rows](results/measurements.csv). Rust used eight physical
cores for `grep '{{value}} > 49'` on 10 GB of mixed JSONL. It took
**10.274 s** at **3,851,605 records/s**.
The wall-time ratios were 30.9× versus Perl XS and
8.3× versus compiled TS. CPU-time ratios were
4.6× and 1.3× respectively.

| Engine | Bare launch | 1 GB mixed grep | 10 GB mixed grep | 10 GB CPU |
|---|---:|---:|---:|---:|
| perl | 44.573 ms | 32.435 s (122,116/s) | 317.267 s (124,726/s) | 316.717 s |
| ts | 101.231 ms | 8.317 s (476,237/s) | 85.177 s (464,580/s) | 88.241 s |
| rust | 2.017 ms | 0.980 s (4,040,209/s) | 10.274 s (3,851,605/s) | 69.047 s |

The timed Rust source is `55a07a4`. The large Perl baselines ran in
concurrent pinned lanes. Rust and TS ran separately on CPUs 0–7.
The table reuses earlier Perl and TS throughput samples on the same
machine. It excludes interpreter-backed snippets. On a separate 100,000-row
test, the same filter inside a Perl `do` block took **705.122 ms**
through the Rust host and **441.805 ms** in the original Perl CLI.

Every native matrix invocation traced the Rust engine. One TS CSV trial
exceeded a 16 GiB memory guard. See [method and limits](performance.md)
and [paired interpreter timings](performance.md#snippet-overhead).

## Build and run

Only Rust and its build dependencies are needed to compile the executable.
For three-way tests, also build the TS CLI using Bun and install Perl and Python.

```sh
cargo build --release --locked --manifest-path native/Cargo.toml
printf '%s\n' '{"score":95.5}' | native/target/release/recs grep '{{score}} >= 90'
printf '%s\n' '{"score":95.5}' | native/target/release/recs xform --lang fast '.next = .score + 1'
native/target/release/recs help grep
```

The last help request follows Perl's convention of returning 1. The archive
includes the CLI and license files. No platform-specific database server
or external interpreter is installed by the archive.

[Native CI](../../.github/workflows/native.yml) builds Linux x64 and arm64,
macOS Intel and Apple silicon, and Windows x64 on pushes to `fast-recs`
and `master`. All five run Rust unit tests. Other pull requests that
trigger the workflow run both Linux builds and Windows. The `fast-recs`
pull request uses its push checks to avoid duplicate builds. Linux x64
also runs the three-CLI checks, optional driver tests, native coverage
check and a short benchmark.

### Installing the native recs

The native recs is opt-in. On each push to `master` the workflow attaches
five archives and `recs-native-SHA256SUMS` to the release that the
[release workflow](../../.github/workflows/release.yml) creates for that
commit: `recs-native-linux-x64.tar.gz`, `recs-native-linux-arm64.tar.gz`,
`recs-native-darwin-arm64.tar.gz`, `recs-native-darwin-x64.tar.gz` and
`recs-native-windows-x64.tar.gz`. Each holds the executable and its licenses.
The Linux executables need glibc 2.35 or later, as in Ubuntu 22.04 and
Debian 12.

The archives arrive after all five builds finish, later than the
TypeScript binaries of the same release. A failed build leaves that
release without them until the job is rerun.

On Linux and macOS, `NATIVE=1` selects the newest release that has the
native archives, or `VERSION`. It needs `curl` or `wget` and `tar`.

```sh
curl -fsSL https://raw.githubusercontent.com/benbernard/RecordStream/master/install.sh | NATIVE=1 bash
```

The installer checks the archive against the published SHA-256, runs the
binary, keeps it in `INSTALL_DIR/.recs-native-TAG-PLATFORM` and points
`INSTALL_DIR/recs` at it. `INSTALL_DIR` defaults to `/usr/local/bin` when
writable, otherwise `~/.local/bin`. A `recs` that was already there is
kept as `recs.previous`. The installer prints the command that switches
back, and `RESTORE=1` runs it:

```sh
curl -fsSL https://raw.githubusercontent.com/benbernard/RecordStream/master/install.sh | RESTORE=1 bash
```

On Windows x64, run this in PowerShell. It installs `recs.exe` in
`%LOCALAPPDATA%\Programs\recs`, adds that directory to the user `PATH`,
keeps an earlier `recs.exe` as `recs.previous.exe` and honors `VERSION`,
`INSTALL_DIR` and `RESTORE=1` the same way.

```powershell
irm https://raw.githubusercontent.com/benbernard/RecordStream/master/install.ps1 | iex
```

To try an unreleased build, use an authenticated GitHub CLI and the
run ID of a successful Native recs **push to `master` or `fast-recs`**.
The installer checks that branch and event before downloading the artifact.

```sh
NATIVE_RUN=RUN_ID INSTALL_DIR="$PWD/.native-bin" bash install.sh
```

`recs --version` prints `recs/4.0.25 (native, commit COMMIT)` for these
builds.

## What changes for existing installations

Merging changes no files on a user's machine. A push to master triggers
the existing [release workflow](../../.github/workflows/release.yml).
If its checks and builds succeed, that workflow tags the next patch
version and publishes four **Bun-compiled TypeScript** binaries on GitHub.
The [documentation workflow](../../.github/workflows/docs.yml) also
runs on these documentation changes. Native CI builds artifacts on
pushes to `fast-recs` and `master`. On `master` it then attaches the
five native archives to that release. Nothing is published to npm, CPAN
or crates.io.

* **Perl** keeps the CPAN distribution `App-RecordStream`, its
  `App::RecordStream` modules, `perl/recs` and its installed `recs` and
  `recs-*` scripts. The Perl installation prefix and defaults are unchanged.
* **TypeScript** keeps the private package `recs`, the `bun run build`
  target `bin/recs`, JavaScript snippet default and the existing update
  channel. A new build honors an explicit `RECS_RUNTIME` directory for
  examples, story and snippet helpers and suppresses background update
  checks when it is set. The TS Perl SDK's `to_hash` now returns the
  record itself as its tests specify. Writes through that reference
  modify the record. Previously they modified a shallow copy.
* **Rust** is a separate, non-publishable Cargo package named `recs`.
  Its binary defaults to Perl syntax. `--ts` selects TS behavior. It
  does not auto-update. Neither the npm nor the CPAN package changes
  ownership or names. This repository does not install a package on merge.

Without `NATIVE` or `NATIVE_RUN`, `install.sh` keeps downloading a TS
release, latest unless `VERSION` is specified. All paths target
`INSTALL_DIR/recs`, or `/usr/local/bin/recs` when writable, otherwise
`~/.local/bin/recs`. **Using the same directory replaces the existing
command.** The native installer creates a symlink to a versioned directory
inside that target and keeps the replaced command as `recs.previous`.
Use a separate `INSTALL_DIR`, then call that `recs` explicitly, to leave
the existing command and shell search order alone. The shell installer
covers Linux and macOS. `install.ps1` covers Windows x64.

## Database verification

The [driver tests](databases.md) ran against temporary SQLite files,
local PostgreSQL 16 and MariaDB 11.4. MariaDB exercises the MySQL
protocol. Three boundaries remain unverified.

* **Oracle execution** needs an Oracle Client installation and a disposable
  Oracle service. No such service was provisioned. The tests check argument
  parsing, bind parameters and SQL generation only.
* **MongoDB authentication** needs a server with authentication enabled.
  The local MockupDB fixture checks the wire conversation and cursor
  behavior. It does not validate a real server's credential exchange.
* **Remote TLS** needs an endpoint and a certificate chain for its host.
  The disposable servers were bound to loopback. The checks did not connect
  to remote databases or verify their certificates.

## Dispatch and snippets

The CLI accepts `recs COMMAND` and a `recs-COMMAND` symlink. The argument
parser chooses a streaming, ordered or bulk plan before starting the input.
A numeric string, missing key, boolean, null, reference, nested array or
float never selects a different executable. Record parsing, grouping and
serialization stay in Rust. The decimal formatter uses 15 significant
digits. Integer arithmetic keeps exact results from −2⁶³ through
2⁶⁴−1, then uses binary64. Whole-valued decimal and exponent tokens in the
wide integer range retain their exact digits. Results cannot depend on
whether an unrelated earlier record contained a fraction. This intentionally
differs from some versions of Perl. The reference JSON decoder also
influences how dual-valued scalars are encoded. Native defaults to Cpanel::JSON::XS
semantics. For differential testing set `RECS_JSON_BACKEND=PP` or
`RECS_JSON_BACKEND=JSONXS` for JSON::PP or JSON::XS respectively.
Use `RECS_JSON_BACKEND=XS37` to match the older Cpanel::JSON::XS
comparison encoding. See [decoder differences](review.md#comparison-results).

The default snippet syntax is Perl. Common comparisons, assignments and
arithmetic such as `{{fee}} = {{price}} * 2` compile to native operations.
In that expression a quoted price stays a string, and the computed fee
is numeric. Assigning the result to `price` itself changes its type.
The [fast language](../../native/fast.txt) supports nested paths,
arithmetic, logical operations, string functions and regular expressions.
Use `recs help --fast` for examples. It never invokes an interpreter.
Fast mode retains untouched JSON number tokens verbatim, even inside
arrays. Compatibility mode follows the selected Perl encoder unless it
would lose an exact wide integer. See the [literal comparison](review.md#number-literals)
for examples, arithmetic results and the exceptions.

For user programs outside the compiled subset, the CLI launches an
evaluator and exchanges records with it over pipes. One interpreter serves
the stream. Where safe, the host batches up to 32 complete records
already buffered in memory. Ordered context and programs that can feed
records back to the host use individual exchanges. The Perl worker can
use Cpanel::JSON::XS when installed. Core JSON::PP suffices otherwise.
See [interpreter costs](performance.md#snippet-overhead) before choosing
a language for a large stream. `--lang pl` and `perl` select the Perl SDK, `py` and `python`
select Python 3, and `js`, `javascript`, `ts` and `typescript` select
JavaScript on Node. `--ts collate` accepts JavaScript expressions inside
the domain language, including map-reduce and nested filters. The host
maintains the groups and binds the inputs. The JS SDK is also available
to user snippets as `Record.sdk`. Run only trusted snippets, generated commands and
shell stages. Set `RECS_TRACE_BACKEND=1` to see `recs-backend=rust` plus a
`recs-snippet` line whenever an interpreter is launched.

A native `chain` of simple filters and transforms can borrow fields from
the input line and carry one edited field across stages. For example,
`recs chain -j 6 recs-xform '{{team}} = "checked"' '|' recs-grep '{{value}} > 0'`
runs ordered batches in parallel. When a record needs another edited field,
nested access or special numeric handling, the chain restarts that record
with its ordinary evaluator before writing output.

In a Perl `chain`, connected snippets share one interpreter, including
callbacks in `collate`, `join`, `multiplex` and `substream`. Each script
stage and multiplex group has its own package and line counter. Use a
qualified name such as `$main::sum` to share a variable. A shell stage
starts a separate segment. Once a segment needs Perl, later default Perl
expressions run in that interpreter too. This lets a comparison use
an object's overloaded operators. Explicit `--lang fast` expressions
still run in Rust. The explicit `--lang perl` SDK uses a separate
evaluator.

Record methods survive on nested records from `collate`,
`stream2table` and snippet windows. A Perl snippet can also pass a regex,
object, scalar reference or callback to a later Perl snippet. The
interpreter holds the value while native stages pass an internal handle.
Native stages ask the interpreter for a conversion when, for example,
a CSV writer needs the string representation of a regex. Remove objects
before writing JSON unless their JSON encoding is deliberate. Some
Perl encoders turn blessed objects into null. A simple chain of unwindowed
filters and transforms releases its handles between input records.
Chains with buffering stages can retain these Perl values until the
segment ends, even if sort spills its own data to disk.

In Perl `xform` windows, `$B` contains earlier records with the edits
made by the snippet. Writes to fields in `$A` reach upcoming records.
An inserted record from `push_input` follows rows already in lookahead.
A field from `--filename-key` appears on the emitted record, so a later
window can read it. Keeping the previous record inside the next one
can retain the full history even with `-B 1`.

A later snippet can edit an object that a chain stage already accepted.
For example, when `xform -B 1` sets a field on the preceding record,
a following `sort` can print the new field. An earlier write to stdout
cannot change. Buffered stages may keep a copy of each revised row or
shared container in memory until the segment ends. This extra storage
can grow with the input even if the sort itself spills to disk. A
separate process connected by a pipe sees only the serialized rows.

Grouping by a whole nested record uses reference identity. A lookup
row reused by a join, or a nested field copied to several rows by
`decollate`, can contribute several matches to one group. Group by
a field such as `lastrec/id` to combine independent records with the
same ID. In a table, a nested record displays as JSON. A shell pipe
serializes the rows independently and loses reference identity.
A native stage can also copy a value. Changes to one copy may be
invisible to another after buffering or replacement.

With `generate --passthrough`, the original goes downstream before the
command expression runs. The generated records include the edited source
under `_chain` or the requested `--keychain`. In a Perl chain, a following
one-to-one transform can therefore edit the source seen by the generator.
Native tracks those edits through unwindowed scripts that pass on
one record. It also keeps edits made by a grep expression that rejects
the record. A stage that replaces, buffers or splits the input can
break this sharing.

For custom Apache logs, `fromapache --fast` takes an ordered list of
additional fields following the common prefix. For example,
`recs fromapache --fast '[[qw(referer agent userid usertrack)],"combined","common"]'`
tries four extra fields, then two, then the common prefix alone.
The `--strict` option takes a separator, field list and optional Perl checker. The parser handles fields in Rust. A
checker runs in a persistent Perl interpreter and can reject a record
so the parser tries the next layout. For example, this accepts tab-separated
requests with a virtual host and falls back to the common log format.

```sh
recs fromapache --strict '[["\t",[qw(rhost logname user datetime request status bytes vhost)],sub { defined $_[0]{vhost} }],"common"]'
```

On Unix the evaluator reads requests on a dedicated file descriptor.
A command run by a snippet can still read standard input. With redirected
input, such a command can consume subsequent records. With a pipe,
the record reader may already have buffered those bytes. Redirect a
child's stdin explicitly when it should read no data. The Perl worker
captures ordinary prints and direct writes separately from the records
sent down a chain. On Windows the Perl worker reserves stdin for requests
and gives child processes an empty input stream. CI builds and unit-tests
on Windows but does not test interactive interpreter I/O there.

Perl snippets keep Perl's default byte-oriented file handles. Binary
writes and reads preserve octets. Use explicit layers such as `<:utf8`
for text handles. STDOUT and STDERR normally write text as UTF-8.
Use `binmode STDOUT` for raw output, including high bytes printed with
escape sequences. For programs using raw file and command I/O or
byte-oriented functions such as `uri_escape`, `Encode::decode` and digest
helpers, the worker supplies string keys and values as UTF-8 bytes. It
converts well-formed byte strings back to text at the record boundary.
This choice applies to the whole snippet and depends on its source and
imports. It can change the result of `length` or `ord` in the same snippet.
Dynamically loaded modules and mixed binary and text programs need
testing on representative input.

An expression such as `collate -A 'p= my $n=90; perc($n,"latency")'`
runs its Perl setup once to build the aggregation plan. Rust evaluates
the resulting percentile across the stream. A captured Perl expression
that depends on each row keeps its worker for the life of the operation.

## Time zones

In Perl mode, `normalizetime` uses the current offset for dates without
an explicit zone, including dates in a different daylight-saving season.
This follows the bundled Date::Manip DM5 implementation. It can shift a
summer timestamp by an hour if the command runs in winter. DM5 also
interprets the abbreviation `IST` as UTC+02 even for `Asia/Kolkata`.
For a known instant, give an explicit offset, use UTC, or pass epoch
seconds with `--epoch`. The local-time behavior differs from early native
builds, which applied the zone offset at the input date.

## Explorer

`recs explorer events.jsonl` opens the [pipeline builder](../explorer/index.md).
Press `a` or `A` to insert a stage, `e` to edit and `Tab` to inspect the
selected output. Press `?` for shortcuts. The inspector pages through
stage files and indexes large inputs in the background. Individual
operations still have their own memory requirements. `q` saves and exits.
Reopen Explorer to pick a session or use `--list` and `--session ID`.

`X` saves or copies a runnable pipeline. The copy keys use OSC 52 if the
terminal supports it. `v` opens a private copy of the current result
in your editor, then returns to Explorer. See the [walkthrough](../explorer/getting-started.md)
and [export checks](review.md#explorer-exports).

## Help

Both [Perl](../../native/generate_help.py) and
[TypeScript](../../native/generate_ts_help.py) documentation are compiled
into the binary. `recs help grep` and `recs --ts help grep` select the two
formats. The Perl formatter retains literal examples and looks up each
paragraph's breakpoints for the requested `COLUMNS` width. The minimum
text width is five columns after indentation. No SDK or database driver is
needed to read help. The native `togdgraph` renderer uses
[libgd bitmap fonts](../../native/fonts/LICENSE).

Each command's page ends with a short `Native recs:` note on `-j N`, in
both formats. It is the only text on those pages that Perl and TypeScript
do not print. The comparisons remove exactly that note, and
[threads.py](../../native/tests/threads.py) checks that every page has it.

## Unicode

Text input and arguments are UTF-8. Native JSON expands surrogate pairs and
escapes, retains distinct normalization forms and emits literal UTF-8 for
non-ASCII text. Object names sort by Unicode scalar order with no locale
collation. Length counts code points. Terminal tables measure cell width
using unicode-width, so a combining mark, an ideograph and an emoji do not
each consume the same amount of space. Neither strings nor key names undergo
implicit normalization. Re-encode legacy text to UTF-8 before use. Binary
pcap payloads map each octet to a code point from U+0000 through U+00FF.
SQLite BLOBs use UTF-8 when valid and the same octet mapping otherwise.
These may differ from Perl's raw, invalid UTF-8. Native regular expressions
recognize Unicode classes such as Arabic decimal digits with `\d`. A byte
oriented Perl installation can miss those matches.

The main JSONL, delimited and array readers accept a leading UTF-8 BOM.
The normal native JSONL and CSV paths tested here reject invalid UTF-8 with
a diagnostic and status 2. Earlier output may already have reached the next
stage. In Bash, use `set -o pipefail` and discard results if the pipeline
fails. A downstream sum can otherwise look complete even after a producer
has rejected a record. Some drivers, legacy Perl modules and SDKs have
their own decoding and error rules. Rendering a glyph
still depends on the font or terminal. The [Unicode table](coverage.md#unicode-observations)
shows actual output, diagnostic class and exit code for each implementation
across 38 text cases and two additional driver cases, including filenames, nested key specs, input escapes, SDK
languages, RTL, combining characters, zero-width joiners and malformed bytes.

## Ordering, memory and disk

* The normal serializer emits compact JSON with sorted object keys, like
  Perl with `HARNESS_ACTIVE=1`. A regular Perl run can use a different hash
  order. This is an intentional reproducibility choice. The measured cost
  on the four-field probe was about 2.4%. The raw `tojsonarray` operation
  preserves input line bytes instead of sorting keys.
* Every command accepts `-j N` (`--jobs N`) and uses at most N threads. The
  default is every CPU the process may use, and `-j 1` starts no thread.
  `grep`, `eval`, `xform`, `fromcsv`, `fromsplit`, `tocsv`, `join`, `sort`,
  `collate`, `multiplex` and `totable` use several threads once the input
  exceeds 1 MiB. Threads read regular files in 1 MiB pieces with a 4 KiB
  overlap to find complete records, and pipes in 256 KiB pieces of complete
  lines. Results are emitted in input order, at most two pieces per thread
  are in flight, and the output is the same bytes for every N. The largest
  record and its output still need to fit in memory. Stateful snippets and
  the other commands run on one thread. See [multicore.md](multicore.md)
  for the design, the measurements and what stays single-threaded.
* Tables and array output can spill to temporary files. Chain stages
  pass records in process. Buffered stage output and shell commands may
  require space for the entire intermediate output or command input.
* Sort builds runs at approximately 64 MiB of charged key and record storage
  and merges up to 32 at once. This is a run threshold, not a resident-memory
  cap. Disk use can reach twice the encoded run size during a merge, plus
  an input spool for pipes. Equal keys retain sequence order except when
  Perl's final reverse is requested. The unit test forces enough runs to
  exercise intermediate merges.
* Collate and grouped multiplex hold one hash entry, result row and counter
  per distinct group. Aggregators such as `recs` and `array` also retain
  values from every member. A chain with incremental groups or buffered
  operations can hold shared records and subsequent edits until the last
  consumer finishes. Join indexes every decoded lookup row, including
  duplicate matches. Neither spills its group or lookup index. Their limit
  is available RAM for those structures, with no fixed row limit or
  preflight memory check. A many-to-many join can also expand an output
  batch substantially. Annotation, topn, pivots and GD graph series can
  grow with distinct keys, cells or samples. Existing SDKs and Perl
  operations retain their own buffering and memory behavior.

## Reproduce the compatibility checks

After building, run the first block with the ordinary Perl environment.
For the second block install the driver packages listed in
[the workflow](../../.github/workflows/native.yml), including MockupDB for
the system Python interpreter. The pinned log modules are extracted locally.

```sh
cargo test --release --locked --manifest-path native/Cargo.toml
bun install --frozen-lockfile --ignore-scripts
bun run build
python3 native/tests/standalone.py --report standalone.json
python3 native/tests/legacy.py --report legacy.json
python3 native/tests/perl_api.py --report perl-api.json
python3 native/tests/ts.py --verify-units --report ts-replay.json
python3 native/tests/cli.py --report ts-cli.json
bun native/tests/js_api.ts js-api.json
python3 native/tests/literals.py --report literals.json
python3 native/diff.py --report differences.json
python3 native/tests/threads.py --report threads.json
RECS_THREADS=3 RECS_JOBS_GRAIN=777 python3 native/diff.py --report differences-threads.json
```

The last two lines check [the thread pool](multicore.md): the same bytes at
every thread count, and the whole comparison again with three threads and
777-byte pieces.

```sh
python3 native/log_drivers.py .cache/drivers
export PERL5LIB="$PWD/.cache/drivers${PERL5LIB:+:$PERL5LIB}"
python3 native/tests/mixed.py --report mixed.json
/usr/bin/python3 native/tests/isolated.py --report isolated.json
python3 native/diff.py --group drivers --report drivers.json
python3 native/diff.py --group data --report xs.json
python3 native/coverage.py differences.json drivers.json > coverage.md
```

The [ledger](coverage.md#case-ledger) records each comparison, including
Unicode fixes, TS extensions, driver differences and changing Perl
reference addresses. The generated scalar cases ran against all three
JSON encoders locally. Each variant passed all 734 data cases.

## Remaining work

[Proposed commands](suggestions.md) cover five sinks with synchronization
examples, five sources and five transformation ideas, including extensions
to existing commands. These are proposals only.

[Review 58](review.md#fifty-eighth-independent-review) found inaccurate
statistics at moderate offsets and changes in numeric string types. The
follow-up uses online central moments and preserves source strings in
native arithmetic. **Error locations remain incomplete.** Some diagnostics
omit the file or record number, and bad JSON may say line 1 for a later
record. The [exploratory ledger](results/exploratory.csv)
distinguishes fixed cases, intended differences and open bugs. The passing
regression suites cover selected examples. They do not establish compatibility
on every input. Open discrepancies include coercion and undefined-value
warnings, formatted output, malformed input and uncommon option combinations.
Unknown invocations fail locally. Custom site module APIs and uncommon
graph settings have partial test coverage. Live Oracle, MongoDB authentication
and remote database TLS are unverified. Portable process tables omit fields
unavailable on the host. Perl's hash order can choose
any of several tied modes or order unmatched join keys differently.
The native implementation makes a deterministic choice in those cases.

See [reading and writing Arrow](arrow.md) for the command and format contract.

See [reading and writing Parquet](parquet.md) for the command and format contract.
