# Native recs

> **Work in progress.** The 0.606 s result below was for wide, integer-only
> JSON records. At `0e770d5`, even a single decimal could send a whole stream
> through Perl. That result does not predict performance on mixed records.
> The comparison and coverage figures below describe the earlier prototype.
> Native option coverage, standalone tests and new measurements are in progress.

This branch adds a Rust executable alongside the existing Perl and TypeScript
CLIs. On the measured Linux build, empty `grep 1` took **1.025 ms**. A
10 GB JSONL filter with cached input and discarded output took **0.606 s**
against **35.19 s** for Perl and **8.58 s** for TypeScript. Writing and
synchronizing the selected 5 GB after a cold read took **7.63 s** in the
separate storage experiment. See the [full tables](results/tables.md),
[measurement method and language decision](performance.md) and
[parser study](parsing.md).

The new CLI has native paths for all 44 Perl command names. Its option
coverage is mixed. The [case ledger](coverage.md) identifies which engine
actually ran each example, including late handoffs. A passing differential
test verifies that invocation only. It does not establish parity for all
combinations of options, inputs, system libraries or OS behavior.

## Build and run

From the repository root with Rust, Bun, Perl and Python 3 installed, run

```sh
bun install --frozen-lockfile --ignore-scripts
bun run build
cargo build --release --locked --manifest-path native/Cargo.toml
cargo build --release --locked --manifest-path native/mongo/Cargo.toml --target-dir native/target
printf '%s\n' '{"score":95}' | native/target/release/recs grep '{{score}} >= 90'
printf '%s\n' '{"score":95}' | native/target/release/recs xform --lang fast '.next = .score + 1'
native/target/release/recs help grep
```

The last help request follows Perl's convention of returning 1. The main
binary only needs its native dependencies for the common paths. The second
Rust executable handles MongoDB. Building it independently keeps BSON's
insertion-order JSON feature out of the main executable. The checkout or
the installed `recs-runtime` directory is needed for the remaining paths.
Keep the directory beside the binary. The installed bundle includes the
compiled TS CLI, Perl application, SDK scripts and guide text. It does
not install Perl, Python, optional Perl modules, databases or renderers.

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

Use the original command name, including a `recs-COMMAND` symlink, or
`recs COMMAND`. The default snippet language is Perl. Simple expressions
such as `{{age}} >= 18`, `$r->{age} + 1` and `{{fee}} = {{price}} * 2`
compile to checked Rust operations. The parser accepts one operation, a
literal or a field, and an optional assignment. Ordered operations can also read and write simple nested
paths such as `{{address/city}}` and `{{items/#0/name}}`. It does not translate
arbitrary Perl. Numeric strings, missing keys, reference coercion, dynamic
helpers, modules and complex expressions can require the Perl executor.
For example `push_output($r, $r)` uses Perl. A recognized syntax can still
encounter a value whose Perl semantics require a handoff. An unrecognized
expression takes the original interpreter path before any data is processed.

Explicit `--lang js`, `javascript`, `ts` and `typescript` use the TS project's
JavaScript runner. The two TS aliases use the same runtime as JS.
`--lang py` and `python` use the Python SDK. `--lang pl` and `perl` use the
Perl SDK. These paths retain the original helpers and key-spec expansion.
Use `recs --ts COMMAND ...` to select the TS CLI explicitly, including its
default language and help. TS-only operations such as `expandjson`,
`fromxls`, `parsedate` and `tochart` also use that CLI. This matters when
a shared command name has incompatible syntax. The Perl interpretation
wins by default. The legacy engines and `generate` run user-supplied code
and commands with the caller's privileges.

