# Native recs

**Draft, compatibility work in progress.** The release build produces a
single Rust executable. Neither the Perl nor the TypeScript recs CLI is
bundled or invoked. There is no input replay. The reference implementations
are required for the differential tests.

* [Database commands](databases.md) include SQLite creation with
  `recs todb sales.db`, PostgreSQL and MySQL.
* [Command examples and three-way differences](coverage.md) cover 44 Perl
  command names. The [option ledger](results/options.csv) lists the engine,
  reference status, native status and test method for 638 flag spellings.
  [Review notes](review.md) distinguish live comparisons from plan tests.
* [Parser research](parsing.md) and [earlier benchmarks](performance.md)
  describe the prototype. Its 0.606 s filter used wide integer-only data.
  The [mixed JSONL filter](results/mixed-filter.csv) measured **10.059 s**
  on 39,571,456 records (3.93 million records/s, engine Rust).
  The TS CLI took 85.177 s and Perl took 317.267 s. The same filter took
  1.048 s, 8.317 s and 32.435 s respectively on 3,960,832 records.
  These are medians of three runs at `b04208a` with
  `grep '{{value}} > 49'`. Each native run required an explicit Rust
  trace with no snippet interpreter. The rest of the matrix is running.
* Local checks passed 950 comparisons with JSON::PP and 611 data cases
  with each XS decoder. Those totals include 9 intentional arithmetic
  differences with PP, 27 with Cpanel::JSON::XS and 17 with JSON::XS. 42 optional driver cases passed.
  The [isolated mixed-input checks](../../native/tests/mixed.py) passed
  38/38 with no executables on PATH, including no snippet interpreter.
  The [isolated install](results/isolated.json) passed 54/54 checks
  covering all 44 Perl commands, the four additional TS data commands,
  TS aliases, help, version and Explorer sessions. The suites overlap.
  The [original test mapping](tests.md) reports
  2,564 checks across 75 Perl files and 1,898 TS cases in 100 files.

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
macOS Intel and Apple silicon, and Windows x64. All five run Rust unit
tests. Linux x64 also runs the three-CLI checks, optional driver tests,
native coverage check, and a short benchmark. The installer continues
to use the existing release path unless a successful push run is selected.
Use a run ID from the Native recs workflow and an authenticated GitHub CLI.

```sh
NATIVE_RUN=RUN_ID INSTALL_DIR="$HOME/.local/bin" bash install.sh
```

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

The default snippet syntax is Perl. Common comparisons, assignments and
arithmetic such as `{{fee}} = {{price}} * 2` compile to native operations.
The [fast language](../../native/fast.txt) supports nested paths,
arithmetic, logical operations, string functions and regular expressions.
Use `recs help --fast` for examples. It never invokes an interpreter.
Fast mode retains untouched JSON number tokens verbatim, even inside
arrays. Compatibility mode follows the selected Perl encoder unless it
would lose an exact wide integer. See the [literal comparison](review.md#number-literals)
for examples, arithmetic results and the exceptions.

For user programs outside the compiled subset, the CLI launches an
evaluator and exchanges records with it over pipes. One interpreter serves
the stream. `--lang pl` and `perl` select the Perl SDK, `py` and `python`
select Python 3, and `js`, `javascript`, `ts` and `typescript` select
JavaScript on Node. `--ts collate` accepts JavaScript expressions inside
the domain language, including map-reduce and nested filters. The host
maintains the groups and binds the inputs. The JS SDK is also available
to user snippets as `Record.sdk`. Run only trusted snippets, generated commands and
shell stages. Set `RECS_TRACE_BACKEND=1` to see `recs-backend=rust` plus a
`recs-snippet` line whenever an interpreter is launched.

## Explorer

`recs explorer events.jsonl` opens a terminal inspector. Press `?` to
see shortcuts and `X` to save or copy the pipeline. The copy keys use
OSC 52 if the terminal supports it. Press `v` to quit and open a temporary
copy of the visible stage in your editor. This is the only action that
launches an editor. [Export tests and limits](review.md#explorer-exports)
describe the terminal requirements. Inspector records and intermediate
stage results must fit in memory.

## Help

Both [Perl](../../native/generate_help.py) and
[TypeScript](../../native/generate_ts_help.py) documentation are compiled
into the binary. `recs help grep` and `recs --ts help grep` select the two
formats. The Perl formatter retains literal examples and looks up each
paragraph's breakpoints for the requested `COLUMNS` width. The minimum
text width is five columns after indentation. No SDK or database driver is
needed to read help. The native `togdgraph` renderer uses
[libgd bitmap fonts](../../native/fonts/LICENSE).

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
a diagnostic and status 2. Some drivers, legacy Perl modules and SDKs have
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
* On Unix, eligible regular files use parallel positional reads at 1 MiB
  intervals with a 4 KiB overlap to locate complete records. Workers emit
  in input order. A long line or unhandled block switches to buffered input
  at the last committed boundary. Pipes use a 4 MiB buffer and complete
  line ranges. The largest record and output expansion still need to fit
  in memory. Set `RAYON_NUM_THREADS` to tune parallelism. The positional
  reader limits its batch to 32 workers. Stateful snippets run in order.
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
  per distinct group. Join indexes every decoded lookup row, including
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
```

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
JSON encoders locally. Each variant passed all 611 data cases.

## Remaining work

[Proposed commands](suggestions.md) cover five sinks with synchronization
examples, five sources and five transforms. These are design ideas only.

Final benchmarks and independent review are still open. The command inventory is not a promise
that every valid invocation works. Unimplemented options now fail locally.
Custom site module APIs and uncommon graph settings have partial test coverage. Portable process tables omit fields unavailable on the host. Perl's hash order can choose
any of several tied modes or order unmatched join keys differently.
The native implementation makes a deterministic choice in those cases.
