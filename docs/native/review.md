# Compatibility review

This is the running audit. Independent review of the final commit is pending.

## Number literals

**High severity, fixed.** The first native parser handed an entire stream to
Perl on encountering a decimal. The replacement stayed in Rust but turned an
untouched `1e18` into `1000000000000000000` even in the XS profile.
The parser now separates a JSON number's spelling from its arithmetic value.

* Default mode models Cpanel::JSON::XS. A field that the expression never
  uses is re-encoded like Perl. The PP and JSONXS test profiles use their
  respective decoders. Preserve an exact whole value in preference to a
  rounded representation if the encoder would discard digits.
* `--lang fast` keeps the original number token for unchanged JSON fields,
  including nested fields and operands read in an expression. This promise
  applies to JSON numbers. Whitespace, object order and escape sequences
  are still normalized. A field the program computes gets a new encoding.
* For arithmetic a decimal point or an exponent alone does not force rounding.
  Recover the integer from the input digits when the mathematical value is
  whole and within −2⁶³ through 2⁶⁴−1 inclusive. This makes `1e18 + 1` exact.
  Use binary64 for fractional operands and out-of-range results. Printed
  doubles have 15 significant digits. This is not arbitrary-precision decimal
  arithmetic. Quoted numbers start as strings. Perl numeric context can
  change the encoding of an operand it reads. Fast mode keeps that operand.

For each token below, feed `{"v":TOKEN}` to `xform '{{a}} = 1'` or
`xform --lang fast '.a = 1'`. Cells show the emitted token for `v`.
Quotation marks are part of the output.

| Input | Perl XS | TS | Native XS | Fast |
|---|---|---|---|---|
| `1e18` | `1e+18` | `1000000000000000000` | `1e+18` | `1e18` |
| `1.0` | `1.0` | `1` | `1.0` | `1.0` |
| `1.50` | `1.5` | `1.5` | `1.5` | `1.50` |
| `-0` | `0` | `0` | `0` | `-0` |
| `-0.0` | `-0.0` | `0` | `-0.0` | `-0.0` |
| `9007199254740993` | `9007199254740993` | `9007199254740992` | `9007199254740993` | `9007199254740993` |
| `9007199254740993.0` | `9.00719925474099e+15` | `9007199254740992` | `9007199254740993.0` | `9007199254740993.0` |
| `18446744073709551615` | `18446744073709551615` | `18446744073709552000` | `18446744073709551615` | `18446744073709551615` |
| `18446744073709551616` | `"18446744073709551616"` | `18446744073709552000` | `"18446744073709551616"` | `18446744073709551616` |

Now use `xform '{{a}} = {{v}} + 1'` or `xform --lang fast '.a = .v + 1'`.
Here are the resulting values of `a` in the forward test.

| Input | Perl XS | TS | Native XS and fast |
|---|---|---|---|
| `1e18` | `1e+18` | `1000000000000000000` | `1000000000000000001` |
| `1.000000000000000001e18` | `1e+18` | `1000000000000000000` | `1000000000000000002` |
| `9007199254740993` | `9007199254740994` | `9007199254740992` | `9007199254740994` |
| `18446744073709551615` | `1.84467440737096e+19` | `18446744073709552000` | `1.84467440737096e+19` |
| `"1.50"` | `2.5` | `"1.501"` | `2.5` |

**Intentional differences.** Some Perl builds change the arithmetic result
or the numeric flags on an operand when an unrelated earlier row contains
a fraction. Native decisions depend only on the current operands. This
also leaves the exact unsigned maximum intact when its increment overflows.
For decimal input such as `9007199254740993.0` or
`1.000000000000000001e18`, digit recovery avoids the rounded XS value.
Applications needing the exact original token should use fast mode. PP
normally emits `1e18` as the integer `1000000000000000000`.

[Complete output](results/number-literals.csv) includes both record orders
for 20 tokens, two operations and three decoder profiles. Of 80 comparisons
per profile, 18 for Cpanel::JSON::XS, 17 for JSON::XS and 8 for JSON::PP
differ from Perl by the above rules. These counts are separate from
[the main differential suite](coverage.md). The [literal harness](../../native/tests/literals.py)
also checks 552 nested fast records per profile with a fixed random seed,
an empty executable search path and a required Rust trace. Run
`python3 native/tests/literals.py --report literals.json` with the desired
Perl module on `PERL5LIB`. The harness detects the reference decoder.
[Arithmetic tests](../../native/tests/arithmetic.py) check both record
orders, sorting, deltas, sum, mean and variance with Python Decimal.

## Aggregator and database options

**High severity, fixed.** On input `{"rec":1,"x":2}`, Perl
`collate -A 'r=array(rec)'` emits `{"r":[{"rec":1,"x":2}]}`.
Native previously returned `{"r":[1]}`. The unquoted `rec` and `record`
valuations now select the current record. The quoted key `'rec'` still
selects the field. Rejecting an aggregator in a valuation or scalar
position also prevents nested code from being mistaken for an ordinary
snippet. The Perl domain tests now replay 109 invalid casts.