For an interpreter-free contract use `grep`, `xform` or `eval` followed
immediately by `--lang fast`. [Syntax and examples](../../native/fast.txt)
are also available through `recs help --fast`. Fast mode accepts signed
64-bit integers, UTF-8 strings, top-level fields, code point length and
checked arithmetic. Errors return 2. An unsupported expression never
silently switches to a scripting language. The one-record predicate took
0.986 ms in fast mode, 0.970 ms with automatic recognition, 51.04 ms in a
Perl block, 104.44 ms in JS, 132.77 ms via the Python SDK and 119.93 ms via
the Perl SDK. See [all snippet trials](results/snippets.csv).

## Command coverage

Each line names the Rust implementation and the main boundary of that
path. Other option forms generally dispatch to the Perl CLI, including
site extensions and uncommon key specs. Some driver errors occur after
opening a connection or starting a process and cannot safely be replayed.
An error on such a path may have a different message or status.

| Perl command | Rust path | Remaining dependency or boundary |
|---|---|---|
| annotate | Memoize scalar assignments per key tuple, including the executor's group counter | Arbitrary annotation code and key groups use Perl |
| assert | Predicate, diagnostic, failed line and exit status | Verbose Perl dumps use Perl |
| chain | Fuse simple grep and xform stages in order, including final grep no-match status | General pipelines use Perl |
| collate | One grouping key, count, integer sum, min, max and directly representable averages | Other aggregators, clumpers and backend-sensitive means use Perl |
| decollate | Single unarray or literal split | Multiple deaggregators and expression syntax use Perl |
| delta | Integer changes between adjacent records | Nonintegral values or complex key groups use Perl |
| eval | Scalar expression, including line number | Arbitrary snippets use the selected interpreter |
| examples | Embedded Perl examples | TS examples through `--ts` |
| flatten | Object and array expansion by field, depth and separator | Complex selectors use Perl |
| fromapache | Common and combined log fields, explicitly selected virtual hosts | Verbose and unrecognized lines use Perl. Custom log dialects are unverified |
| fromatomfeed | Local file feeds and local follow links with limits | Network feeds use Perl and external dependencies |
| fromcsv | Fixed columns, headers, quotes, escapes, strict and multiline records | Unsupported dialects use Text::CSV through Perl |
| fromdb | SQLite tables and read-only SELECT | SQLite REAL output, failed queries and other DBI drivers use Perl |
| fromjsonarray | Incrementally read arrays of objects and select keys | Scalar elements and unusual JSON use Perl |
| fromkv | Literal delimiters and key/value records | Unsupported delimiters use Perl |
| frommongo | Rust MongoDB cursor, relaxed query JSON and connection options | Loopback query tested, live authentication and special BSON values unverified |
| frommultire | Capture rules, flush variants, keep and clobber | Repeating captures, ambiguous classes and Perl-specific patterns use Perl |
| fromps | Project selected Linux procfs fields, including idle state and 15-byte names | Full process records and other platforms use Proc::ProcessTable |
| fromre | Rust regex captures with field names | Ambiguous escapes, possessive quantifiers, class operators, repeated captures and patterns without captures use Perl |
| fromsplit | Header and keyed input, delimiters, strict mode | Ambiguous or unsupported regular expressions use Perl |
| fromtcpdump | Classic Ethernet pcap, IPv4, TCP, UDP and ARP | Other capture formats require Perl modules, packet variants are only partially exercised |
| fromxferlog | FTP transfer log records | Other options use Perl |
| fromxml | Local file or standard input, element and nested selection | Declared legacy encodings, internal entities and complex selectors can use Perl. External DTD references are rejected on this path |
| generate | Evaluate a simple program selector, run the command, attach parent records | Requires the shell and requested program. General snippets and unusual JSON use Perl |
| grep | Checked predicates, inverse selection, before and after context, line number, multiple files and filename annotation | Complex snippets use the selected interpreter |
| help | Embedded Perl help, catalogs and fast language help | Variable widths and extensions may invoke Perl |
| join | Single and composite keys, inner and outer variants, accumulation | Custom operations and ambiguous unmatched hash order use Perl |
| multiplex | Keyed or single-bucket collate operations | Arbitrary child commands and clumpers use Perl |
| normalizetime | Epoch values with integer threshold | Formatted times use Perl |
| sort | Composite numeric and lexical keys, sign, ALL placement and reverse | Unusual coercions and complex key specs use Perl |
| story | Embedded original guide | TS guide through `--ts` |
| stream2table | Align records by one field | Retains the pivot in RAM |
| substream | Begin and end predicates | General snippets use Perl |
| tocsv | Selected or inferred columns, separator and header options | Complex values and inferred key specs may use Perl |
| todb | SQLite table creation, explicit column types and prepared inserts | Multiple inferred columns, inferred key specs, reference values and other SQL drivers use Perl |
| togdgraph | Rust prepares field series, options and dump output | PNG rendering uses a small Perl adapter to GD::Graph |
| tognuplot | Render data and plot script, including screen dumps | Rendering needs gnuplot or a supplied command |
| tohtml | Table, field and attribute formatting | Complex key groups and inferred key specs use Perl |
| tojsonarray | Frame input lines without decoding and reserializing | Preserves Perl's raw-line convention |
| topn | Per-key limits and grouping delimiter | Group counts stay in RAM |
| toprettyprint | Key selection, alignment, nesting and record limits | Complex selectors and inferred key specs use Perl |
| toptable | Two-dimensional pivot, numeric string and lexical sort, pins, headers and records | Additional dimensions and custom layouts use Perl |
| totable | Explicit columns, display widths, clear and spreadsheet modes | Automatic field discovery and key groups use Perl |
| xform | Simple checked assignments, multiple files and filename annotation | Arbitrary mutation and helper calls use the selected interpreter |

