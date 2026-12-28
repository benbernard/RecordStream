# Compatibility review

## Independent review

The independent, read-only review covered
[`ea9caa98ab5f63596b7adaf2f5af340c84c7b115`](https://github.com/benbernard/RecordStream/tree/ea9caa98ab5f63596b7adaf2f5af340c84c7b115).
The reviewer rejected a general Perl compatibility claim. The review found
six high-priority problems and no data-dependent handoff. The fixes and
measurements below are the implementer's follow-up. The reviewer did not
certify the revised binary. The claim supported here is agreement on the
selected cases, subject to the [exception ledger](coverage.md#case-ledger).

### Scope and evidence

The reviewer read the implementation and test harnesses, compared the CLIs
with generated data and arguments, and repeated the 615 data cases then in
the suite. The reviewer also reproduced 117 selector checks, 38 Unicode
checks and 96 property checks at each of four seeds. These overlap. All
1,008 large-file consistency probes agreed across file arguments, redirects
and pipes, three thread settings, 14 files of 2–17 MiB and eight commands.
Sixteen closed-pipe probes succeeded. The remaining `generate` probe used
an invalid invocation. SQLite probes covered creation, append, unusual names
and rollback.

Exploratory agreement counts apply to the **old build**. The strict probes
included formatting and the presence of diagnostics. The looser ones also
compared parsed data. They include invalid arguments, deliberate differences
and some probe mistakes. The reviewer sampled disagreements by category
without classifying every row. These are neither new passing test counts
nor a baseline for calculating a compatibility percentage.

| Area | Agreements / trials |
|---|---|
| Expressions, Cpanel XS | 2,839/3,000 strict, 3,951/4,000 loose |
| Expressions, PP | 497/500, plus 3,000 without a recorded total |
| Mixed commands | 1,426/2,000 |
| Sort, table, collate, other | 615, 580, 458, 569 of 700 each |
| Collate, PP | 221/350 |
| CSV, split, single and multiple regex import | 380, 468, 393 of 500 each |
| Key-value import | 600/600 |
| Valid values, malformed JSON | 445 and 497 of 600 each |
| JSON arrays, join | 365 and 342 of 500 each |
| Numeric aggregates | 438/500 |
| Fuzzy and nested keys | 861/1,200 plus 92 using an interpreter |

Other probes included 236 regex/flag combinations over 46 values and 15
Perl snippets. The reviewer did not run the upstream suites, server database
tests, other platforms or new builds. Explorer, updater, packet, XML, feed,
log, spreadsheet and chart code received limited or no independent coverage.
See [mapped tests](tests.md) and [database checks](databases.md) for the
separate automated coverage.

### Reproductions and fixes

Run `python3 native/diff.py --group review` from the repository root after
[building the CLIs](README.md#build-and-run). The 112 [review cases](../../native/tests/review.py)
run in the normal CI suite too. They compare stdout bytes, stderr category
and status. The driver suite adds two PNG and graph specification checks.
The [arithmetic checks](../../native/tests/arithmetic.py) add three
permutations of the wide samples below.

| Severity | Finding on the reviewed build | Change and verification |
|---|---|---|
| High | A filtered-out row bound fuzzy keys for a later chain stage. A new file reset the binding. | Bind each stage to the first row it sees, after upstream changes. Reuse the binding across files. The tests include a new field created by the previous stage. |
| High | An assignment of two comparisons joined by `&&` or `\|\|` produced a number or empty string with XS. | Keep the selected operand's type, including a boolean from `defined`. Check both boolean and nonboolean results with each decoder. |
| High | Valid selectors produced usage in pretty printing, flattening, table conversion, regex import and charts. Duplicate CSV columns disappeared. | Exercise names with spaces, dots and hyphens, nested, fuzzy and group selection, repeated CSV columns, slash separators and a leading `@` in split. Graph commands follow the distinct Perl field selection rules. |
| High | Sending a record through an evaluator rewrote untouched floating-point fields. A large JS number could come back as a quoted string. | Restore matching numeric projections recursively for Perl. Preserve JS numeric tokens and transport overflow with an exponent. Check nested arrays and objects, signed zero, overflow and the JS rounding of 2⁶⁴−1. |
| High | An external command returning 1 prevented later chain stages from finishing. | Treat the end of the external stream as EOF. For `grep nomatch` followed by `collate -a count`, Perl and Rust emit `{"count":null}` with status 0. Also check a child that writes rows before exiting 1. |
| High | Interpreted expressions could cost 15 times the Perl CLI time on short rows. | Compile more common expressions, batch eligible requests and use the XS wire codec when available. [Paired timings](performance.md#snippet-overhead) show the remaining cost. The mixed-filter result applies to compiled expressions. |
| Medium | Regex final-newline, vertical whitespace and bracket expressions had different semantics. | PCRE2 handles the tested comparison patterns, multiline anchors, `m//` and extended mode. It is not a complete Perl compiler. |
| Medium | Chained comparisons used the previous boolean as the next left operand. | Test adjacent operand pairs for numeric range and equality chains. |
| Medium | Integer conversion rounded 9,007,199,254,740,993. Remainder rounded its dividend before converting 10.5. | Keep the integer operand. The tested remainder of 9,223,372,036,854,775,807 is 7. |
| Medium | Substream used the global line number for the end expression. | Count start and end evaluations separately. With start 2 and end 4, all three emit rows 2 through 5. |
| Medium | Negative expressions were mistaken for options. | Check `grep '-1'` and `eval '-7 % 3'` against Perl. |
| Medium | An ordered chain turned malformed JSON and failed assertions into a generic error with status 1. | Preserve the failing stage's diagnostic and status 255. |
| Medium | Nested paths through a scalar silently produced blank values. A missing parent could start yielding values later. | Verify when sort actually compares, check scalar traversal and omit unavailable group paths at binding time for CSV, topn and collate. |
| Medium | Division by zero, invalid snippet syntax and an explicit exit produced the wrong diagnostic or status. | Track arithmetic errors, report compile failure with usage and propagate explicit status. Check output up to an exit in a batch. |
| Medium | A trailing slash created an empty field. | `{{value/}} = 7` updates `value`. |
| Low | Invalid unarray, out-of-range substring and missing fields differed. | Check scalar unarray failure, null substring results and which lookups add nulls in singleton sort, topn, inner and outer join and retained aggregate rows. |
| Low | Unfinished arrays, invalid count arguments, CSV DEL and nested overflow differed. | Discard unfinished array output, reject `count,v`, quote DEL and check nested overflow in pretty output. |
| Low | Numeric aggregates sometimes differed in the last significant digit. | See the wide examples below. Exact integer offsets avoid catastrophic cancellation. Other binary64 rounding differences can remain. |

The fast file reader and the ordered join both have regression cases for
unmatched keys. An empty database field and an absent input field compare
as empty strings in Perl. Looking them up can add explicit nulls to both
records. The additional inner-join probes caught a second code path during
follow-up. The TypeScript replay checks the recorded grep exit
status. It uses `--ts` for decollate. With `{"items":"text"}`, `decollate -d unarray,items,item`
fails with status 255 in Perl and the default native CLI. TS and the native
`--ts` route skip that row and exit 0. Perl prints usage and exits 1 for
`collate -a result=count,x`. TS and `--ts` also exit 1, with an extra
diagnostic and usage on stderr. Seven generated registry probes had
mistakenly supplied an operand to this zero-argument aggregator. The
collector now emits `result=count`, matching the TS registry definition.

Some evaluator limits remain. Matching a codec's numeric projection cannot
distinguish an intentional rewrite to exactly the same projected number.
JavaScript user code still sees binary64 numbers. Snippets using arbitrary
Perl, Node or Python require those interpreters. For example, assigning
`r["z"]=1` in a Python xform produced no row in both TS and native during
review. Adding `emit(r)` then produced `{"z":1}` in both. Warnings may differ beyond
the tested categories, and an uncommon combination of options can still
behave differently. No unclassified exploratory result is counted as a pass.

### Statistics with a large common offset

**High impact for tightly clustered integers.** Take four pairs with
`x = 10000000000000000 + k` and `y = 10000000000000006 - k` for
`k = 0, 2, 4, 6`. For each row of the table run `collate -a SPEC` on
the same four JSON records. The entries show the values under the generated
field names.

| SPEC | Perl Cpanel XS | TS | Rust XS |
|---|---:|---:|---:|
| `var,x` | −1.8014398509482e+16 | 18014398509481984 | 5 |
| `cov,x,y` | −1.8014398509482e+16 | 18014398509481984 | −5 |
| `corr,x,y` | −1.0 | 1 | −1.0 |
| `linreg,x,y` slope | 1 | 1 | −1.0 |
| `linreg,x,y` intercept | 0 | 0 | 2e+16 |

The mean offset is 3. The squared deviations sum to 20, so the population
variance is 5. The line is decreasing with slope −1 and zero residuals.
Forming the second moment at the original scale and subtracting the square
of the mean loses the small difference. Keep the native centered result for
these exact integers. This is part of the deliberate arithmetic exception.
The underlying statistics still use binary64, and the printed intercept
has 15 significant digits.

## Comparison results

**High severity, fixed for the tested profiles.** The Ubuntu CI reference
used Cpanel::JSON::XS 4.37. It failed six comparison assignments that
agreed locally with 4.40. Feed `{"v":0}` and `{"v":2}` to
`xform '{{ok}} = {{v}} > 1 && {{v}} < 3'`. The table shows just the
two new `ok` tokens. Input JSON booleans retain their type in all profiles.

| Encoder or CLI | First | Second | Native setting |
|---|---|---|---|
| Cpanel::JSON::XS 4.40 | `false` | `true` | default |
| Cpanel::JSON::XS 4.37 | `""` | `1` | `RECS_JSON_BACKEND=XS37` |
| JSON::PP bundled with Perl recs | `""` | `"1"` | `RECS_JSON_BACKEND=PP` |
| JSON::XS | `""` | `"1"` | `RECS_JSON_BACKEND=JSONXS` |
| TypeScript | `false` | `true` | `--ts` |

The differential harness makes one independent encoder probe before
launching the tests. It selects the native profile and compares the
reference's original bytes. It never adjusts the reference output for
these assignments. In normal use the binary does no probing and requires
no Perl executable for compiled comparisons.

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