**Low severity, fixed.** With the traditional `--dbfile` form, a trailing
positional argument is left over after DBHandle consumes its options.
Perl's fromdb operation does not read a record source. Native fromdb now
accepts the trailing argument in this mode. The SQLite shorthand and TS
argument rules are unchanged.

## Command line and option audit

The [ledger](results/options.csv) contains 533 Perl flag spellings from the
Getopt inventory, 103 additional TS command/flag pairs and two native
SQLite shortcuts. Repeat with the driver dependencies from CI.

```sh
python3 native/tests/options.py --report options.csv
python3 native/tests/feeds.py
python3 native/diff.py --group properties --seed 786129
```

Each comparison launches a reference CLI and a copy of the Rust executable
with only itself on PATH. Absolute interpreter paths permit snippet
evaluation. Each native trace must start with the Rust marker. The ledger
distinguishes an interpreter used for an expression from a record engine.
No option or input type selects a different record engine. A flag probe
demonstrates one invocation. It cannot prove every combination of options.

* 574 probes matched output bytes, exit code and diagnostic presence.
  Two more matched a runtime failure. Both spellings of the filename key
  on a Mongo cursor fail with status 255 in Perl because the returned hash
  lacks record methods. Rust preserves the failure without exposing the URI.
* 28 TS differences follow Perl. TS emits insertion order, string process
  identifiers and slightly different whitespace in HTML tags. Rust sorts
  JSON keys, emits numeric process identifiers and preserves Perl's spaces.
  The test checks the specific differing values or markup and compares
  parsed records where key order differs.
* Three probes convert binary packet payloads to valid UTF-8. The Linux
  process help probe checks the static Linux and OS X lists. Proc::ProcessTable
  on the test host prints only its own fields, including a duplicate uid.
* 26 entries refer to the SQLite, PostgreSQL and MariaDB suites. Four check
  plans only. These are the Oracle database name and three Mongo credential
  spellings. The loopback Mongo cursor test does not authenticate.

**Medium severity, fixed.** The audit found missing filename annotations in
multiple file readers, a missing packet opcode in generated help, TS option
aliases, and URI handling in XML and Atom. Eight loopback comparisons cover
pagination, limits, source names and failed HTTP requests. HTTP requests
have a 180 second timeout. Remote Atom documents cannot use a next-page
link to read a local file. HTTPS and remote servers were not tested.

**Medium severity, fixed.** Perl accepts `-C 'window(2)'` but rejects
`-C "key('team')"` and `-C "keylru('team',val('team'),2)"` with usage
and status 1. Rust had accepted the latter two. Both collate and multiplex
now follow Perl. The comma form `-c keylru,team,2` remains supported.

## Generated records and error paths

The seed controls 67 records with nested arrays and objects, optional keys,
quarter fractions, numeric strings and booleans. The generator varies
predicates, context switches and operands, projects nested values, composes
pipelines, exercises key grouping and clumpers, and reads expressions from
files. It also places a malformed line between valid rows and checks the
valid prefix, diagnostic class and final status. The 96 cases passed
against JSON::PP, JSON::XS and Cpanel::JSON::XS under the rules below.

**High severity, fixed.** Buffered processing could discard valid output
preceding a decoding error or diagnose a whole block instead of the offending
line. The reader now commits the valid prefix. The error path distinguishes
truncation, duplicate keys, malformed syntax and invalid escapes. A top-level
array becomes a single hash key like `ARRAY(0x...)` with a null value. The
test requires the shape and hides only the process-specific address.

**Medium severity, fixed.** An abbreviated annotation destination resolved
correctly on the first row, then wrote a different field on cache hits.
For `annotate -k g '{{n}} = {{v}} + 1'` and a record with `info` but no
`n`, the fuzzy destination can be `info`. Cache hits now use that same
destination. Text comparisons under PP and JSON::XS now reflect Perl's
stringification of integer operands. Delta uses integer subtraction for
two whole numbers, including tokens such as `2.0`.

**History-dependent Perl result, intentional.** Run `grep '{{v}} > 0'` on
`{"v":0.5}` followed by `{"v":23.0}`. Perl XS emits `{"v":23.0}` for the
second line. Put it first and Perl emits `{"v":23}`. TS and native emit
`{"v":23}` in both orders. With `xform '{{r}} = {{v}} + 1'` the Perl XS
result for that row changes from `{"r":24,"v":23.0}` to `{"r":24,"v":23}`.
TS emits `{"v":23,"r":24}` and native emits `{"r":24,"v":23}`. Keep the
order-independent choice. Seven generated Cpanel::JSON::XS cases differ
only in the spelling of the exact whole operand. The comparison allows
removing `.0` from the specific operand only. It still checks the bytes of
every other field, including the untouched copy at a different depth.