## Help

The [catalog generator](../../native/generate_help.py) queries the original
fatpacked operation registry and help declarations, including optional
operations, examples, story, key specs and key groups, snippets, domain
language, aggregators, deaggregators and clumpers. It enumerates individual
`--show-*` names and aliases from the corresponding Perl lists. It captures
276 invocations at each of 80 and 100 columns, including command listings
and version. Bare usage, version and command lists bypass decompression. The compressed
catalog is only inflated for a detailed documentation request. Regenerate it with `python3 native/generate_help.py` after changing
the Perl text. The default test compares at width 100. Perl's host-specific
process field list is replaced by the combined static Linux and macOS list.
Documentation for drivers works even when the data driver is absent.

The [option inventory](../../native/options.tsv) records 397 Getopt::Long
declarations across commands and the shared database parser. The inventory
combines aliases with `|`, uses `=` for required arguments, `:` for optional
arguments and `!` for negation. CI intercepts option processing in the
fatpacked application before parsing any input. Updating this inventory is
separate from implementing or exercising an option. With Tie::IxHash
available, regenerate it using
`perl perl/recs "$PWD/native/help.pl" option-inventory > native/options.tsv`.
The bare usage and global help-with-argument probes run in addition to
the generated catalog.

The suite also checks 23 TS help requests, including extra topics on shared
commands, command lists, TS-only operations and the explicit `--ts` guide,
story, examples, snippet and aggregator help. TypeScript's examples remain
available in that namespace. For example, run `recs --ts grep --help-snippet`.
The default Perl text and exit status can differ from TS even when the same
command exists in both.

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
their own decoding and error rules. For Perl text operations the
[adapter](../../native/unicode.pl) enables UTF-8 streams and replaces the
legacy key accessor's byte escapes for non-ASCII paths. Rendering a glyph
still depends on the font or terminal. The [Unicode table](coverage.md#unicode-observations)
shows actual output, diagnostic class and exit code for each implementation
across 35 text cases and two additional driver cases, including filenames, nested key specs, input escapes, SDK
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
* Some stateful paths retain an input history so a late Perl handoff can
  reconstruct state. The history spills beyond 8 MiB. A replay discards
  the already-written byte prefix and assumes the engines agree on it.
  Bulk commands rewind regular files and spool nonseekable input. Table
  cells and array output spill beyond 8 MiB. Have enough temporary space
  for the input and intermediate output. A pipe may be fully read before
  the first output of a bulk operation.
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
cargo test --release --locked --manifest-path native/mongo/Cargo.toml --target-dir native/target
python3 native/diff.py --report differences.json
```

```sh
python3 native/log_drivers.py .cache/drivers
export PERL5LIB="$PWD/.cache/drivers${PERL5LIB:+:$PERL5LIB}"
python3 native/diff.py --group drivers --report drivers.json
python3 native/diff.py --group data --report xs.json
python3 native/coverage.py differences.json drivers.json > coverage.md
```

The local run passed 559 ordinary cases and 40 driver cases. The 223 data
cases also passed against XS. Across the 599 distinct cases, 471 went through
Rust, 93 used the Perl recs engine and 35 used the TS engine. The check
requires a Rust data invocation exiting zero for each data command and a
matching documentation invocation for each guide command. Setting
`RECS_TRACE_BACKEND=1` exposes runtime handoffs on stderr. The runner removes
only these trace markers before comparing the diagnostic class.

The [ledger](coverage.md#case-ledger) records 485 Perl/TS differences and
92 new CLI differences from the local Perl baseline, including two
process-dependent addresses. The latter count consists of 31 TS extensions,
24 optional-driver help cases, two process help cases, 24 Unicode fixtures,
one binary payload case,
two additional Latin-1 escape cases, six XS/strict CSV, array or numeric
formatting cases and two addresses. The minimum signed 64-bit integer uses
the installed Perl decoder by default. One Perl environment quoted it as a
string while another emitted a number. Fast mode treats it as an integer.
The runner checks the reference address
twice before masking the unstable number. The XS checks verify backend
differences involving multiline and CRLF CSV, whitespace, consecutive
arrays, a pivot coordinate and an integral mean. These distinctions explain
why a green run is possible even when the default Perl installation would
produce different bytes.

## Compatibility review

An independent read-only review of [09d5b20](https://github.com/benbernard/RecordStream/commit/09d5b20bc68facf6e59b77c40698b8cd65aa03bb)
reproduced the earlier ledger and found gaps outside its examples. The
following changes and regressions came after that review.

* Plotting, SQLite writes and generation accept ordinary fractional
  numbers. Plots and writes check the complete input before opening a
  renderer or changing a table. SQLite inserts run in a transaction.
  Unsupported input can therefore go to Perl before any side effect.
  Nonseekable inputs spool to disk past 8 MiB. SQLite SELECT and XML
  output use the same threshold for staging results before a handoff.
* When a generator returns an unusual number or malformed record, a
  [Perl reader](../../native/generated.pl) takes the remaining child output.
  It never reruns that generator. A later unsupported parent starts Perl
  only on the unread rows. The suite checks the child error status.
* Tests now exercise ambiguous regexes, fractional pivot labels, malformed
  and shifted log fields, a final grep with no matches, inferred key specs,
  XML mixed content, empty children, attribute collisions and encodings,
  SQLite REAL output, invalid queries and the original empty-array spelling.
  Atom checks its limit after emitting a record, even with `--max 0`.
* The Linux process test samples all stable PIDs twice per implementation
  and compares names, parent IDs and idle classification. It excludes
  changing values and does not assert equality of running or sleeping
  states between snapshots.

## Remaining work

This is an opt-in implementation. The harness samples behavior across all
commands. It cannot prove every option combination, arbitrary Perl and JS
programs, third-party site modules, alternate encodings, live network
services or all error paths. Driver coverage includes a real temporary
SQLite database, a scripted MongoDB wire server, local XML, capture and log
fixtures, a process projection and a PNG comparison. There was no production
database query or network-feed test. Windows and macOS run native unit tests
in CI. The three-way CLI and installed-artifact tests run on Linux x64.