## File descriptors and pipes

**High severity, fixed.** Some file arguments were checked with `is_file`,
so named pipes and process substitutions failed before being read. The
parallel reader now requires a regular file only where it needs to seek.
A join cannot try the optimized lookup reader on a pipe and then reopen
it. Nine Perl comparisons use a single writer for grep, xform, eval, sort,
collate, tocsv, totable, fromcsv and the join lookup.

**Medium severity, fixed.** Closing the read end of stdout could make
additional help, alias and Explorer commands panic with exit 101. The
writers now propagate the I/O error. For example, run `grep 1` on
`{"v":1.5}` with the read end closed before launch. Perl receives SIGPIPE,
TS exits 0 and Rust returns the equivalent shell status 141 with empty
stderr. The test covers ten closed-reader cases. Three further cases place
invalid UTF-8 after 600,000 valid lines. File arguments, redirects and pipes
all preserve the complete prefix and return status 2. Reproduce on Linux
with `python3 native/tests/pipes.py`.

## Nested selectors and process portability

**Medium severity, fixed.** A second generator crosses nine nested and
array paths with nine container shapes, including a missing container,
a scalar, sparse arrays and objects. It also runs twelve key groups through
three commands. All 117 comparisons passed under each decoder. Run
`python3 native/diff.py --group keys`. The CSV reference-address check
requires precisely two hash and two array cells and preserves the rest of
the output. The probes caught decimal grouping keys turning into strings,
a stale match for malformed array selectors, missing lookahead in patterns
and a missing root path in reference groups. Key group patterns use PCRE2.

**Reproducible Perl error retained.** With `{"a":[1,2],"k":1}` as input,
`tocsv -k '!.*!f!s'` prints the header `a/#index,a/#index,k` and exits
255. The array walker in KeyGroups.pm appends the literal `#index`. This
is consistent across runs. TS prints `a/#0,a/#1,k` and `1,2,1`, status
0. Default native dispatch reproduces the Perl header and status. Native
`--ts` expands the numeric indices. For portable scripts specify the
individual selectors with `-k 'a/#0,a/#1,k'`. A future change to Perl
should interpolate the actual array index and release the two fixes together.

**Medium severity, platform limit.** Linux fromps uses the proc filesystem.
The macOS and Windows builds now query native process tables through
sysinfo. A live unit test projects the running test's PID, parent PID and
source label, without logging any process arguments or environment data.
The portable reader omits Linux-specific counters, inaccessible fields
and fields the platform API does not provide. It cannot promise identical
units or state names for every version of Proc::ProcessTable.

## Explorer exports

**Medium severity, fixed.** The interactive command displayed export text
but did not implement the original keyboard actions. The new PTY test runs
a sort over a Unicode fixture with an isolated PATH. It captures copy
sequences for a script, one-liner and chain, reads the saved script and
checks the editor input bytes, restored terminal and removal of the
temporary file. Run `python3 native/tests/exports.py` on Linux.

The copy keys use terminal OSC 52. They do not require a clipboard helper.
Terminals or multiplexers can ignore or limit these requests. Explorer
cannot detect that and reports only that the request was sent. The save
option in the export picker works without clipboard support. Pressing
`v` explicitly starts the executable named by `EDITOR` or defaults to
`vim`, as in TS. It receives a private, disposable copy of the records.
This exits Explorer. It does not replace the original input.

## Randomized annotation checks

**Medium severity, fixed.** Additional seeds 7 and 20261228 exposed a
difference between `annotate` and `xform`. Feed
`{"g":"a","v":12.0}` to `annotate -k g '{{n}} = {{v}} + 1'`. Perl XS
prints `{"g":"a","n":13,"v":12.0}` because fetching from the tied hash
returns a copy. TS emits `{"g":"a","v":12,"n":13}`. Native used to
change the input type on a cache miss. It now follows Perl on both new
and repeated keys, including numeric strings and missing operands. Four
new cases also exercise nested, dynamic and abbreviated grouping keys.

With seeds 125104 and 5510115 the optional numeric operand `maybe` could
be a whole decimal after a fraction. The same history-dependent Perl
behavior described above then affected `maybe`. The arithmetic oracle now
applies the same rule to that operand in predicate and addition cases.
It still checks the identical untouched value in `v` and `info/x`.
All five additional seeds passed 96 of 96 comparisons each with
Cpanel::JSON::XS. Depending on the seed, seven to nine of those 96
require the documented arithmetic rule. These exploratory reruns overlap
the main suite and do not increase its reported case count. To repeat
them after installing the XS drivers, run

```sh
for seed in 7 4009 125104 5510115 20261228
do
    python3 native/diff.py --group properties --seed "$seed"
done
```
