# Compatibility review

See [Intentional differences from Perl](intentional-differences.md) for the
current correctness rules. Older rounds below record the behavior at the
time of each review, including changes that were later superseded.

## Independent review

[Round 58](#fifty-eighth-independent-review) found one medium and two
low issues in 460 probes. The follow-up below covers the statistics and
string fixes and the remaining diagnostic limitation.
The [historical ledger](#reading-the-exploratory-ledger) classifies
18,539 comparisons across 57 reviews. Of these, 8,036 matched on replay,
4,188 differed intentionally and 6,315 were open at their recorded replay
revision. These are observations across builds, with many examples per
issue. They do not measure the current bug count.

### First review

The first independent, read-only review covered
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
and some probe mistakes. The first reviewer sampled disagreements by category.
The [replay](#replaying-the-first-review) lists each reproduced difference. These are neither new passing test counts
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
behave differently. The [exploratory ledger](results/exploratory.csv) records the remaining differences.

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
| `linreg,x,y` slope | 1 | 1 | −1 |
| `linreg,x,y` intercept | 0 | 0 | 2e+16 |

The mean offset is 3. The squared deviations sum to 20, so the population
variance is 5. The line is decreasing with slope −1 and zero residuals.
Forming the second moment at the original scale and subtracting the square
of the mean loses the small difference. Keep the native centered result for
these exact integers. This is part of the deliberate arithmetic exception.
The translated inputs also run directly against Perl. For the same
slope XS emits `-1` for the regression and `-1.0` for the correlation.
The underlying statistics still use binary64, and the printed intercept
has 15 significant digits.

### Replaying the first review

The first review used different comparators for different experiments.
For example, its looser comparisons ignored some missing versus null fields
and some differences between integers and integral floats. The old table
above preserves the reviewer's counts. I recovered the generators and
replayed **21,906 command lines** with the original seeds, the appropriate
Perl decoder, the archived Linux binary from the review, and a new local
release build. Each comparison in the [exploratory ledger](results/exploratory.csv)
checks stdout bytes, exit code and whether stderr was empty. It masks
process-specific hexadecimal reference addresses. A failed comparison
in either build is included. There is also a regression found on
`ddb3cdb` during the replay. The original input could trigger a panic
when a reference was evaluated twice and its printed address changed.
The ordered output path now retains the first error and the bytes that
preceded it. A deterministic reproducer checks that prefix.

The regenerated keys experiment gave 862 loose agreements instead of
861. A reference's printed address can affect the result. The recovered
regex generator has 256 command lines and 44 records per invocation,
different from the 236 and 46 in the reviewer's notes. The PP run with
no reported total gave 2,983 loose agreements in 3,000 trials. These are
reconstructed runs. The original reviewer did not archive a complete log
of stdout and stderr. The counts cannot identify the exact process-local
addresses or hash order of the original invocations.

### Second independent review

A different Claude session tested the immutable
[`ddb3cdb` executable](https://github.com/benbernard/RecordStream/tree/ddb3cdb4a9879967df42b7dd7499c43fa677c9cf)
against Perl and the compiled TypeScript CLI. It generated new inputs and
argument combinations, retained the disagreements and checked with more
than one seed. It also tested file arguments, redirected input, pipes and
different thread counts. The review found silent data loss and rejected a
general compatibility claim.

The reviewer ran 14,300 generated and 1,436 curated cases, plus 382
large-stream and 147 malformed-input checks. Across these 16,265 runs,
4,476 initially differed. The reviewer assigned 315 examples to 12 high
severity groups, 949 to 20 medium groups, 1,912 to 17 low groups, 533 to
intentional differences and 767 to faulty probes. These were rule-based
groupings checked on samples. No Rust panic was observed. The second
random seed covered 13 of 26 families. The third seed used ASCII data
and ran TS on disagreements only. These tests did not exercise live
database servers, network input, packet capture or real graph rendering.

The table summarizes the fixes to the reported examples. Passing a reduced
case does not establish that every input in the original group now works.
The ledger also covers 66 discrepancies from 300 preliminary probes outside
those totals. It retains cases with different failure statuses even when
the reviewer's primary comparison checked only the emitted prefix.

| Area | Findings and follow-up |
|---|---|
| Perl snippets | Interpolate keys in strings, regexes and dynamic variables. Use scalar versus list context for matches, Perl precedence for `not`, first-use binding after prior assignments, and the selected XS boolean string form. Handle negative expressions as operands. |
| Interpreter protocol | Keep control messages off the snippet's stdin, give `<STDIN>` access to buffered record bytes and set `$.` to the input line. Respect the distinct post-hook and join bindings. |
| Grouped records | Preserve siblings when the group key and output share a parent. Keep argument whitespace. Record individual `annotate` stores, including changes to array indices. Replaying a group no longer copies unrelated first-row fields. |
| Key syntax | Apply the unanchored case-insensitive regex search only after the exact and literal-prefix searches. Cover trailing slashes, late parents, array index errors, nested multi-key `topn`, stable fuzzy bindings and filename fields. |
| Nested operations | Emit the literal multiplex group label alongside the child record, preserve the original nested container, and forward array output as text. Bind successive flatten groups after earlier transforms. Evaluate deaggregation sources and suppress the leading empty token for a zero-width split. |
| Formats and errors | Preserve a CSV header before malformed input. Cover loose quotes, distinct escapes and record endings. Accept single-quoted and `qw` Apache format lists and test the difference between fast and strict quote handling. Skip directory operands. |
| Chain status | Use the exit status of the last operation in the parent process, including when a sort feeds a filter and no records match. A shell stage starts another process. |
| Determinism | Keep nested arrays in input order within a reference type in pretty output. Perl can order these by address. Grouping an array or object uses a fresh identity for each input reference. |
| Domain language | Cover percentile lists, escaped delimiters, quoted fold arguments, invalid casts, and conflicting cube key paths. Other parser differences remain in the ledger. |

The [reduced regressions](../../native/tests/fuzz_regressions.py) run
with `python3 native/diff.py --group fuzz`. The Apache cases use
`--group drivers` so the Perl reference has its optional log modules.
The standalone tests call both the public CLI and the operation-level
equivalent where the arguments differ. In particular, Perl's operation
harness accepts a separator before a multiplex subcommand and a filename
option after filenames. The actual Perl CLI rejects the separator and
tries to open late options as input files.

### Third independent review

A fresh Claude session tested the [3b61522 release build](https://github.com/benbernard/RecordStream/tree/3b615220aee362b9074ef52f5982d520fe6525c9)
on Linux x64 with Cpanel::JSON::XS 4.40 and the compiled TS binary. It
rejected the build as a general replacement. The reviewer ran 2,201
curated cases, 672 random pipelines with seeds 4242 and 9001, and 235
streaming comparisons on 30,000-row inputs. There were 439 disagreements
in the 3,108 comparisons. Five more tests failed with the writer held
open. The reviewer assessed five high and six medium issues. The review
used diagnostic presence and masked reference addresses. It omitted
live databases, packets, Explorer, self-update and other platforms.

| Finding | Follow-up and evidence |
|---|---|
| H1. Perl loop control | `next` skips the current record and `last` ends the loop. Cover xform, grep, assert, annotation and pipelines. A join operation sees cached keys from the two join operands, even without a current `$r`. |
| H2. Generated key paths | Resolve `generate --keychain` through object paths, array indices and fuzzy key specs. |
| H3. Lost precision entering Perl | Write round-trippable numeric operands on the private channel, including intermediate pipeline records. With timestamps 1700000000.123456 and 1700000000.123459 and a cutoff of 1700000000.123457, only the second record passes. The public encoder still prints doubles with Perl's precision. |
| H4. Output delayed until EOF | Flush buffered output when the next read could block. All five live probes returned data before EOF on `dcf16a7`. At two records per second, grep on a pipe or terminal, fromsplit, and a worker xform each returned data after the first record. At 200 per second, grep returned data after three. This was a liveness check on a shared machine. |
| H5. Multiplex child keys | Share successful literal and fuzzy bindings across child groups. A missing field in a later group no longer collapses rows or changes the selected column. Summing a reference still exposes the process-specific address. |
| M1 and M6. Apache logs | Respect format list order, including a common prefix of a combined line. Emit `UNKNOWN` for unknown Woothee fields. |
| M2. Comparison results in chains | Retain the scalar comparison separately from a JSON boolean inside the pipeline. A false comparison produces an empty CSV cell. |
| M3 and M4. Group names and aggregate paths | Retain nested group keys on collision, keep siblings, and allow an aggregate such as `g/z=ct` to replace the scalar group `g`. The collision policy below is deterministic. |
| M5. Invalid bytes | Intentional UTF-8 exception. Keep complete prior records, stop on the offending record and return 2. All 19 differences remain visible. Perl can copy the invalid bytes and TS can substitute U+FFFD. |

The ledger also includes 147 preliminary mixed-escape stream discrepancies
and nine paired open-writer and closed-reader probes, outside the reviewer's
444 examples. The latter feed two records, wait for the first output,
close the consumer and attempt 3,000 additional writes. Timing checks use
the first-output observation, independent of how many bytes one read
happens to return.

#### Group key collisions

Given two input rows with `g.p = 1` and `v` equal to 2 and 3, try
`collate -k g/p` with the aggregators below. Changing only the Perl hash
seed gave the following results in 15 trials per command. Native chooses
the rightmost outcome, preserving both children where possible and
reporting an error when a scalar and a parent object would occupy the
same field. Use distinct names to avoid relying on a particular order.

| Aggregator | Perl, 13 seeds | Perl, 2 seeds and native |
|---|---|---|
| `g/p=sum,v` | `{"g":{"p":5}}` | `{"g":{"p":1}}` |
| `g/z=sum,v` | `{"g":{"z":5}}` | `{"g":{"p":1,"z":5}}` |
| `g=ct` | `{"g":2}` | Failure, status 255 |

### Fourth independent review

A new read-only review of [dcf16a7](https://github.com/benbernard/RecordStream/tree/dcf16a7537d2522e711224adbda3c24d2a792215)
rejected the binary. It ran 1,230 probes including 27 repeated inputs.
Of these, 726 were curated or reduced examples, 290 used seeds 77, 4301
and 9917, 168 used mixed nested data at seeds 31 and 32, and 46 used
20,000 rows each. The reviewer found 289 Perl/native discrepancies.
TypeScript ran on every small input and 25 of the streams. The reviewer
checked stderr presence and masked process addresses and local paths.

| Finding | Reproduction | Follow-up on 6f2e918 |
|---|---|---|
| High, lost writes | With `{"id":1,"n":{}}` then `{"id":2,"n":100}`, run `xform '{{n/new}} = {{id}} if {{id}}'`. | The worker now rejects symbolic references. The first row survives and the second fails, including after 17,000 rows via file, redirect and pipe. |
| High, false join matches | Join on `@user` after the first row establishes `user_id`. A subsequent row has only `session_user_id`. | Keep the first successful binding on each side, including with custom operations and outer joins. |
| Medium, invalid reads | Feed `{"n":{"p":1}}` then `{"n":100}` to `collate -a sum,n/p`. | Fail on the second row. Check direct aggregate inputs, nested group keys, HTML and pretty output, flattening and interpreter reads. |

The reviewer assigned 72 cases to those three findings. On replay
70 matched. `4/b77/43` now fails at the same record as Perl but spells
an earlier zero differently. `4/b77/103` fails with status 255 where
Perl inherited errno 25. A proposed additional medium finding on
`topn` and `annotate` was withdrawn after Perl grouped unrelated
objects by recycled memory addresses. Native treats separate containers
as distinct. Eight open-input tests emitted output before EOF.

Malformed UTF-8 in `fromjsonarray` now returns 2. A complete preceding
array survives. No part of the array containing the bad byte is emitted.
This differs from Perl passing the invalid bytes through. Low-severity
differences remain, including missing warnings, PNG bytes and the empty
SQLite file Perl creates even after rejecting a late query. See the
[ledger](results/exploratory.csv) for individual results.

The ledger expands the fourth review to 276 small cases and 44 stream
comparisons by transport. Six of those compare divergent argument layouts
in the original stream harness. Repeating each with identical file
arguments matched Perl. An operand at the end of a chain belongs to the
last stage. An extra operand after a multiplex child can be rejected.
The `latencies` generator recreates each stream, including any invalid byte.

### Fifth independent review

A separate read-only review tested [6f2e918](https://github.com/benbernard/RecordStream/tree/6f2e918cee9a84e2bfa8bc19805236bcdd1974e5)
against Perl and compiled TypeScript. The reviewer rejected this build.
Of 813 comparisons, 440 matched real output, 173 were matching rejections
with no records and 200 differed. These counts include four repeat inputs.
The reviewer used 150 randomized cases at seeds 501 and 8128 and 36 stream
cases at seed 77 with 12,000 rows each. TS ran on all 777 small inputs
and the 12 file-argument streams. A few TS commands ignored their file
argument or timed out. The reviewer reproduced the fourth
round's previously failing direct reads, writes and fuzzy joins on fresh
inputs without seeing those failures. Deeper tests found further problems.

| Finding | Impact and correction |
|---|---|
| High, inject aggregate | `collate --ii-agg x 0 '$a+{{n/p}}' '$a'` discarded the accumulated value after a scalar parent. A failed evaluation now stops processing. Missing values still produce undef. |
| High, substream | Inside a chain or multiplex, rows after the end marker leaked into results. Reset the selection on the end record. The stage that reads input can stop the reader. A downstream stage can select another segment when the upstream operation keeps pushing rows. |
| Medium, nested reads | The domain-language `snip` valuation and `decollate -d split,n/s,/,w` ignored path errors. They now reject a scalar parent like the direct aggregate. |
| Medium, annotation | An interpreted snippet such as `{{o}}=sprintf("%s",{{n}})` used different cache entries for no selected fields and one empty field. Perl joins both to the same string. The interpreted path now uses the same key as the direct expression. |
| Medium, alignment | Accept the documented `toprettyprint --aligned l` and `--aligned r`, including before other flags and files. |
| Medium, misplaced file header | Preserve one `fromsplit` parser across all input files so that the second file retains its first row. |

On [556dfdf](https://github.com/benbernard/RecordStream/tree/556dfdf68de4008610e35a034feb21a2d8116e66),
66 of the 69 probes assigned high or medium severity match on replay.
Two file probes, `5/f8128/48` and `5/g77/10`, now reject the same invalid
path without producing an aggregate. Perl exits 25 and Rust exits 255.
In `5/f8128/74` the scalar groups match. Perl assigned the same annotation
to two different objects. Adding one unused empty object to an intervening
record made Perl assign distinct values, matching Rust. Native does not
use recycled memory addresses as group identifiers.

The replay also checks a quoted Apache user agent in default, fast and
strict modes, and invalid UTF-8 in the lookup file of inner and outer joins.
A comma-delimited `fromsplit --header` consumes one header across the whole
file list. The same option on `fromcsv` consumes one per file. The tests
use swapped column order to distinguish these behaviors. For `collate -a`,
Perl separates the output name at the last equals sign. For `-A`, the
separator comes first because the code can itself contain equals signs.

SQLite cases `5/l/22` and `5/l/23` created files with different digests.
Direct queries of both files showed identical `CREATE TABLE` statements
and all three rows in each case. The ledger retains the byte differences.
Perl selected both possible winners of the tied mode in `5/a/53` and gave
three different results for `each` during hash mutation in `5/b/32` across
six seeds. The ledger identifies those as unstable Perl results.

Review limits include Linux x86-64 only and no real server, packet capture,
graph rendering, Explorer or updater exercise in this round. The reviewer
read earlier review notes while checking exceptions. They also ran two
read-only Git commands and created two empty SQLite fixtures outside the
designated scratch directory by mistake, then removed them. They reported
no source or patch inspection and no tracked edits.

### Sixth independent review

A different Claude session tested [556dfdf](https://github.com/benbernard/RecordStream/tree/556dfdf68de4008610e35a034feb21a2d8116e66).
The supplied release executable had SHA-256
`769c8a90c71f9c0ca41e2b3b931dd8a0783a9ab54f4d8ba66337524bfc1e4b31`.
I verified the digest against the clean archive build. The reviewer
verified that the binary stayed unchanged but could not independently
confirm the source revision because the live checkout had advanced.

The reviewer rejected this build with **three medium issues and no high
issues**. Earlier high and medium examples passed on fresh inputs.
There were 731 comparisons, including 473 matching successes, 101
matching failures and 157 disagreements. Of the disagreements, 24
exposed those three issues, 51 were rated low and 82 were marked
intentional. The reviewer compared stderr presence. The separate
regression runner also checks the diagnostic category.

| Finding | Failure and correction |
|---|---|
| Annotation counter, 12 examples | A Perl helper used the input position for `$line`. In `annotate -k g '{{n}}="$line"'`, groups a, a, b must receive 1, 1, 2. Count only executions, including inside a chain or multiplex. The executor now shares the initially undefined counter across hooks in the same scope. |
| Domain language, seven examples | `decollate --dldeaggregator '_split(hosts,qr/, */,host)'` rejected the example in its own help. Parse the underscore aliases, nested valuations, quoted names and regex delimiters. Emit capture groups and retain trailing empty fields. |
| Shell pipeline, five examples | A failure before a shell stage discarded its entire input. Send all complete rows already emitted to the filter. Close downstream operations at EOF without finalizing a failed aggregate. |

On [81253d1](https://github.com/benbernard/RecordStream/tree/81253d14f3ceacf7c39cb548202de9ce8c466007),
22 of those 24 examples match Perl directly. The two malformed UTF-8
cases emit both valid rows, then reject the invalid record with status 2.
One further check with a downstream count emits `{"ct":2}` before the
same error. In all, 56 of the 157 differences matched on replay, 81 are
intentional and 20 remain open. This count treats three differences in
Perl's in-process chain state as open, even though the reviewer accepted
them as implementation effects. For instance, a downstream missing-key
lookup can alter the tied annotation cache in Perl and overwrite a real
value on a later input. Piping separate processes preserves that value.

Other corrections include treating an empty `join --operation` or the
string `0` as no override, as Perl does. The tests also check left
alignment on shrinking records, nested pivot sorting, partial fold
arguments, flags after a `fromre` pattern, and single-value percentiles.
The 20 open observations include 13 named-file failure statuses (25 in
Perl, 255 in Rust), the three chain effects, two decimal spellings after
numeric use, one PNG byte comparison and one redirected database
diagnostic. The ledger identifies each input.

The randomized sets used seeds 6151 and 9907. Each stream seed (4242
and 7313) supplied 9,000 rows per test with file, redirect and pipe
variants. The generator used ASCII notes on the second seed. Chain and
multiplex use redirection for the file variant too. A separate check
compared all decoded JSON records or CSV cells from five commands on
both seeds, interpreting the Perl Latin-1 byte for é as UTF-8 text.
All ten matched, including the prefixes before a late error. The byte
differences and nonzero statuses remain in the ledger. TypeScript ran
on all 641 small cases and 30 stream probes. It differed from Perl in
587 of the 671 comparisons.

The reviewer exceeded the suggested 200–400 probes. They ran two
read-only Git commands, consulted earlier documentation and tried older
review binaries despite the isolation request. They reported no patch
or source inspection. The round covered Linux x86-64 and excluded
servers, packet capture, Atom feeds, process listing, MongoDB, Explorer,
updates and gnuplot image output.

### Seventh independent review

A fresh Claude Opus 5.6 session tested
[81253d1](https://github.com/benbernard/RecordStream/tree/81253d14f3ceacf7c39cb548202de9ce8c466007)
on Linux x86-64. It verified the release binary's SHA-256
`749f4e5bcc63085d95069a4412b42a399e9dd0bd24d8ba11424e4a213f893ed2`
and used new inputs for the previous three findings. All three held up.
The reviewer rejected general compatibility after finding one high and
three medium problems in 790 comparisons. These included 381 matching
successes, 161 matching failures and 248 disagreements. The comparison
checked output, exit status, generated files and diagnostic presence,
masking process addresses. The review exceeded the suggested 200–400
probes. It covered neither remote services nor the graphical and
interactive interfaces.

| Severity | Examples | Failure and correction |
|---|---:|---|
| High | 19 | An interpreted assertion inside `chain` or `multiplex` printed an error, then kept processing and could report a partial total with status 0. Propagate the failure through the pipeline immediately, including when a group owns the interpreter. |
| Medium | 11 | A missing file in the first snippet stage could replace all named inputs with stdin. Parse the file arguments before trying to open them. Warn on each missing file and process the remaining operands in order. |
| Medium | 9 | `toptable -x x -y y -v m/v --recs` dropped rows that lacked an object at `m`. Once a column binds anywhere in the input, keep all coordinates and use null for the missing cells. |
| Medium | 14 | A single argument like `'tail -n 1'` names a shell stage in Perl. Run that command while preserving separate arguments as literal values. |

Replaying these four groups on
[8857ba5](https://github.com/benbernard/RecordStream/tree/8857ba5dc29f54315f01d513b1270da46cfc3f57)
gave 52 exact matches. The remaining shell example (`7/c90210/38`)
matched after decoding Perl's Latin-1 output and the native UTF-8 output.
Of all 248 disagreements, 69 matched on replay, 159 were intended and
20 remain open. The latter include four chain cases the reviewer
attributed to shared state or nested record display. Three matched when
Perl used separate processes, but they remain open against Perl's
in-process chain. Other open cases include diagnostics, exit statuses,
numeric string promotion and a trailing empty stage. The complete list
is in the ledger.

Seeds 7177, 90210 and 31337 supplied 180 generated chains and expressions.
Two more seeds, 5150 and 8087, supplied 6,000 sparse records each in 84
tests, including a failed assertion on record 5,555 and malformed input
near the end. The reviewer used file arguments, redirects and pipes with
variable chunk sizes. The replay checks ordinary pipes against the saved
output digests. Of 706 small cases, 195 used the Perl snippet interpreter.
TypeScript and Perl differed in 652 of the small cases and 18 of the 20
stream comparisons available for both. These counts include key order
and language differences.

### Eighth independent review

A fresh Claude Opus 5.6 session tested
[8857ba5](https://github.com/benbernard/RecordStream/tree/8857ba5dc29f54315f01d513b1270da46cfc3f57)
on Linux x86-64 and verified SHA-256
`2c94e8ac6ddbddf3483b0f57595c8e6142804fc823e498780bef586f4dcd5125`.
It found no high issue and two medium issues. Of 1,001 probes, 595
matched successful results, 202 matched failures and 204 disagreed.
Some invalid arguments came from the test generator. The reviewer
repeated the affected small cases with corrected options. Across 905
small cases, 827 TypeScript results differed from Perl. The 96 stream
tests compared native and Perl only. They used 5,000 records per seed
(61803, 27182 and 16180), including malformed input at record 3,501.

| Medium finding | Examples | Change |
|---|---:|---|
| Reading a missing field can create it before an abbreviated assignment target resolves. | 22 | Evaluate the source first. In `{{cpu}}={{cpu_total}}*2` on an empty first record, bind `cpu` to the newly created `cpu_total`. Reuse that binding for later rows and aggregate operands in the same process. Clear it at an external program boundary. |
| An array selector on an object could print an incomplete total and exit successfully. | 15 | Check the shape at each component of a path like `d/#0`, including when it changes after earlier successful reads. Stop on an incompatible container. |

On [c725719](https://github.com/benbernard/RecordStream/tree/c725719f3cc60f56e9efb881d70b154af025a3b5)
all 37 medium examples matched. Of the 204 disagreements, 69 matched,
87 were intended and 48 were still open at that point. Perl joins
escaped key-group components without escaping embedded slashes again.
Native now follows that rule for grouped columns, while direct aggregate
operands keep literal slashes. Other corrections cover trailing entry
delimiters in `fromkv`, array sources and failed shell commands in
`chain`, and unexpected file operands inside `multiplex`.

All three late syntax-error tests emitted 3,500 equal decoded rows over
a pipe. Byte differences remained in whole-valued numeric operands.
The status for a named file containing malformed JSON remained 255
instead of Perl's 25. Rejecting malformed UTF-8 uses status 2 and can
leave a valid prefix, including a partial total through an external
program. Check the pipeline status before using that total.

The reviewer exceeded the suggested 200–400 probes. This run did not
exercise remote services, interactive interfaces or other platforms.

### Ninth independent review

A fresh Claude Opus 5.6 session tested
[c725719](https://github.com/benbernard/RecordStream/tree/c725719f3cc60f56e9efb881d70b154af025a3b5)
on Linux x86-64 and verified the executable's SHA-256
`5964068b5f61d0ac382d63bd38ee8bf39fa51b113237e4fb982d3ef253ed364c`.
The reviewer found one high and two medium problems. The run compared
1,624 cases. There were 1,035 matching successes, 209 matching failures
and 380 disagreements on stdout, generated files, diagnostic presence
or exit status. In 352 of the matches stderr wording differed. The
ledger includes those 352 as separate open diagnostic differences.

| Severity | Examples | Failure and correction |
|---|---:|---|
| High | 21 | In `grep '{{error_count}}>5 \|\| {{error}}>5'` a true first condition skips the first read of `error`. Binding that name early could silently discard later matches. Bind each operand on its first executed read, in order, before parallel processing. |
| Medium | 52 | Reading an absent `cpu_sys` can create the key before `cpu` is read in the same expression. A subsequent `{{cpu_sys}}+{{cpu}}` can therefore add `cpu_sys` twice. Use the live row when each read executes, including nested fields and key groups. |
| Medium | 11 | `fromjsonarray -k a/b` silently returned null when `a` was a scalar. Validate each path. Stop at incompatible containers and publish the valid prefix of a complete array. |

Follow-up tests used
[0daf28f](https://github.com/benbernard/RecordStream/tree/0daf28f5cf7b8b74bff9a140f327018c6de10adf).
All 84 high and medium examples matched on the review criteria, with
72 byte matches and 12 differences in diagnostic text. One additional
multi-key example was initially counted as medium and ultimately
classified as hash order by the reviewer. It matched too. The
[late-read test](../../native/tests/pipes.py) skips the second operand
for more than 4 MB. Perl and native agreed on all nine combinations
of three filters and three input methods on 8,714,152 bytes.

Within an in-memory chain a prior literal lookup can constrain a later
abbreviation, and a prior abbreviation can redirect a later literal.
Share these bindings across stages up to an external program boundary.
Although the reviewer treated 65 differences as chain history, all 65
now match on the review criteria. In 19 cases diagnostics still differ
in wording. Other fixes distinguish undefined `$A` and `$B` from empty
context arrays and drop trailing empty aggregator arguments before
deriving the output name.

Of the original 380 differences, 136 matched on replay including stderr,
171 were intended and 73 were still open, including wording differences.
The 200 stream checks covered 3,000 mixed Unicode rows or 1,500 ASCII
rows per seed (2718 and 5150). Replaying 113 saved stream differences
against the original executable reproduced all but one broken-pipe
status race. TypeScript differed from Perl on 1,187 of 1,366 comparisons,
plus 21 wording differences. All native probes used the Rust engine,
309 with a Perl snippet helper.

The review exceeded its suggested case count, included repeated
follow-ups and exercised some invalid options. Both programs rejected
32 invalid `multiplex` invocations. Corrected small examples ran, but
no valid streaming `multiplex` comparison was made in this round.
The reviewer did not test real graph generation, remote databases or
other operating systems.

### Tenth independent review

A new read-only reviewer compared the release executable from
[0daf28f](https://github.com/benbernard/RecordStream/tree/0daf28f5cf7b8b74bff9a140f327018c6de10adf)
(SHA-256 `17b7430405e5a3b2bcbbe8e00a47367fddb8bfa1cd513b040b5f4156f7764165`)
with Perl on 852 cases. The verdict was no high issues and **two medium
issues**. Both produced wrong results with a successful exit status.

The common example had five rows with `cpu_total` values 50, 10, 70,
30 and 20. Only the last also contained `cpu`, with value 9.

* After `recs-grep '{{cpu}}||1'`, a downstream numeric sort on `cpu`
  incorrectly used 9 on the last row. Perl had already bound the
  abbreviation to `cpu_total`, so the last row belongs second. Sort now
  resolves the shared binding before selecting its flat-key optimization.
* After `recs-xform 'my $v={{cpu}}; {{x}}=$v'`, a downstream
  `recs-collate -a sum,cpu` returned 9 instead of 180. The persistent
  Perl helper now reports bindings acquired by executed field accesses
  to the enclosing chain. An external program still ends the shared scope.

Replaying the 13 sort and 22 helper examples on
[a4bb344](https://github.com/benbernard/RecordStream/tree/a4bb344ee47b90fe51535ba0fbf5b5178d00e9f5)
matched stdout, status, files and diagnostic category on all 35. One
uninitialized-value warning differed in wording. The reviewer also
reproduced 25 examples with two additional hash seeds. Invalid-seed
repeats were excluded. Other fixes reject bare or missing multiplex
child names, check extra operands and ignore downstream file arguments
to flatten. The new focused cases run with all four decoder profiles.

Of 107 output, status or file disagreements, the reviewer classified
35 as medium, 35 as low and 37 as intentional. Another 232 differed only
on stderr. The ledger includes all 339, including the remaining 241
stderr text differences where both sides printed a diagnostic. It counts
the two TypeScript-only `expandjson` invocations as intended extensions.
Of 745 cases with matching output, status and files, 106 included a
Perl failure. TypeScript differed from Perl in 526 of 600 comparisons.
Its empty output on many chains provides limited evidence there.

Stream probes used 3,000 mixed records, seed 31337. Nine valid multiplex
forms matched on redirection and pipes, including four also tested
with a pause. A trailing filename is a child argument and was rejected
by both. The other 13 commands matched across files, redirection and
pipes. The reviewer exceeded the suggested sample count and did not
test inputs over about 1 MB, graph rendering, packet capture, database
servers or other platforms.

### Eleventh independent review

A fresh read-only review of
[a4bb344](https://github.com/benbernard/RecordStream/tree/a4bb344ee47b90fe51535ba0fbf5b5178d00e9f5)
(SHA-256 `61a9c825b2e5f63b051ecdff7386c4d4315431c938f219e6db8fa89fcbf097e6`)
found no high issues and **four medium issues**. Of 488 comparisons,
102 differed on output, status, files or diagnostic presence. The reviewer
classified 50 as medium, 26 as low and 26 as intentional. Another 91
differed only in diagnostic text. TypeScript ran in 382 and differed from
Perl in 356.

| Issue | Cases | Change in the follow-up build |
|---|---:|---|
| A name first used after row one could select a different field in a later stage. | 15 | Let CSV and collate bind during input. Delay chained sort and table field selection until upstream processing finishes. Internal frames spill to disk after 4 MiB. |
| A downstream field binding could be invisible to an earlier stage on later rows. | 19 | Share lookups in the ordered pass of fused chains, refresh the persistent interpreter when new bindings appear and distinguish fuzzy guesses from literal readers. |
| The graph commands refused file operands. | 7 | Read each input in turn, including files without a final newline, keeping the same graph state. |
| Date parsing rejected minute precision, offsets, Apache log dates and other common forms. | 9 | Accept the tested formats and apply the reference's time-zone handling, including ignoring the Apache suffix. |

Replaying all 193 discrepancies on
[101edf1](https://github.com/benbernard/RecordStream/tree/101edf16b11283dde584ed8b88a336d170da9682)
matched all 50 medium cases on output, files, exit status and diagnostic
category. Four still differed in warning text. The ledger counts 96 text
differences as open. The remaining open examples include different usage
for invalid stages, floating-point spelling, error status, and `annotate`
followed by `delta`. In that last case Perl can write through the tied
record into its annotation cache, affecting later deltas. Three examples
remain open. The Unicode exception covers suppression of a wide-character
warning in `tocsv`.

The 488 cases exceeded the suggested sample size and include 56 pipe
partners. The count excludes 30 repeats using two additional hash seeds.
Scripts used wrappers on PATH for pipeline tests. The reviewer tested
2,500-row streams, redirected and paced input, GD output bytes and
gnuplot script text. They did not test rendered gnuplot images, database
servers, packet capture, process snapshots, feeds, multi-gigabyte files
or other platforms.

### Twelfth independent review

A new read-only reviewer tested
[101edf1](https://github.com/benbernard/RecordStream/tree/101edf16b11283dde584ed8b88a336d170da9682)
(SHA-256 `a05b8466e7f02f92bf436c8ed0f1477085fb603535ea630db822ae3332eb363b`)
with 408 main comparisons and 62 follow-ups. This exceeded the suggested
400 main cases by eight. No high issues were found. **Three medium issues**
accounted for 20 of 80 differences in output, files, status or diagnostic
presence. The reviewer rated another 31 low and 29 intentional. A further
66 differed only in stderr wording. TypeScript ran in all 470 comparisons
and differed from Perl in 439. Perl failed in 39, including invalid probes.

| Medium finding | Cases | Change |
|---|---:|---|
| `substream` passed `-` as the current filename, so predicates silently selected the wrong records. | 6 | Pass the actual filename to the persistent interpreter for both begin and end, including after empty files. |
| `normalizetime` rejected valid dates. | 9 | Parse slash dates, named weekdays, 24-hour midnight, fixed zone abbreviations, reordered fields, ISO week dates and compact timestamps. This does not implement all of Date::Manip. |
| `togdgraph` ignored plot and label colors and misread GD color names. | 5 | Match the palette, layer order, filled box, text colors, whole-pixel bar spacing and rounding. Compare the PNG bytes as well as stdout. |

All 20 medium examples matched exactly in the replay of the 146 saved
differences on [72326c7](https://github.com/benbernard/RecordStream/tree/72326c7407a98d8902f215a3068fd5c5cfa509ca).
The other fixes cover fractional divisors above the unsigned range,
`eval --chomp` on undef, missing plot keys, probing the renderer before
input, plot title handling and the reserved Perl word `last`. The CLI
rejects `last('x')` in a domain language expression. Use `_last('x')`.
The operation fixtures test the literal CLI rejection before using that
spelling to verify the aggregator itself.

There are 70 open diagnostic text differences, nine different usage
messages on invalid input and one SQLite file with different page bytes
despite equal rows. Of the 40 intended differences, eight involve a Perl
lookup cache indexed by path components joined with hyphens. Reading
`a-b` can make a later `a/b` access the wrong value. Rust keeps these
paths distinct in either order. Three preserve the input number `219.0`
instead of narrowing it after snippet evaluation. The remaining cases
involve Unicode, malformed UTF-8, exact integers, process addresses and
hash order. On two Linux systems a Perl die hook observed errno 2 and 25
for the same malformed dates. The tests preserve the measured status and
require an empty stdout, a diagnostic and a stable native exit of 25.

All saved probes ran at reduced priority. Preliminary checks and unsaved
follow-ups on file predicates, flattening and join order did not. The
reviewer compared six stream commands across redirects, pipes and paced
pipes with up to 2,500 rows. They did not test database servers, process
snapshots, packet captures, feeds, rendered gnuplot images or other
platforms. For the saved stream comparisons, `--stdin` on the archive
reader recreates the original input. A shell command with `$GEN` in its
arguments used a generator for that input.

### Thirteenth independent review

A fresh read-only reviewer tested
[72326c7](https://github.com/benbernard/RecordStream/tree/72326c7407a98d8902f215a3068fd5c5cfa509ca)
(SHA-256 `b643112932f46ea46d56edac537fa939fffe39459edd509d5f1b9d14c866fdd7`).
Of 494 comparisons, 99 differed from Perl on output, status, generated
files or the presence of diagnostics. Another 61 differed in diagnostic
wording alone. TypeScript differed from Perl in 434. **Two high and
three medium issues** account for 60 examples. The reviewer rated 20
other differences low and 19 intentional.

| Severity | Finding | Cases | Change |
|---|---|---:|---|
| High | Dates such as `7/4/23` and `Jul 2023` silently selected the wrong year. | 7 | Separate date and clock parsing and apply the two-digit year window. |
| High | A filter on `$filename` inside `chain` could silently discard all the records. | 5 | Share the current reader name until a shell boundary. Annotate sorted output at emission. |
| Medium | `normalizetime` rejected valid dates. | 23 | Handle additional named dates, ordinal days, clock suffixes and offsets. |
| Medium | `toptable` and `stream2table` chose a new fuzzy field on every record. | 13 | Share the field binding across records. |
| Medium | `collate -A` rejected setup code from its own help and failed on array or hash results. | 12 | Capture setup variables and bind the transformed value directly. |

All 60 agreed on the review criteria on
[a592fda](https://github.com/benbernard/RecordStream/tree/a592fdaaab91acdad29c256c19541d821e89e047).
The 13 pivot cases still differed in diagnostic text. The ledger counts
them as open. Seven low cases now match, including both plots with
`long_ticks` or `show_values`. A nested aggregate timed out in Perl
and returned a result in Rust on replay. We do not emulate a hang.
The timeout gives no evidence of agreement on the aggregate value.

There were 400 main comparisons, 82 follow-ups (including two extra
hash seeds) and 12 approved replacement probes. Some original chains
read no input because filenames came after the final stage. The
replacement probes put them on the first stage. Neither the multiplex
file probes nor the SQLite invocations established valid data handling
in this round because of argument mistakes. Seven stream cases used
up to 3,000 records. The six transport comparisons agreed within each
engine across redirects, pipes and paced writes. The named-file mode
was invalid for the chains. The archive reader recreates the six
generated inputs with `--stdin` or `--file in`.

### Fourteenth independent review

A new read-only reviewer tested
[a592fda](https://github.com/benbernard/RecordStream/tree/a592fdaaab91acdad29c256c19541d821e89e047)
(SHA-256 `ef6198783260f03f8e98a9906bc8ed88b63fdd48a8e1efc0dfcf7bcb4e745444`).
Of 471 comparisons, 113 differed from Perl beyond warning text or
repetition. The reviewer found **two high and six medium issues** in
46 cases, plus 38 low and 29 intentional differences. Another 79
differed in stderr wording or repetition. The TypeScript index records
409 differences including order and formatting. The reviewer counted
349 after excluding differences attributed only to JSON key order.

| Severity | Finding | Cases | Change |
|---|---|---:|---|
| High | Chained CSV imports treated subsequent headers as data, silently shifting column assignments. | 5 | Start a new CSV parser for each file and retain downstream state. |
| High | Computed aggregate arguments such as `$p=90; perc($p,"t")` silently selected the wrong values. | 6 | Evaluate the Perl setup once and pass the resulting arguments to the native aggregate. |
| Medium | Other valid aggregate and key expressions failed, including lexical setup and user functions. | 20 | Construct a native plan from the setup result and keep captured variables in the key evaluator. |
| Medium | A regex-selected table column omitted nested values seen before its first scalar. | 5 | Spool full rows for dynamic selection and measure widths only when the field is selected. |
| Medium | `decollate` rebound a fuzzy key on each record. | 3 | Cache the first binding for each step. |
| Medium | Dates with certain explicit UTC offsets failed. | 4 | Accept short and adjacent offset forms. |
| Medium | A wall time in a daylight-saving gap failed. | 2 | Follow Date::Manip DM5's single [default offset](README.md#time-zones). |
| Medium | `$filename` after a JSON array import was always `-`. | 1 | Notify the chain of each file as the importer opens it. |

All 46 matched Perl on stdout, files, exit and diagnostic presence on
[78bd2a7](https://github.com/benbernard/RecordStream/tree/78bd2a753e1a6275c54610c8945538fb8fba1b19).
Four still differ in diagnostic text. A separate low finding exposed
real data loss when six object-valued pivot headings reused one temporary
address. Retaining distinct references restores the six values. In
`stream2table`, removing a top-level object before storing its row lets
Perl reuse a freed address. With six identical objects, PP gave six
columns in one row. Three XS decoders gave one column in each of six
rows. Rust keeps six columns. The regression requires all six values
and checks a retained nested reference separately for exact agreement.
A non-ASCII graph title gave different PNG bytes but an independent
comparison found the same decoded pixels.

The reviewer ran 352 main cases and 119 follow-ups, exceeding the
follow-up allowance of 80. They separated snippet trace lines from
diagnostics after the first two sets and reprocessed the saved results.
Some initial multiplex and SQLite probes were invalid. Corrected probes
covered stdin and chained multiplex, plus SQLite with Unicode. Direct
multiplex file arguments were untested. Four `--accumulate-right`
commands produced no output in either engine. Six seeded chains used
40 to 1,500 records across five transports. One still differs on an
unmatched fuzzy CSV heading. Database servers, packet capture, other
platforms and larger inputs were outside this round.

### Fifteenth independent review

A new read-only reviewer tested
[78bd2a7](https://github.com/benbernard/RecordStream/tree/78bd2a753e1a6275c54610c8945538fb8fba1b19)
(SHA-256 `d58bd9fe07f6d4b997eb14dc67ae8c5ae2ae4d81c5709ac092a97ec8966aa6df`).
Of 477 comparisons, 95 differed on output, status or files and 69
differed only on stderr. The reviewer found **two high and three medium
issues** in 38 cases, plus 26 low and 31 intentional differences.
The TypeScript index records 416 differences including order and stderr.
The reviewer counted 379 after excluding stderr and JSON order alone.

| Severity | Finding | Cases | Change |
|---|---|---:|---|
| High | Computed arguments silently produced the wrong aggregate. For example, `perc(50+40,"t")` gave 4 instead of 8. | 12 | Evaluate the Perl expression before compiling the resulting aggregate. Leave quoted templates for later evaluation. |
| High | `subset_agg` lost captured variables and `uconcat` printed a variable name in place of a separator. | 5 | Retain the capture environment and resolve the assigned separator. |
| Medium | Valid domain language expressions failed, including `val(sub {...})`, constructed regexes and chained `--dla`. | 15 | Pass the record to the valuation, preserve regexes and normalize options in chain members. |
| Medium | Descending pivot sorts ending in `*` placed `ALL` last. | 4 | Apply the sort direction to the entire comparison, including totals. |
| Medium | `todb --type sqlite` rejected a file operand without `--dbfile`. | 2 | Use the default `testDb` and treat remaining operands as files. A late `--drop` cannot delete an existing table. |

On [33aa15a](https://github.com/benbernard/RecordStream/tree/33aa15aa264b2566af2f1d3af66a42b18a4b0430)
all 38 matched Perl on stdout, files, exit and diagnostic presence. Four
still differ in diagnostic text. The file comparison checks existence
for SQLite and hashes for PNGs. A separate check queries the database
after two imports. The same missing-table query exited 2 for a file and
255 for an in-memory database in Perl. Both cases have regressions.
The two scatter series now use distinct filled and open square markers.

The reviewer ran 396 main cases and 81 follow-ups, exceeding the
follow-up allowance by one, plus help probes and a separate pixel
comparison. The ledger uses the saved per-case results. The report's
overview counted one fewer stderr-only case than the saved data.
Both programs exited nonzero in 51 probes. These include invalid
multiplex invocations and SQLite argument orders. Native commands rejected all ten malformed UTF-8 inputs with status
2. They can emit complete records before the error, and the diagnostic
lacks a file and line number. Database servers, packet capture, other
platforms and performance were outside this review.

### Sixteenth independent review

A new read-only reviewer tested
[33aa15a](https://github.com/benbernard/RecordStream/tree/33aa15aa264b2566af2f1d3af66a42b18a4b0430)
(SHA-256 `e39b343825e673c7ec785d0b11569eaff7e92a09b8157382b680958f08185a91`).
Of 520 comparisons, 83 differed in output, status, files or diagnostic
presence, and another 55 differed in stderr wording. The reviewer found
**two high and three medium issues** across 19 cases, 15 low-severity
differences and 49 intentional differences. The TypeScript comparison
found 457 differences after excluding diagnostic wording and JSON key
order alone.

| Severity | Finding | Cases | Change |
|---|---|---:|---|
| High | Quoted percentiles in `percmap` changed both keys and values. | 2 | Parse strings inside argument lists before constructing the aggregate. |
| High | A child process printing JSON could silently replace a response and lose records. | 1 | Keep Perl worker replies on a separate handle and capture file descriptor 1. |
| Medium | Other direct writes and child process output disappeared or stopped processing. | 4 | Capture `syswrite` and subprocess output alongside Perl prints. |
| Medium | The documented `toprettyprint --n 2` treated the limit as a filename. | 3 | Accept the separate limit argument and retain filename handling for unrecognized switches. |
| Medium | Valid computed percentiles and Perl expressions in aggregators and key generators were rejected. | 9 | Evaluate computed arguments during plan setup and retain the native parser for literal plans. |

The 400 initial cases and 78 follow-ups included 39 chain invocations with
bare command names and three SQLite examples with misplaced options.
The reviewer ran 42 authorized replacements, changing some input data
too. Both sets remain in the counts. Three replacements were inconclusive.
The stream tests covered redirects, pipes, file arguments and paused
writers up to 1,100 records. They found four Unicode width differences.
The review excluded server databases, packet capture, other platforms,
very large inputs and performance.

All 19 high- and medium-severity cases matched on replay at `c30d2a6`.
A separate test reproduced JSON-looking writes from JavaScript and
Python. These workers now prefix their replies, and a three-record test
checks raw writes both with and without a final newline. The prefix supplies
framing only. Snippets remain trusted programs. Malformed UTF-8 now
aborts both SQLite input paths with status 2 and rolls back the transaction.
The ledger retains 61 diagnostic wording differences, a missing pivot
warning, three malformed-input statuses and a file side effect after
invalid database options. The first-row-only Perl exception state is
classified as a history-dependent exception. The TypeScript index has
458 rows under its byte comparison rules.

### Seventeenth independent review

A new read-only reviewer exercised
[c30d2a6](https://github.com/benbernard/RecordStream/tree/c30d2a6e84ea2dd82c91c2ad8ffa30e84b9e2c8f)
(SHA-256 `a5110250cb6a311c7092f6dd1316c02f3c53181261644e8eee658e7ae5588afc`).
The reviewer found **two high and six medium issues** in 40 cases.
Of 479 comparisons, 160 differed beyond diagnostic wording and 54 more
differed on stderr alone. The 160 include 26 low-severity and 94
reviewer-designated intentional differences. TypeScript differed from
Perl in 441 cases.

| Severity | Finding | Cases | Change |
|---|---|---:|---|
| High | A child reading stdin could hang while Rust waited for a worker response. | 13 | Send requests on a private descriptor on Unix. Preserve file offsets for seekable input and keep buffered pipe data in the reader. |
| High | Printed lines could enter a chain as extra records or stop it on invalid JSON. | 6 | Send direct output to the final writer independently of records sent downstream. |
| Medium | Aggregators, key generators, substream predicates and join operations dropped printed text. | 6 | Forward side effects alongside the relevant record or aggregate. |
| Medium | Perl `END` blocks lost their final output. | 3 | Drain a final reply when the Perl worker exits. |
| Medium | Changes to Perl output separators corrupted the protocol. | 3 | Localize separators during worker I/O and send redirected output to the selected handle. |
| Medium | `int` and `%` turned NaN into zero. | 6 | Retain nonfinite operands in floating-point arithmetic. |
| Medium | Calling an anonymous Perl constructor failed at setup. | 2 | Evaluate the constructor and reserve deferred code references for valuations. |
| Medium | Reopening stdin failed on a tied handle. | 1 | Release the tie on explicit reopen. |

The review used 424 initial probes and 55 follow-ups, exceeding the target
of 400 initial probes while staying under 480 overall. Of the 43 probes
marked invalid, seven had misplaced filename or database options. The
reviewer supplied corrected examples. Five other probes failed in both
implementations. A 900-record chain, paused input and early pipe closure
on a 3,000-record input matched. Two seeds did not establish the cause
of every apparent hash-order difference. The review excluded database
servers, packet capture, other platforms, large files and performance.

All 40 high- and medium-severity cases matched on replay at `a0248a8`.
Additional checks cover reopened stdin within a stream, a separate file
argument with stdin available to a child, and JavaScript syntax errors.
The latter exposed a blocking read on interpreter shutdown. The Node
worker now uses an event-driven socket for the Unix request pipe.
Non-Unix builds use the original request channel. The Windows Perl
worker gives child processes an empty input stream. These descriptor
tests ran on Linux.

Of the 70 remaining discrepancies, 56 involve diagnostic wording alone.
Six numeric sorts disagree on where to put a NaN. Three results differ
in numeric spelling. The others cover a malformed chain, a missing NaN
warning, relative paths after `chdir`, Perl caller and line information,
and status 1 instead of 2 for a malformed UTF-8 snippet file. The
reviewer grouped this last case under Unicode differences. It remains
an open bug here because the status is inconsistent with other invalid
input. Streaming commands may already have emitted records when they
detect invalid UTF-8. Check the exit status before using the output.

### Eighteenth independent review

A fresh read-only reviewer compared
[a0248a8](https://github.com/benbernard/RecordStream/tree/a0248a8bf25893d0dc92fc4fd70650e7651ae6f4)
(SHA-256 `c48bfaa8224eaf2872bd687fd041bd23f32a9366fd327a7c9275c573f38c58da`)
with both CLIs in 479 cases, using base seed 13530584. The reviewer
confirmed the previous high- and medium-severity fixes and found **one
high and six medium issues** in 39 new examples. Of the 103 differences
beyond stderr wording, the reviewer classified another 18 as low and
46 as intentional. A further 88 had different diagnostic text, including
26 with a different number of lines. TypeScript differed in 433 cases.

| Severity | Finding | Cases | Change |
|---|---|---:|---|
| High | Perl snippet I/O could corrupt Unicode text from a child process, file, environment variable or filename. Text written to a file and arguments to byte functions could also use the wrong encoding. | 18 | Give text handles a UTF-8 layer, respect explicit decoders and encode character arguments to byte functions as UTF-8. |
| Medium | Direct prints bypassed the next shell stage. | 6 | Route direct writes to the shell stage at the end of the current in-memory segment. |
| Medium | Bare `eof` could wait on the private request pipe. | 2 | Test the input reader used by the command. |
| Medium | `eof()`, `<>` and `$ARGV` observed the wrong stream. | 3 | Bind the current input handle and filename when evaluating a record. |
| Medium | A user-defined `slot` or `read_request` could replace a worker helper. | 3 | Use a separate Perl package and explicitly qualify generated field access. |
| Medium | A status set in `END` was lost. | 3 | Read the interpreter status after draining final output. |
| Medium | Closing, changing the layer on or testing stdin could fail inside the worker. | 4 | Implement those operations on the input adapter. |

The 409 initial cases and 70 follow-ups stayed below 480 overall. Initial
smoke and help commands were outside these counts. Both CLIs failed with
empty stdout in 45 comparisons, including some deliberate invalid cases.
Three misplaced database flag probes were followed by corrected queries.
A 1,500-record pipeline, a chain through a shell program, an early close
and a paused pipe matched. The reviewer inspected strings in the executable
to choose function names and did not read source. This round did not
exercise prints in multiplex, server databases or non-Linux platforms.


On [14fec1b](https://github.com/benbernard/RecordStream/tree/14fec1b0e3084e4b76a9f32b75b8f62690dc7c1c),
36 of the 39 high and medium cases matched Perl on replay. For the other
three, Perl looked up the wrong filename. The native result used the actual
UTF-8 path. I checked every returned line or checksum against the supplied
file contents. The Linux pipe suite also checks text read from accented
and Japanese filenames and the bytes passed to a Base64 encoder. These
checks cover common text and module calls. A lexical I/O layer cannot infer
the intended encoding of an arbitrary byte stream. Use an explicit layer
such as `:raw` for binary files.

The replay also corrected the low-severity join case. Perl pushes the
original database record after evaluating the expression. Mutations to
its fields survive, but assigning a new record to the local `$d` does not
replace it. The remaining open rows comprise 88 diagnostic text differences
and 11 differences involving numeric sort on NaN strings, domain expressions,
option placement, invalid usage and process state. The native reader treats
filenames literally, including a name that ends in `|` and would cause
Perl to run a command. Malformed UTF-8 still stops processing with status
2. A streaming writer may already have emitted partial output, including
an unfinished JSON array. Buffered commands may have written nothing.

### Nineteenth independent review

A different reviewer tested
[14fec1b](https://github.com/benbernard/RecordStream/tree/14fec1b0e3084e4b76a9f32b75b8f62690dc7c1c)
(SHA-256 `a0e793730d6e44e92cc97b597f520707e0b10dc55bc6167e5ca239cb66bcc683`).
Of 479 comparisons, 118 differed beyond stderr wording. Another 75 had
different diagnostic text, including 22 with different line counts.
TypeScript differed from Perl in 441 cases. The reviewer identified
**three high and six medium issues**. Another 23 examples were rated low
and 51 were intentional differences. The reviewer reproduced the earlier
fixes and found related problems with different inputs.

| Severity | Finding | Cases | Change |
|---|---|---:|---|
| High | Byte functions could receive characters, yielding incorrect checksums or losing a matching record. | 10 | Pass UTF-8 bytes at the record boundary for byte-oriented programs, including qualified calls, method calls and imports. |
| High | Text from directory calls, raw or in-memory handles, and external modules could be encoded twice. | 12 | Convert well-formed byte strings back to characters on return. Remove the special case that changed decoding when a field or comment contained `decode` or `unpack`. |
| High | An implicit UTF-8 output layer corrupted binary files. | 3 | Keep Perl's native file layers. Test binary copies and packed bytes on disk. |
| Medium | A pipeline lost the exit status set by a Perl `END` block. | 2 | Retain the worker status until the command exits. |
| Medium | Remaining filenames, localized `@ARGV` and line numbers after closing `ARGV` differed. | 4 | Track file transitions and allow a localized list to supply more input. |
| Medium | Defining helper names in a snippet lost records. | 3 | Install the two reserved xform callbacks after compilation and pass scalar and array outputs through the queue. |
| Medium | Byte reads, writes, embedded JSON and scalar handles could fail. | 4 | Retain byte-oriented I/O and support partial reads in the input adapter. |
| Medium | Several parsers and multiplex misread `-fk` as a file or rejected it. | 4 | Resolve it as an alias outside the six commands using short-option bundling. |
| Medium | Binary reads returned incorrect lengths. | 2 | Do not add a decoding layer to command output and file reads. |

The initial 400 probes and 79 follow-ups used base seeds 90417733,
55120639, 7733184 and 314607. The reviewer read embedded source in the
binary to select some follow-ups. Initial smoke and help calls were
outside the counts. Both processes failed without output in 36 cases.
Some invocations were invalid, including SQLite probes with misplaced
options or a duplicate `id` column. This round provides little evidence
on database writes. Slow input, a 3,000-record pipeline, early closure
and chains with shell stages matched. Server databases, live capture,
large-file performance and other operating systems were outside scope.

On [6d80a3b](https://github.com/benbernard/RecordStream/tree/6d80a3b4c68e414350852a1a34cf2ef7b41a5f25)
all 25 high and 16 of the 19 medium cases matched Perl on replay. The
other three now have the expected behavior with intentional Unicode
corrections. I verified both source filenames and the header after a
byte order mark in the second CSV file, the decoded fields of embedded
JSON containing `café` and `Łódź`, and the table contents and exit status
2 of the chain. The table measures characters instead of encoded bytes.
Additional tests check binary output directly, compare three digest
calling conventions with Python, and verify numeric types on four
reference decoder profiles.

Of the 92 remaining open rows, 80 differ in diagnostic text. The other
12 cover invalid invocations, SQLite error status with a duplicate
column, process name, numeric spelling and sort order on NaN strings.
The new tests do not establish a general encoding rule for dynamically
loaded Perl modules or snippets that mix byte and character operations.

### Twentieth independent review

A fresh reviewer compared 478 cases on
[6d80a3b](https://github.com/benbernard/RecordStream/tree/6d80a3b4c68e414350852a1a34cf2ef7b41a5f25)
(SHA-256 `6a767621d481ecca4c69d18a3cc916dc2ba94a97f79c8536f521e7fb5c1bb892`).
The 400 initial cases and 78 follow-ups included 139 differences beyond
diagnostic wording and another 70 in wording alone. TypeScript differed
from Perl on 435 cases. The reviewer found **three high and two medium
issues**, plus 16 low-severity cases and 79 intentional differences.

| Severity | Finding | Cases | Change |
|---|---|---:|---|
| High | A literal accent in a pattern, comparison or key could stop matching when the snippet also performed byte operations. | 13 | Compile byte-oriented programs with literals in the same UTF-8 byte representation as their input. |
| High | Raw file writes could silently emit Latin-1 or fail on wide characters. | 15 | Preserve the UTF-8 bytes of source literals for file handles and system calls. |
| High | Digest and Base64 operations received the wrong bytes for literals. | 6 | Use the same literal representation for byte-oriented helpers. |
| Medium | A space after a closing quote before a tab could merge cells or rows. | 7 | Preserve the tab as a delimiter and follow each reference CSV decoder's handling of loose quotes. |
| Medium | Binary standard output could be re-encoded as UTF-8. | 3 | Carry byte output separately from character output, including evaluation results and `END` blocks. |

On [742fed3](https://github.com/benbernard/RecordStream/tree/742fed3f0873e42a71067e7aa0a2d39236b2c077)
all 34 high cases and nine medium cases matched Perl on replay. The
remaining tab-delimited case produced the same four records with an
intentional UTF-8 correction for `é`. Of 73 open rows, 66 differ in
diagnostic wording. The others cover invalid options, a missing pivot
warning, source and input line numbers, and number spelling. Character
operations can still differ from byte operations. For example, percent
escaping a character's code point gives `%FC` for `ü`. Encode the string
as UTF-8 first to escape the two bytes as `%C3%BC`.

Small SQLite read, append, drop and query probes passed. Forty probes
produced no output or files in either implementation. Eight array cases
included process-specific addresses. A malformed command-line argument
was rejected by the test launcher before reaching either implementation.
This review did not exercise database servers or other platforms.

### Twenty-first independent review

A new reviewer tested
[742fed3](https://github.com/benbernard/RecordStream/tree/742fed3f0873e42a71067e7aa0a2d39236b2c077)
(SHA-256 `396a62fb893fe2a3a0f27a77d457955cb89a9f1e65f3778b64327cf499c23617`).
The reviewer ran 400 initial probes and 79 follow-ups, using seed 2100742
plus offsets for the generators. Perl and Rust differed in output, status
or files on 113 cases. Another 76 differed only on stderr. TypeScript
differed from Perl on 449. The reviewer identified **two high and three
medium issues**, 22 low-severity cases, 70 intentional differences and
69 diagnostic wording differences.

| Severity | Finding | Cases | Change |
|---|---|---:|---|
| High | An empty filter read from the environment silently dropped every row. | 3 | Scope the worker's setup matches so an empty user pattern cannot reuse a match against the program source. |
| High | URL escaping produced incorrect bytes or failed on wide characters. | 6 | Supply UTF-8 bytes for `uri_escape` and `uri_unescape`, including imported functions, keys and literal arguments. |
| Medium | STDERR and raw STDOUT could emit Latin-1 bytes. | 10 | Write text diagnostics as UTF-8 and preserve the input bytes for binary handles. |
| Medium | Failed matches exposed translated snippet source through the special variables for text before and after a match. | 5 | Keep internal matches out of the dynamic scope of the user program. |
| Medium | `Encode::decode` received characters where it expected bytes. | 3 | Preserve the UTF-8 input to explicit decoders, including imported calls. |
| Medium | A hand-written percent encoder escaped code points. | 1 | Recognize the common `sprintf` and `ord` idiom and escape bytes. |

An additional probe found that a byte-oriented snippet could miss an
accented hash key or insert a second, corrupted key. The worker now
transports keys and values together and copies the result before returning
it, so a closure can still use the same record on the next call. Tests
cover nested and computed keys, literal keys in two scripts, and a
record retained between calls.

On [e393de4](https://github.com/benbernard/RecordStream/tree/e393de4b7b0d1721db83fcbbe4676f4ea7753017)
all nine high and 19 medium probes passed the checks for the reported
defects. The two redirected diagnostic logs match with the requested
backend and interpreter traces removed. One decoding case writes
valid UTF-8 instead of Perl's mixture of Latin-1 and double-encoded
text. One combined case matches all four pattern checks and also tests
two unspecified record orders.

The reviewer saw the same order under Perl hash seeds 0, 1 and 2. I
reproduced this, then repeated the exact inputs with 20 different
full-width seeds and `PERL_PERTURB_KEYS=0`. Unsorted key selection in
`collate` produced two orders, matching Rust ten times. Iterating over
the database hash in an outer `join --accumulate-right` produced five
orders, matching Rust four times. Every result had the same records
including duplicates. The ledger treats these as intended differences.

Of 76 open rows, 63 differ in diagnostic wording. The others concern
two missing warnings, invalid options, source line numbers, shell-stage
display and writing high bytes to a text handle without `binmode`.
The review included a three-row SQLite write and read. Fifty probes
produced no output or files from either CLI, including invalid snippets.
The reviewer did not test database servers, large inputs or other
platforms. Automatic detection of byte-oriented Perl code still depends
on the source text and cannot resolve arbitrary runtime dispatch.

### Twenty-second independent review

The reviewer tested
[e393de4](https://github.com/benbernard/RecordStream/tree/e393de4b7b0d1721db83fcbbe4676f4ea7753017)
(SHA-256 `2cb92cf2c2ccf0b0214c1b36f1e861e4b42e6481403ead8dbb4caaa8a51b36cb`).
The 438 initial probes and 41 follow-ups used seed 460996990 and offsets
one through four. The reviewer saw 88 discrepancies beyond diagnostics
and 115 in diagnostic wording alone. TypeScript differed from Perl on
441 cases. Fresh inputs for the preceding high and medium findings
passed. This round found **two medium issues** across five probes,
15 low-severity cases and 68 intended differences. It found no high
issue.

| Finding | Reproduction | Change |
|---|---|---|
| Byte-oriented calls failed on non-ASCII strings or read the wrong bytes. | `JSON::PP->new->utf8->decode`, HTTP message bodies and `vec` | Supply UTF-8 bytes for HTTP and vector operations. Encode character operands of UTF-8 JSON decoders without changing the text passed to encoders. |
| Field factories rejected valid Perl programs. | `for_field(qr/^t/, <<$f eq "tx" ? sum($f) : max($f)>>)` | Run the factory once per matched field or pair in a persistent interpreter and retain the resulting aggregate for that group. |

Replay on [3d49b0c](https://github.com/benbernard/RecordStream/tree/3d49b0c29bfe6b8631efe37e9bdd382b00b28612)
matched two of the five medium cases byte for byte. A composite probe
matched stdout and all seven statuses, including two rejected operations
with different diagnostics. The other two cases now preserve Unicode
where Perl emitted malformed or double-encoded text. The checks include
five nested JSON round trips and eight operations on four records each,
including byte counts and equality after decoding. The worker still
relies on recognizing byte-oriented APIs in source text.

The replay also covered file arguments immediately after a shell filter,
strict Apache requests ending in `HTTP/2` and the rejection of an
unterminated inline grouping expression. A double-quoted field template
now interpolates at setup and a single-quoted template defers evaluation.
All six previously failing standalone cases for field and fold templates
passed.

I replayed three order-sensitive cases with 20 full-width Perl hash
seeds each. The outer join produced 14 orders of the same records.
Tied modes produced six outputs, two of the 20 matching Rust. The table
had two column orders and also differed in padding for two Japanese
characters. Rust uses their display width and Perl counts encoded bytes.
With four ASCII letters in their place, the table matched on the second
seed.

Of 122 open rows, 117 differ only in diagnostic text, location or
repetition. The others involve a generated source line number, an
uninitialized-key warning, two invalid command combinations and a
pipe-like filename. The native CLI treats that filename literally
because executing a command from a file argument is unsafe.

The reviewer included SQLite reads and writes. Seventy-three probes
produced no output or files in either implementation. One unbounded
input timed out on all three and provides no evidence about early exit.
The reviewer reran a set with the required environment and discarded
the first attempt. This round did not cover remote services, large
inputs, performance or other platforms.

### Twenty-third independent review

A fresh reviewer tested
[3d49b0c](https://github.com/benbernard/RecordStream/tree/3d49b0c29bfe6b8631efe37e9bdd382b00b28612)
(SHA-256 `ad763fa71cdecda6ff5c42f54d87f0c293378897bc6248af0a85b5a26e32f059`)
with 400 initial probes and 78 follow-ups, seed 403553814. Of 129
differences from Perl, 57 affected output, status or files. The other
72 affected stderr only, including 71 wording differences. TypeScript
differed from Perl on 428 cases. The review found **three medium issues**
in 16 probes, 15 low-severity cases and 27 intended differences. It
found no high issue.

| Finding | Cases | Change |
|---|---:|---|
| A field aggregate returning a whole record could add synthetic keys or overwrite a real `__field1` value. | 6 | Pass the field names separately. Read the selected values from the original row and return the original keys unmodified. |
| Unicode stopped incremental, prefix and indirect calls to UTF-8 JSON decoders. | 7 | Check the JSON object's UTF-8 flag at the decoder boundary, including method references. Keep character encoders and buffered reads separate. |
| Field factories treated `snip` as a Perl function in the wrong package. | 3 | Resolve explicit snippet arguments before running map/reduce, inject and result transformations. |

Replay on [d14984a](https://github.com/benbernard/RecordStream/tree/d14984a5b4173aa3c9166504c470d53b779378a5)
matched 15 of the 16 medium cases on every compared dimension.
The remaining dynamic decoder returned all three records with the
decoded value equal to the original string. Perl emitted one invalid
Latin-1 byte and double-encoded another string. The tests cover keys
named `__field1` and `__field2`, a field pair, a conditional factory and
a closure using the selected name. They check prefix byte counts and
reading a document supplied in two pieces.

In 70 of the 76 open rows, only diagnostic text differed. For example,
`fromapache --verbose` now identifies both rejected requests and omits
the Perl source location. Two invalid nested snippets timed out in
Perl and were rejected by Rust. Four further differences concern
`chain --show-chain` with a shell stage, a missing warning about a
hexadecimal escape in a CSV header, an unknown option and
`collate --incremental` with a field factory. In the last case Perl
fails after one result and Rust continues to emit cumulative results.
The ledger records that status and output difference as an open bug.

The reviewer also exercised the SQLite write and read path and
`multiplex` without `--`. The documented form with `--` failed in both
implementations on the supplied inputs. Twelve generated parser and
snippet cases produced no output or files in either implementation.
The review excluded other platforms, performance, large inputs and
remote databases.

### Twenty-fourth independent review

The next reviewer tested
[d14984a](https://github.com/benbernard/RecordStream/tree/d14984a5b4173aa3c9166504c470d53b779378a5)
(SHA-256 `8e9b3e82648b88c92bff92293dd22ccd1353418f2475deaebe20bf5a5b57a848`).
The reviewer ran 442 initial cases and 36 follow-ups using seed
10488365795239. Of the 162 differences from Perl, 94 affected output,
status or files, and 68 affected stderr only. TypeScript differed from
Perl in 430 cases. The three preceding medium findings did not recur.
This round found **one high and one medium issue**, plus four rejected
forms of the high issue rated medium. It also identified 20 low-severity
cases and 57 intentional or unstable differences.

| Severity | Cases | Finding and change |
|---|---:|---|
| High | 8 | `val(sub {...})` lost captured variables. Multiplying a field by a captured 3 could sum to zero instead of 33. Keep the callback and its lexical environment alive in the interpreter that created it. |
| Medium | 4 | Named functions, stored valuations, `do` blocks and deaggregation could reject valid callbacks. Use the same callback mechanism for these forms. |
| Medium | 5 | An explicit UTF-8 encode/decode round trip could turn Zoë into ZoÃ«. Preserve text corresponding to the original input bytes even if Perl changes the scalar's UTF-8 flag. Clear the mapping between records. |

On [0836eab](https://github.com/benbernard/RecordStream/tree/0836eab6960fe8d4b1573ac635e40b594463c763)
the 17 high and medium examples matched Perl on replay. Two additional
constant container cases matched as well. A bare valuation is rejected
before an internal callback identifier can appear in output. An array
projection such as `[ct(),sum("t")]->[1]` still selects an aggregator.

The remaining open cases include differences in diagnostics, malformed
snippets, and unknown options. Two nested `<<...>>` inputs timed out in
Perl and failed immediately in Rust. With `--incremental` and `for_field`,
Perl stopped after the first output while Rust continued. A
`chain --show-chain` description failed to parse in Perl. One list-context
`JSON::PP` incremental parse returned one item in Perl and three in Rust.
The ledger keeps these differences open even when Rust returned more
data or avoided a timeout.

One malformed input probe attempted to replace a SQLite table with
`todb --drop`. Rust rejected the input with status 2 and retained both
original rows. The reviewer did not settle an outer join ordering
question because neither process printed a record for that input. This
round did not exercise database servers, rendered graphs, spreadsheets
or large files.

A separate repeat of case `23/f/22` varied the Perl hash seed from 0
through 17. The three input records each won `max(rec())` at least once
because Perl compares reference addresses. Both field aggregates always
chose the same row. In five of 18 runs on `0836eab`, Rust chose different
rows for those fields. This was a separate bug from the synthetic keys.
[5b98c7a](https://github.com/benbernard/RecordStream/tree/5b98c7a8204d787f101abfdc750af20ec0595ddb)
orders whole-record references by arrival. All 18 repeats now return the
same intact last row for both fields. The choice of row can still differ
from Perl. The unit test also checks that `min(rec())` selects the first row.

### Twenty-fifth independent review

A fresh reviewer tested
[5b98c7a](https://github.com/benbernard/RecordStream/tree/5b98c7a8204d787f101abfdc750af20ec0595ddb)
(SHA-256 `974f3e86e3240f28388ee888417d680a639c63e571b1c451eaf45b34d9557ade`).
The reviewer ran 398 initial probes and 80 follow-ups using seed
64391855968524. They observed 156 differences between Perl and Rust.
Of these, 89 affected output, status or files and 67 affected stderr
alone. TypeScript differed from Perl 437 times. The previous round's
failing examples passed on fresh inputs, but related forms exposed
**one high and three medium issues**.

| Severity | Cases | Finding and change |
|---|---:|---|
| High | 13 | `<<m\|...>>` could lose the variable `m` inside a fold, subset, or field factory. A sum of 50 silently became zero. Bind the requested variables when initializing those operations and pass setup through to nested inputs. |
| Medium | 1 | `decollate` rejected a split expression with a captured variable. Bind its input like a domain grouping key. |
| Medium | 4 | Concatenation used the source text of `type_scalar("-")` as its delimiter. Percentile arguments also ignored the wrapper. Unwrap scalar parameters before interpreting them. |
| Medium | 10 | Splitting, joining or editing encoded text before decoding it could turn Zoë into ZoÃ«. In byte-oriented encode/decode operations, use the scalar's low bytes when they form valid UTF-8. |
| Medium | 3 | `--dlclumper` accepted `window(2)` but rejected `window(1+1)`, quoted sizes and setup variables. Evaluate the clumper expression at setup. |

On [3ded2e2](https://github.com/benbernard/RecordStream/tree/3ded2e29fce40327cde5d95cb922ac8defb1e3ef)
all 31 high and medium cases matched Perl on replay. So did two additional
cases involving a quoted transform inside a factory and the numeric type
of a selected field. A fold now preserves the floating-point type of an
integral quotient when the selected encoder distinguishes it. A database
alias had also masked a delimiter named `$d` in field factories.

Of 85 open rows, 75 differ only in diagnostic text. Nine of those now
reject bare `y` as Perl does. The other ten involve the order of groups
selected by a regular expression, an invalid option, two bad callbacks,
two empty key specifications, a byte substring that splits a character
and two nested snippets that timed out in Perl. The two group-order
cases remain open because testing two hash seeds did not prove the
order unstable.

The malformed input checks confirmed status 2. A streaming filter can
already have written a prefix, and a JSON array can lack its closing
bracket. A failed sort wrote no rows. Check pipeline statuses before
using the output. The reviewer exercised SQLite but all four multiplex
attempts failed in both engines. They did not test remote services,
large inputs, performance or other operating systems.

### Twenty-sixth independent review

The reviewer tested
[3ded2e2](https://github.com/benbernard/RecordStream/tree/3ded2e29fce40327cde5d95cb922ac8defb1e3ef)
(SHA-256 `79938737aed325a9d319d738b5c28a3b9cde7bd7ea3def3e1d17c0ebada2eec7`)
using seed 194727659231148. In 395 initial comparisons and 80 follow-ups,
72 Perl versus Rust differences affected output, status or files and
82 affected only diagnostics. TypeScript differed from Perl in 429 cases.
The reviewer identified **two high and three medium issues**.

| Severity | Cases | Finding and change |
|---|---:|---|
| High | 11 | A captured `our` or `local` variable could disappear and change a result without a diagnostic. Retain the binding when the setup block ends. |
| High | 11 | Doubled backslashes in a nested snippet could change a regular expression or delimiter. Decode the single-quoted constructor argument once when reading the domain expression. |
| Medium | 3 | Captured `$a` or `$b` conflicted with aggregate operands. Respect the operands supplied to each callback. |
| Medium | 2 | A computed percentile list with a deferred input could expose literal source as a key. Evaluate the list at setup and stringify numeric keys as Perl scalars. |
| Medium | 8 | Valid setup expressions could fail with status 1. These include an aggregate constructed by a subroutine, a variable field with a typed separator, and `window(sqrt(4))`. |

On [adf76ea](https://github.com/benbernard/RecordStream/tree/adf76ea0495a461dc65c197178a3a2d51dff9674)
all 35 high and medium cases matched Perl on replay. An additional
case involving a package-qualified variable now also matches.

The 89 open rows include 78 that differ only in diagnostic text and two
CSV cases missing a hexadecimal-escape warning. The other rows involve
invalid options or domain expressions, a non-numeric window size and a
file with invalid script bytes. The script is rejected as invalid usage
with status 1. Invalid record bytes stop input with status 2. A redirect
from a failed sort created an empty file. `todb` aborted creation of a new
SQLite table when it encountered malformed input.

The reviewer verified a SQLite write and two reads. Three multiplex
examples passed. In one, input groups `a, b, a` received line numbers
`1, 1, 2`. All 22 seeded collate cases matched on stdout and status.
Of 104 Perl snippet probes, only a reference address differed. The
review did not cover remote services, large files or other platforms.

### Twenty-seventh independent review

A new reviewer compared
[adf76ea](https://github.com/benbernard/RecordStream/tree/adf76ea0495a461dc65c197178a3a2d51dff9674)
(SHA-256 `b65e0102153c3f2ec5b26813f34353279e408c7c1f75f0780609ddcde248d652`)
with both CLIs, using seed 289934639. Across 400 initial cases and 79
follow-ups, 90 Perl versus Rust comparisons differed on output, exit
status or files and 75 on diagnostics alone. TypeScript differed in 441
cases. **One high and four medium issues** remained in the domain
language. The counts below refer to comparisons, some of which ran
several commands.

| Severity | Cases | Finding and change |
|---|---:|---|
| High | 16 | Captured names could collide with interpreter variables or fold operands. For example, `my $code=4; sum(<<code\|{{tb}}*$code>>)` returned 0 for inputs 3, 9, 1. Compile outside the worker's lexical scope and bind only the operands available in each phase. The sum is now 52. |
| Medium | 5 | A setup variable unused by a fold could cause rejection. Run setup independently of the choice of native or interpreted operands. |
| Medium | 6 | A loop, conditional or `BEGIN` block could hide a captured variable. Retain the Perl closure built in that scope. |
| Medium | 8 | Some nested `for_field` transformations returned the snippet text. Evaluate the quoting layer before compiling the inner expression. |
| Medium | 2 | A captured split delimiter was used literally as a variable name. Evaluate the delimiter and the deferred input in one scope. |

The first replay on [341fc73](https://github.com/benbernard/RecordStream/tree/341fc7373d4419bfed7bce853db9560fd43888d6)
matched on all 37 high and medium cases. I then tried 28 additional
combinations of computed expressions, variable scopes and quoting.
Eleven differed from Perl. In one, a callback saw an uncaptured lexical.
In another, a loop variable named `$a` was hidden by a fold operand
during the map phase. The computed plan now retains only the named
references and passes operands only when supplied by the caller.
All 28 are included in the differential suite. On
[ca0592c](https://github.com/benbernard/RecordStream/tree/ca0592c9b077a3667d32ab5bc50486f7ee44e221)
all 28 matched across four Perl encoder configurations. All 37 high and
medium comparisons also matched on replay.

Fifteen follow-ups redirected trace output into the result stream. They
are recorded as harness artifacts. The reviewer repeated the probes with
separate diagnostics and also corrected the shell quoting for three setup
forms. A partial stream set was discarded and rerun in full. Sixty-three
comparisons had no output or only usage text on both sides. The review
included a successful SQLite write and two reads, and a multiplex test
with groups `e, w, e, w` and line numbers `1, 1, 2, 2`. It did not test
remote databases, feeds, packet capture, rendering or other platforms.

Of the 81 open comparisons, 76 differ only in diagnostic text.
Two invalid expressions fail with different exit codes, and Perl timed out
on two probes with nested angle delimiters. A filename beginning with a
pipe is treated as a literal path. Perl can execute it through a shell.
That incompatibility remains open. During malformed UTF-8 tests, streaming
commands could emit a valid prefix before status 2. A new SQLite table was
absent after rollback. Invalid argument bytes produced usage status 1.
A computed floating value such as `2**60` now keeps its floating type
across the interpreter connection, including when used by `concat` or
`array`.

### Twenty-eighth independent review

A fresh black-box review compared
[ca0592c](https://github.com/benbernard/RecordStream/tree/ca0592c9b077a3667d32ab5bc50486f7ee44e221)
(SHA-256 `56807c33d15aa514867fed94b251b40d49cdeac2b6bad2fd2d64e34eace41fd1`)
with both CLIs. Seed 237397180814903 produced 391 initial comparisons
and 70 follow-ups. Some follow-ups ran up to 20 commands. Of the 461,
98 differed from Perl in output, status or generated files and another
102 in stderr alone. TypeScript differed from Perl on 421 comparisons
plus six involving only stderr.

The reviewer found **two high and four medium issues**. The table assigns
each affected comparison to one finding even when it exercised several.

| Severity | Cases | Finding and change |
|---|---:|---|
| High | 7 | An inject fold over no rows could return null. Initialize the accumulator once, including an empty subset that is finalized before the first match. |
| High | 7 | A comment, pragma or other initial statement could leave a variable undefined. Preserve the named references when Perl evaluates the setup program. |
| Medium | 6 | A stored or returned transform, subset or field factory could fail to parse. Bind the callbacks throughout the returned tree. |
| Medium | 11 | Selecting an aggregate or grouping key with a conditional, list or return could fail. Evaluate the selection before reading rows. |
| Medium | 8 | Comments, labels and braces inside quoted expressions could disrupt parsing. Let Perl handle computed setup expressions. |
| Medium | 7 | Strict CSV could lose the last quoted record when the file had no final newline. The stateful parser now handles the last physical line. |

On [0c4b62c](https://github.com/benbernard/RecordStream/tree/0c4b62cb58305f7bf49baac9e4d2b3675f14a74e),
all 46 high and medium comparisons matched Perl on output bytes, exit
status, generated files and the presence of diagnostics. Within those
46, nine still differ in diagnostic text. The comparison includes
multi-command shell probes with invalid subcommands. The targeted
suite passed 1,580 comparisons across four Perl encoder configurations.

Additional tests cover a group with no matches followed by a matching
row, a wrapped grouping key, missing aggregate operands and a boolean
pivot label after a nonzero label. The CSV checks cover strict and loose
parsing, doubled quotes, embedded newlines and different Perl parsers.
In loose mode the bundled pure Perl parser can treat the opening quote
as ordinary data and split a multiline field into separate rows.

Of 122 open comparisons, 115 differ only in diagnostic text. Two invalid
hash expressions fail with different exit codes. For four expressions
with ambiguous angle delimiters Perl timed out. Native rejected three
and evaluated one as a shift. One of those four originally timed out on
all three engines and became a difference during replay, bringing the
ledger to 201 entries. Finally, Perl treats `todb --bogus` as a missing
input file and creates an empty database. Native rejects the option.

The reviewer saw three different answers to an unseeded mode tie.
Address-dependent output, Unicode handling and table width are classified
separately from bugs. On malformed UTF-8 the producer exited with status
2. Some commands had already written a prefix, including the opening of
a JSON array. SQLite rolled back and left an empty file. A downstream
command can still exit successfully, so check the producer's status.

Two differences came from shell quoting and a trace redirected into an
output file. The reviewer repeated the quoting probe. Nine probes for a
split used the wrong command or option and tested only error handling.
Corrected probes covered the valid invocation. SQLite and a three-record
multiplex pipeline were exercised. The review excluded database servers,
feeds, packet capture, process listing, rendered graphs and other platforms.

### Twenty-ninth independent review

A new black-box review tested
[0c4b62c](https://github.com/benbernard/RecordStream/tree/0c4b62cb58305f7bf49baac9e4d2b3675f14a74e)
(SHA-256 `d239fa0026f0b7bb86bd5eadc59422c97cbe3625fefca6e6da488211e1428ad7`)
against Perl and TypeScript. The reviewer saw the subjects of five
commits but read no implementation or patches. Seed 529556176 produced
395 initial comparisons and 61 follow-ups. Of 456 comparisons, 92 differed
from Perl in output, status or generated files and 112 only in diagnostics.
TypeScript differed from Perl in 401. Some comparisons ran up to 38 commands.

The reviewer found **no high and four medium issues**. The two high
fixes from review 28 held up on fresh inputs. Two of the four medium
findings extended defects from that review.

| Cases | Finding | Change |
|---:|---|---|
| 15 | Aliases such as `_sum` failed after a statement or inside a callback. | Install the same aliases when Perl evaluates the surrounding program and when it invokes a captured callback. |
| 7 | A final comment, a quote inside a comment or an end marker could invalidate a program. | Ignore keys inside comments and terminate setup at a Perl end marker. |
| 3 | Selecting an inject or map-reduce fold with a list, conditional block, `//` or `\|\|` could fail. | Evaluate control flow with Perl and bind the callbacks from the resulting plan. |
| 1 | A script hit both the comment and fold bugs. | Check both expressions in the same replay. |
| 8 | XML mixed with CDATA could appear under `value` in place of `content`. Entity references could lose surrounding spaces and newlines. | Keep plain text and adjacent references together and distinguish them from separate CDATA nodes. |

On [bfaf314](https://github.com/benbernard/RecordStream/tree/bfaf3142467a8d694b3712206b9c6da3d2301e31),
all four medium issues were corrected in the 34 affected comparisons.
Nineteen matched exactly, six differed only in diagnostic text and nine
still showed the expected differences. Three selected a different winner
of a five-way mode tie. Five emitted UTF-8 and one printed different
reference addresses. The replay wrapper uses a separate directory per
build and checks its executable path. An intermediate replay that had
reused an old wrapper was discarded. Across four Perl configurations,
all 1,774 targeted comparisons passed.

Other changes cover a late invalid sort key, a pretty-printer error
after a partial row, option ordering in `fromjsonarray`, fractional
variance and callbacks that never run. A sort with a potentially invalid
nested tie-breaker stages its output, spilling beyond 1 MiB. A failed
legacy `fromdb` with a late table option again leaves the empty SQLite
file. The file shorthand still opens read-only. The `todb --bogus`
probe from review 28 now matches apart from diagnostic text. The CSV
suite now uses
the selected Perl backend for loose multiline input, including the two
rows returned by Text::CSV_PP.

The ledger classifies 23 of the 204 differences as fixed, 55 as
intended and 126 as open. Of those open cases, 122 differ only in
diagnostic text. Two scripts include an invalid CSV file where Perl
exited with 25 and native with 255. Two nested snippet probes timed out
in Perl but terminated in native. The reference provided no answer for
those probes. Both timeouts count as open.

Malformed UTF-8 stops processing with status 2, including in a snippet
file. Previously emitted rows can survive and a JSON array can remain
unclosed. SQLite rolled back, while a downstream pipeline stage counted
only the valid prefix. In a separate probe the shell fork duplicated
Perl's chain description. Native prints it once.

The reviewer exercised 11 valid multiplex forms, a SQLite write and
read, file and pipe input, a 3 MB field and a 1,500-record pipeline.
Two invalid snippets and two commands with incorrect arguments covered
only error handling. Perl's in-process chain can recurse when a record
is passed directly to `fromcsv`. Native reports an error on this input.
Use `fromcsv` at the start of a pipeline or after a shell pipe.

### Thirtieth independent review

A fresh reviewer compared the executable built from
[bfaf314](https://github.com/benbernard/RecordStream/tree/bfaf3142467a8d694b3712206b9c6da3d2301e31)
(SHA-256 `0b5c5189069709f43349df419e43bdfc349d8310f20d531588e3cd02ee5fd68b`)
with Perl and TypeScript. The reviewer saw five commit subjects but read
no patches. With seed 7304411, the first 472 probes and 72 subsequent
comparisons produced 99 differences in output, exit status or files and
66 more in diagnostics alone. TypeScript differed from Perl on 484 plus
four with different diagnostics only.

The reviewer found **one high and three medium issues**.

| Severity | Cases | Finding and change |
|---|---:|---|
| High | 8 | `fromapache` silently lost common-format lines with extra fields. Accept the common prefix, respect explicit format selection, and stop at the first user-agent quote in fast mode. |
| Medium | 11 | A record passed to another snippet could lose its methods. Carry the class separately from JSON fields across the interpreter boundary, including records nested in a fold accumulator. Ordinary hash fields remain plain hashes. |
| Medium | 7 | A commented-out `<<...>>` could become executable Perl. Keep the inline substitution on one line so a comment stays a comment. |
| Medium | 4 | A fold or field factory after `&&` could fail at setup. Distinguish literal registry calls from computed expressions before deciding which callbacks to bind. |

On [b86da9a](https://github.com/benbernard/RecordStream/tree/b86da9a64cf5b72133c142e78cee024bdfca2a76),
all 30 high and medium comparisons matched Perl on output, status,
files and diagnostics. The focused regression run passed 1,878
comparisons across four Perl configurations. The upstream Perl replay
passed all 455 cases.

Of 165 differences, 30 matched exactly on replay, 63 were intended
and 72 remained open. Sixty-five open cases involve diagnostic
text alone. Five report the same numeric value with different spelling,
such as `2.0` instead of `2`. In another case Perl expands `<<x>>`
inside a quoted string into a snippet constructor and native retains the
literal. In a pipeline ending in `head -1`, both printed the same row.
The intermediate producer statuses were 141 with Perl and 0 with native.
Pipe timing can affect these statuses, so this remains open.

The intended exceptions cover Unicode and process-specific addresses.
In particular, CSV fields containing UTF-8 bytes are quoted even when
Perl emits the Latin-1 equivalent without quotes.

The review included a 4,000-row pipeline, filenames containing spaces
and punctuation, five valid multiplex examples and a SQLite round trip.
Malformed UTF-8 stopped processing with status 2. Streaming commands
could have written earlier records. Grouped or sorted output could still
be buffered. A JSON array could be left open. Several invalid programs
only tested rejection. The reviewer did not exercise live databases,
feeds, packet capture, process listings, graphs or performance.

### Thirty-first independent review

The reviewer ran 382 initial comparisons and 97 follow-ups against
[b86da9a](https://github.com/benbernard/RecordStream/tree/b86da9a64cf5b72133c142e78cee024bdfca2a76)
(SHA-256 `1fd586607b850f330012fd6fc4c27c05caee650372f21ae62bc26c7b3b065772`).
The seed was 3717081775. The reviewer saw recent commit subjects but read
no code or patches. The follow-up set exceeded the requested size by
17 cases. Eighty-five probes differed from Perl in output, status or
files and 98 more in diagnostics alone. TypeScript differed from Perl
in 424 probes plus 11 with different diagnostics only.

The review found **two medium issues and no high issues**.

| Cases | Finding | Change |
|---|---|---|
| 15 | The default Apache reader dropped requests without a protocol, rejected nonnumeric status or byte counts and lost pairs of bare or quoted fields. | Parse a common prefix with optional protocol and accept each extra token independently. Preserve the distinction between a missing field and an empty quoted field. |
| 3 | Nested whole records from `collate` lost their methods at the next `chain` stage. Calling `->get` terminated with status 255. | Carry the record type on internal frames. Ordinary input JSON cannot select this type. |

On [a5c0929](https://github.com/benbernard/RecordStream/tree/a5c0929369b5f4bf3634526b89fc04ca849a4c86)
all 18 affected comparisons matched Perl, including diagnostics. The
focused tests passed 1,962 comparisons across four decoder profiles
and all 455 upstream Perl cases. The replay also covered XML whitespace
around comments, processing instructions and CDATA, plus the side
effects of `has_key_spec`. The Perl helper creates a missing final key
with value `null`, even when used in a predicate. The native Perl
snippet interface now does the same.

Of 183 differences, 34 matched exactly on replay, 42 were intended
and 107 remain open. The intended cases include Unicode corrections,
hash order and process addresses. They also include preserving an
exception on the first row and keeping a chain description out of the
shell stage's input. In 95 open cases only the diagnostic text differs.
Six invalid programs fail differently. Three aggregate cases differ in
numeric spelling, including `-0` versus `-0.0`. In two cases, a chain
emits independent copies where Perl shares mutable records. For example,
after `push_output($r,$r)` and an increment, an initial 3 becomes 4 then
5 in Perl and 4 then 4 in native. One chain fails when a Perl regular
expression or scalar reference must cross a stage boundary.

The review included a 20,000-row pipeline, filenames with spaces and
punctuation, seven valid multiplex forms and five valid SQLite commands.
Some invalid programs tested diagnostics alone. This round did not
exercise remote databases, packet capture, feeds or other platforms.

### Thirty-second independent review

A fresh reviewer tested
[a5c0929](https://github.com/benbernard/RecordStream/tree/a5c0929369b5f4bf3634526b89fc04ca849a4c86)
(SHA-256 `771c596205061a84c451d9c33937a105408686e12c88888acd8c398f4aa934da`)
against Perl and TypeScript with seed 90417326. The reviewer saw recent
commit subjects and read the previous report, but no implementation or
patches. There were 370 initial comparisons and 79 follow-ups. In 92,
native differed from Perl in output, status or files. Another 73 differed
in diagnostics alone. TypeScript differed in 396 plus seven with only a
diagnostic difference.

The review found **three medium issues and no high issues**.

| Cases | Finding | Change |
|---|---|---|
| 9 | Strict Apache input lost records or their duration. | Tokenize quoting and brackets before checking the requested layouts in order. Accept extra fields and bare tokens. A numeric duration belongs to the debug layout. |
| 8 | A package variable or subroutine in one Perl chain stage was invisible in the next. | Connected snippet stages share a Perl process, retaining separate packages for stage-local variables and line counters. A shell command still splits the chain. |
| 10 | Records from `stream2table`, snippet constructors and the `$B` and `$A` windows lost their methods. | Preserve the record class in pivot cells, window arguments and snippet results, including nested arrays. |

On [c9e87f5](https://github.com/benbernard/RecordStream/tree/c9e87f50e56733a09671c57c51e566d9b8b88aea)
all 27 medium comparisons matched Perl on output, files, diagnostics
and exit status. The earlier follow-up had still rejected a sort key
inside a pivot cell. Sort now traverses nested records and retains type
information while merging runs. The focused run passed 2,032 comparisons
across four decoder configurations and all 455 upstream Perl cases.

On replay, 30 of 165 differences matched exactly. Another 54 are
intended and 81 remain open. The intended cases include preserving
the error from a failed `eval` even when the reference panics. Sharing
the interpreter also fixed the environment, default variable and random
seed probes. Sixty-seven open cases differ in diagnostics alone and
six involve invalid programs. In six more, updates through a shared
reference are visible in Perl and affect only one copy in native.
An object blessed into another class loses its class, and a percentile
is printed as `5.0` instead of `5`.

One address difference affected which field was updated. With input
`[1]`, both CLIs create a synthetic `ARRAY(0x...)` key. The fuzzy
selector `{{b}}` selects that key if the address contains a b and
creates a separate field otherwise. Nine repetitions on each CLI
showed both outcomes, always consistent with the address.

The reviewer also tested 6,000-row streams, SQLite files and invalid
UTF-8. A malformed byte stops the reading stage with status 2. A later
stage can return success on the valid prefix, so check pipeline statuses.
Some malformed commands exercised only diagnostics. One invalid argument was rejected by the test wrapper before reaching a CLI. External database
servers, packet capture, feeds and other platforms were outside this round.

### Thirty-third independent review

A fresh reviewer compared [c9e87f5](https://github.com/benbernard/RecordStream/tree/c9e87f50e56733a09671c57c51e566d9b8b88aea)
(SHA-256 `6f5a6f5bdb5344ae6c72cbde329e655fa8117c49c0a03a7c66dea74d9f5c9e73`)
with Perl and TypeScript using seed 794595927. The reviewer saw the prior
report, five recent commit subjects and the start of the Perl packaging
header. The tests treated all three programs as black boxes. There were
378 initial comparisons and 101 follow-ups, 21 above the requested follow-up
limit. Of those 479 cases, 88 differed from Perl on output, files or exit
status and 83 more differed only on stderr. TypeScript differed in 438
cases plus six with stderr differences only.

The reviewer reported **three medium issues and no high issues**. The
earlier failures with strict Apache lines and nested record methods did
not recur. The new issues involved distinct behavior in these same areas.

| Cases | Finding | Change |
|---|---|---|
| 22 | Passing a Perl regex to a later filter could let every record through. Other objects became null or caused an error. | Keep Perl values in the interpreter. Native operators carry a private handle, including inside arrays and through sort or collate. |
| 8 | A package variable could disappear when entering or leaving a grouped operation. | Share the interpreter with collate, multiplex, join and substream. Each multiplex group has a separate snippet package. |
| 1 | Strict Apache rejected a custom layout. | Read the separator and field list, then run the supplied checker on candidate rows. Try later layouts when the checker rejects a row. |

On [aedd513](https://github.com/benbernard/RecordStream/tree/aedd51342d3aad01923900135ecdcb4f2ce9e717)
all 31 medium comparisons matched Perl on output, files, diagnostics
and status. The original regex example now selects only the row
containing `bb`. The focused suite passed 2,078 comparisons across
four Perl JSON configurations. The original Perl suite passed all
455 cases.

Of 171 differences on the reviewed binary, 31 matched on replay,
40 are intended differences and 100 remain open. The intended cases
involve Unicode, process addresses, hash order including tied modes,
and a race with the pipe closing after `head`. Among the open cases, 79
concern diagnostic text and two concern missing warnings. Six others
involve invalid programs or options. Six show copies of mutable
references and two add a null key after `annotate`. Two percentiles
print `79.0` instead of `79`. The other three involve `$@` after a failed
`eval`, an array index on a root hash in `sort` and an unquoted field
named `s` that Perl reads as a substitution in a deaggregator.

The malformed UTF-8 probes included file lists, joins and pipelines. The
reader stops with status 2. Streaming commands can already have written
earlier records. An ordinary shell pipeline can report success from its
last stage even if the reader failed. The reviewer also exercised SQLite
and 4,000-row pipelines. Some invalid commands tested only diagnostics.
Server databases, packet capture, live feeds, graphics, performance and
other platforms were outside this review.

### Thirty-fourth independent review

A new reviewer tested [aedd513](https://github.com/benbernard/RecordStream/tree/aedd51342d3aad01923900135ecdcb4f2ce9e717)
(SHA-256 `c04b3ef234451b292ecfeb7f381edb5c1a8a67da6bf31464e6e8b6e313c498c2`)
with seed 844139569. The reviewer saw the previous report and five
commit subjects and did not read patches or implementation code.
There were 400 initial comparisons and 78 follow-ups against Perl and
TypeScript. Native differed in 132 cases on output, files or status and
84 more on stderr alone. TypeScript differed in 423 cases plus ten
with only stderr differences.

The reviewer found **three medium issues, no high issues and eight low
issues**. Package variables survived all valid probes. The regex filter
from the preceding review worked, but other commands could still use
the wrong value.

| Cases | Issue | Change |
|---|---|---|
| 23 | A native operator could display a reference handle, order objects by their addresses or sum those addresses. | Ask the interpreter that owns the operand for the required numeric, text, boolean or JSON conversion. Use Perl arithmetic for overloaded sums, means and differences. |
| 9 | Even an ordinary comparison could ignore overloading. A filter comparing two times alternately selected every row or none. | When the segment already has a Perl interpreter, compile later default Perl expressions in it at setup. Explicit fast expressions still use Rust. |
| 5 | Custom field lists for the fast Apache reader and regex separators for the strict reader were rejected. | Parse ordered lists of trailing fields in fast mode and accept regex separators in strict mode. |

On [0cfb7eb](https://github.com/benbernard/RecordStream/tree/0cfb7eb88e7ae15970e23ab9a59ff8e961383f81),
36 of 37 medium comparisons matched exactly. In the last case, `f/25`,
the original native result contained a handle. The new result chose
`8` and Perl chose `0`. All five input values occurred once. Twelve
Perl reruns with varied hash seeds returned all five winners, including
`8`. The count of distinct values was five throughout.

In `f/8`, a filter compared two `Time::Piece` values. The reviewer saw
14 empty results and 11 unfiltered results in 25 trials. Twenty-five
repetitions with the corrected build all matched Perl, selecting
`kiwi`, `mango` and `fig`. An isolated installation initially encoded
a negative `Math::BigInt` as null even with the Cpanel profile. The
worker now tests the type returned by `bstr` to match that codec without
requiring an optional XS module. The focused suite passed 2,162 comparisons
across four Perl JSON configurations and 455 upstream Perl cases.

Of 216 differences on the reviewed binary, 51 matched on replay, 53
are intended and 112 remain open. The fixes include empty matches
in Apache separators that had caused a panic, dual numeric and string
values and shared or cyclic references in linked Perl stages. Among
the open cases, 83 differ only in diagnostic text and 26 involve errors
or invalid arguments. The remaining three involve a file name with
invalid UTF-8, a closed pipe and `percmap` printing `1000000.0` where
Perl prints `1000000`.

This review included 2,500-row pipelines and SQLite. Some malformed
commands tested only diagnostics. External database servers, packet
capture, live feeds, graphics, benchmarks and other platforms were
outside this round.

### Thirty-fifth independent review

A fresh reviewer tested [0cfb7eb](https://github.com/benbernard/RecordStream/tree/0cfb7eb88e7ae15970e23ab9a59ff8e961383f81)
(SHA-256 `c279ad8b98049c9a20f3f0b281fb0110711b72c198022ecff5ab0f3df833a9be`)
with seed 787658568. The reviewer saw the preceding report and five
commit subjects, without inspecting code or patches. They ran 400 initial
cases and 80 follow-ups, one more than the requested upper bound. Native
differed from Perl in 109 cases on output, files or status and in 72
more on stderr alone. TypeScript differed in 448 including diagnostics.
No probe timed out. The reviewer confirmed that the three medium issues
from round 34 were fixed in the forms they tried.

There were **two medium issues, no high issues and ten low issues**.
Both medium findings lost data silently.

| Cases | Issue | Change |
|---|---|---|
| 19 | A chain or multiplex wrote `null` for objects such as `Time::Piece` that Perl would write as text. | Keep `TO_JSON` precedence and honor string overloading in the Cpanel profiles, including blessed scalar references. |
| 4 | `generate` attached a stale copy of the source to each output. | Use the record after running the snippet for the keychain. Keep the original for `--passthrough`. |

On [34f135c](https://github.com/benbernard/RecordStream/tree/34f135c1b00ba2cd1cc421be15b2eeb4237498cf),
all 23 medium cases matched exactly. The focused suite passed 2,204
comparisons across four decoder configurations and all 455 standalone
Perl cases. The fixes also covered
quoted Apache formats and separators with capture groups, arithmetic
on big integers in annotations and aggregate expressions, and repeated
plot columns. Both PNGs now match byte for byte. A missing value in one
plot still produces different warning text. A variance over dates now
fails with the same status 255 as Perl instead of giving zero.

Of 181 original differences, 30 matched on replay, 54 are intended
and 97 remain open. In 71 of the open cases only diagnostic wording
or repetition differs. The other 26 include six number spellings,
numeric ordering of the string `nan`, two exception-variable cases,
a bare `y` in the domain language, a missing GD label warning, a
broken pipe and 14 cases involving errors or command handling. One
of the latter is `chain --show-chain` with a shell stage. Perl passed
its buffered description into the pipeline and the downstream JSON
reader rejected it. The native command processed the input records.

The review included SQLite, GD graphs, malformed UTF-8 and pipelines of
1,800 records. Some probes compared syntax errors only. It did not cover
external database servers, packet capture, live feeds, rendered gnuplot
graphs, performance or other platforms.

### Thirty-sixth independent review

A fresh reviewer tested [34f135c](https://github.com/benbernard/RecordStream/tree/34f135c1b00ba2cd1cc421be15b2eeb4237498cf)
(SHA-256 `c720f63a9d2e1ee7c1c7679e065c9313a870706ccceaadf5da0d653349f4dfb8`)
with seed 515016011. They saw the preceding report and five commit
subjects without reading patches or implementation code. The 398 initial
cases and 80 follow-ups produced 85 native differences in output, files
or status and 86 more on stderr alone. TypeScript differed from Perl in
427 cases including diagnostics. The previous medium cases worked in
the forms retested, with a low-severity exception for objects defining
only boolean conversion.

The reviewer found **three medium issues, no high issues and seven
low issues**. All three medium problems gave incorrect output with
status zero.

| Cases | Issue | Change |
|---|---|---|
| 8 | `generate --filename-key` omitted the source name. | Annotate the generated records. With passthrough, make the annotation visible on the source before evaluating the snippet. |
| 7 | `totable` displayed a nested record such as `lastrec` as a memory address. | Encode nested records as JSON in both fixed-width and spreadsheet output. |
| 4 | Grouping by a nested record could silently merge groups and drop rows. | Preserve the identity of distinct record references in `collate`, `topn`, `multiplex` and pivot columns. |

On [aa6fd4d](https://github.com/benbernard/RecordStream/tree/aa6fd4d0f9312d6923e9ed824d90df74ab9524a5),
17 of 19 medium cases matched exactly. In `d/74`, the table matched
and warning text differed. In `j/5` only process-specific addresses in
the headings differed. Nine reruns per engine with varying hash settings
all had three distinct headings and identical tables after masking
addresses. The tests also cover boolean overloads, edits to a passed
record by a downstream transform, and an Apache layout colliding with a
common field name. Invalid UTF-8 in a generator's output now stops the
reader with status 2 and preserves the complete record prefix.
All 2,246 focused comparisons across four decoder configurations and
455 standalone checks passed.

The review included SQLite, multiplex, shell commands and 900-record
pipelines. No case timed out. Perl failed on 83 inputs, including some
mistaken probes. The attempted Apache separator retest used invalid
layouts, so it did not independently confirm that earlier change. The
review did not exercise external database servers, packet capture, live
feeds, rendered gnuplot graphs, performance or other platforms.

### Thirty-seventh independent review

A new reviewer tested [aa6fd4d](https://github.com/benbernard/RecordStream/tree/aa6fd4d0f9312d6923e9ed824d90df74ab9524a5)
(SHA-256 `7e1262519c98a9715b98db43ace7cc111ec097ebc77e03f9adf1511bcec40f15`)
with seed 278206300. The reviewer saw the previous report and the
subjects of five commits and used only black-box tests. All three
previous medium findings passed in the forms retested. In 383 initial
cases and 80 follow-ups, 130 cases differed in output, files or status.
Another 81 differed only on stderr. TypeScript differed from Perl in
420 cases including diagnostics.

There was **one high issue, one medium and eight low issues**. The
first two gave wrong results with a successful exit and no diagnostic.

* High, 17 cases. An `xform -B 1` running total of 1, 2, 3 and 4
  returned the input numbers. The snippet now sees the previous
  records including their edits and produces 1, 3, 6 and 10. Edits
  to an upcoming record through `$A` also reach the record when
  it becomes current. The interpreter keeps the window per stage
  and passes the snippet shallow copies of the window arrays.
* Medium, 19 cases. Shallow copies of nested keys after a join,
  deaggregation, annotation or cube could split a single group.
  Internal frames now preserve identities across copies. A
  database hash used for two matches counts as one key even
  when a separate hash has identical contents. Two selectors
  returning the same source record share that identity too.

On [8376d97](https://github.com/benbernard/RecordStream/tree/8376d97e3a96879f0a5c5ab8cbdb17aad32f7d4c),
all 17 high and 18 medium probes matched exactly. In the remaining
medium case (`b/7`), matching the address-based column names by
their values showed two columns with identical cells. Nine runs of
each engine with varied hash settings agreed on that matrix and on
the three-column control (`a/33`). All 252 previously matching cases
still matched. The 2,338 focused comparisons across four decoders
and 455 standalone checks passed.

The three CSV error cases now identify the same file, line and
position as Perl. A compilation failure in a chained transform and an
unknown option parsed as a Perl predecrement expression both exit 1
with no usage text on stdout. The diagnostic locations differ.
Other changes cover a rejected grep after
`generate --passthrough`, a missing literal slash key and a first
lookup clearing a string exception. Native keeps an exception object
when the reference Perl build panics about a freed scalar. It treats
`h/u` and `h-u` as distinct paths even if a previous lookup used
one of them. Perl's compiled lookup cache joins components with
hyphens, so a previous `topn` can change how `flatten` writes a field.
A percentile can still print `1000.0` for Perl's `1000`. The documented
`decollate` regular-expression separator works here but the Perl
reference rejects that invocation. The ledger tracks this discrepancy
and remaining diagnostic differences as open bugs.

Sixteen probes contained malformed UTF-8. An error can leave earlier
rows on stdout, including an unfinished JSON array, or roll back an
SQLite transaction. In an external shell pipeline, check the status
of each process. A counting stage can succeed on the prefix after the
reader exits with status 2.

The reviewer confirmed a SQLite round trip, a working multiplex and
two 1,500-record pipelines. Perl failed on 67 cases, including invalid
test expressions. No case timed out. There were no live database server,
packet capture, system process, feed, gnuplot rendering, Woothee, performance
or cross-platform checks in this round.

### Thirty-eighth independent review

A fresh reviewer ran 468 differential probes against
[8376d97](https://github.com/benbernard/RecordStream/tree/8376d97e3a96879f0a5c5ab8cbdb17aad32f7d4c)
(SHA-256 `c168c259b0394a6d05472ac5372a37fb9be8adda5a98b4cd1aaf34a8b382eab2`,
seed 506011684). The reviewer saw five recent commit subjects and the
previous report. The review used black-box tests only. Both previous
major findings passed in the forms retested. There were **no high and
three medium findings**, plus six low findings. Of 382 initial and 86
follow-up probes, 114 differed on output, files or status. A further 65
differed only on stderr. The reviewer exceeded the requested follow-up
count by six, ran `git status` once, and included one unbounded input.
All three processes for that case timed out and were killed. It supplies
no evidence for early termination. Both implementations failed in 62
cases including malformed invocations.

The medium findings all produced incorrect data with status zero.

* A filename attached to an output record was missing from the same
  row in `$B` or a user variable. Filename annotation now updates the
  emitted object after the snippet executes.
* A join with a custom operation lost edits to nested containers. For
  example, adding 1, 4 and 5 to a nested total yielded 1, 4 and 5.
  The nested field now retains the running totals 1, 5 and 10. Each
  match still starts with a fresh copy of the top-level fields.
* In a Perl chain an operator can keep a reference to a row that
  another operator changes later. A repeated `push_output($r,$r)`,
  edits through `$B`, and reused child containers exposed stale copies
  in buffered results. Worker identities now follow reused rows across
  calls. A buffered consumer consults changes before rendering. A
  command which already printed a row keeps the original output.
  Shared objects and retained revisions in these chains can consume
  memory in addition to sort spill files. A shell pipe ends this sharing.

On [732465a](https://github.com/benbernard/RecordStream/tree/732465aa6524b46853363a8003157b7b38941ee5)
all 40 medium cases matched Perl on replay. Of all 179 disagreements,
45 matched exactly and 66 had intended differences. The latter include
two cases where Perl repeats an older row on `push_input` during EOF
handling and one where `chain --show-chain` feeds diagnostic text to
the next program. The native version processes the newly inserted
record once and keeps chain descriptions out of the input.

The low-severity corrections cover lookahead order, aggregate valuation
edits in `recs`, help for a malformed `generate` stage and the file error
for a missing CSV delimiter. Of 68 open cases, 66 involve diagnostic
text, location or repetition. Perl alone warns on a CSV header
containing UTF-16LE bytes. Both versions stop at a blank line in a
named file with the same output prefix. The tested Perl exited 25,
and native exited 255. I also reproduced those statuses in 14 small
named-file checks with blank or malformed records.

Malformed UTF-8 still terminates the reader with status 2. A shell
pipeline can hide that status. Output already written can include an
unfinished JSON array, while a failed SQLite transaction can leave an
empty database file. Valid UTF-8 split at a 64 KiB boundary was
accepted. The reviewer also confirmed two SQLite round trips, two
streaming pipelines of up to 400 rows, and multiplex output.

### Thirty-ninth independent review

A new reviewer ran 396 initial and 80 follow-up probes on
[732465a](https://github.com/benbernard/RecordStream/tree/732465aa6524b46853363a8003157b7b38941ee5)
(SHA-256 `a4a4d210191befce51b08ceb4455ac2aaf5abf97bc9e89ea7816f593f21ff0c8`,
seed 739104822). The session showed five commit subjects and the previous
report. The reviewer read no implementation code. Of 476 cases, 87
differed on stdout, files or status and 74 more on stderr alone. Both
commands failed in 61 cases, including twelve multiplex calls with an
invalid separator. One long pipeline had a quoting error. A separate
400-row pipeline, two SQLite round trips and a valid multiplex matched.
A nested chain exhausted the Perl process's memory allowance. Native
rejects that invocation.

The reviewer reported **one high and two medium findings**.

* The high finding covers two probes. One ran five commands. Computed
  keys (`-K`) silently disabled `--adjacent` and the `-n` group limit
  in collate and multiplex. Computed keys now use the same group
  eviction rules as ordinary keys.
* Thirty cases lost edits to shared records. A middle snippet could
  treat an internal reference ID as a user value. Some buffered
  operations also copied rows before later writes had taken effect.
  The worker now keeps IDs separate, preserves cached annotation
  writes and reads surviving references when a window is emitted.
* Seventeen cases rejected valid chain stages. The replay covers
  SQLite import and export, XML input, graph output and the explicit
  alignment direction for pretty printing. Graph and database sinks
  spool input to a temporary file when the in-memory buffer fills.

On [001f91f](https://github.com/benbernard/RecordStream/tree/001f91f6675d35ec004a26bccf707fa60b74873b),
all 49 high and medium cases matched Perl on stdout, files, status
and the presence of diagnostics. Five still differed in stderr text
or location. Of all 161 disagreements, **48 matched exactly, 27 were
intended differences and 86 remain open**. Four exact matches cover
low-severity cases where a snippet changed an aggregate record.
The replay of `tohtml --nh` treats the unknown option as a file and
differs only in diagnostic text.

Of the open cases, 79 differ in stderr text, location or repetition.
The others are a missing CSV header warning, the exit code for a
blank line in a named file, a literal pipe in a fromkv chain,
two invalid multiplex commands, `grep -- EXPR` and
`fromsplit --bogus`. In particular, Perl tries to open the unknown
fromsplit option as a file, while native prints usage.

The reviewer saw unmatched rows first for `join --accumulate-right
--left` with 36 hash seeds. Perl iterates the values of a hash at
stream end. With 12 full-length random seeds generated from 739104822,
I saw five different orders for the same three rows. All twelve results
matched native after sorting by key. I counted this as an ordering
exception. The ten invalid UTF-8 probes still stop the reading stage
with status 2. A downstream shell command can mask that status, and a
failed SQLite import can leave an empty file.

### Fortieth independent review

A new read-only reviewer ran 396 initial probes and 80 follow-ups on
[001f91f](https://github.com/benbernard/RecordStream/tree/001f91f6675d35ec004a26bccf707fa60b74873b)
(SHA-256 `67bcc63b39f564194218b8e8cd1b78496289f18ac1b685fa65fd75a48a6e0878`,
seed 547727625). The reviewer saw five commit subjects and the prior
report. No implementation code was read. A temporary environment file
and empty directory were briefly created outside the review directory
and removed. No tracked files were changed.

Of 476 comparisons, 73 differed on output, files or status and 83 more
on stderr alone. Both commands failed in 65 cases. Fifteen probes with
invalid computed-key syntax were followed by a corrected set. The
reviewer confirmed the group limits and chain stages from review 39,
including SQLite round trips. All 476 native traces selected Rust.
266 also reported a Perl snippet interpreter. The TypeScript executable
produced no output and returned zero for all 230 direct chain cases.

The reviewer found **one high and three medium problems** in connected
stages. All produced incorrect output with status zero.

* In 21 cases `annotate` missed subsequent rows in a group. A record
  already blessed by an upstream Perl snippet skipped the write
  recorder. The first row is now copied before tying the hash, as in
  Perl. One 1,500-row case showed the effect in a later aggregation.
  The expected sum was 301 and the earlier build gave 1.
* In three cases a later copy of an input record restored the key
  that `stream2table` had removed from a nested cell.
* Ten cases lost edits behind `grep -C`, `normalizetime` or `delta`.
  The fix retains the row identifier for downstream collectors and
  writes changed fields back to surviving Perl objects.
* Five cases missed changes to the first row's saved annotation. A
  connected Perl snippet can still affect that cache. When a segment
  already has a Perl interpreter, it also handles the tied annotation.

On [35a9749](https://github.com/benbernard/RecordStream/tree/35a9749970dea2a02d8414ed56fab6cc2c9c5061),
all 39 high and medium cases matched exactly on replay. Across all
156 disagreements, **40 matched exactly, 29 were intended differences
and 87 remain open**. The other exact match concerns a missing key
read by an aggregate. The key is now present with a null value. Two
invalid computed-key probes now match on usage and status but still
differ in the text of the diagnostic.

Of the open cases, 84 concern diagnostic text, locations or
repetition. Native omitted a warning for an uninitialized graph
label. Two invalid nested key lookups in named files exited 255
where the tested Perl exited 25. The intended differences cover
Unicode, malformed UTF-8, reference addresses (including arithmetic
on an address), and the original spelling of a percentile value.
Perl emitted 15 and native kept the selected literal 15.0.

Ten probes supplied malformed UTF-8. Native stopped the reader with
status 2. In one pipeline the following collate command returned zero
after counting one record out of three. Use `pipefail` to propagate
the reader's error. An interrupted JSON array can lack its closing
bracket and a rolled-back SQLite import can leave an empty file.

### Forty-first independent review

A fresh read-only reviewer ran 399 initial cases and 80 follow-ups on
[35a9749](https://github.com/benbernard/RecordStream/tree/35a9749970dea2a02d8414ed56fab6cc2c9c5061)
(SHA-256 `a11c35f666869b0a3f67b0dd41c9353b7166ac4f32f2691246ce68e852deb325`,
seed 918273645). The reviewer saw the previous report and five recent
commit subjects and tested the binary without reading the implementation.
All 479 native calls traced to Rust. Of those, 273 also ran a Perl
snippet. Output, status or files differed from Perl in 121 cases and
another 71 differed only on stderr. Both engines failed in 53 cases,
including several invalid probes. TypeScript differed from Perl on 456
cases, including diagnostics. It returned zero with no output on all
233 direct chain probes.

The reviewer reported **no high and three medium findings**. All three
changed output in connected stages. The 63 examples include variants
of the same failures.

* In 46 cases a snippet edited an earlier record, then dropped the
  last reference during the same callback. For example, the sum of
  gaps between consecutive IDs became null instead of 7. Buffered
  callbacks now collect the final value when the Perl record is
  released. Plain arrays and hashes have no destructor, so the worker
  temporarily holds surviving nested references across the next call.
* In 16 cases an intervening `flatten` or `decollate` hid later edits.
  The chain preserves references across those stages. Flattening
  also updates the record in Perl and keeps a downstream lookahead
  active. The added tests exercise Perl's lookup cache when the two
  paths `h/v` and `h-v` collide and when a different separator avoids
  the collision.
* Two overlapping `collate -c window,2` results could disagree about
  an edit to the same input record. The worker now keeps the last
  batch alive until it resolves the references in the next one.

On [f564133](https://github.com/benbernard/RecordStream/tree/f5641333eab5db921127673894b93b93aa81e111)
all 63 matched on stdout, files, status and diagnostic presence.
Five still differed in diagnostic text or repetition. The replay also
covers missing keys on the first tied record of each annotation group,
a repeated reference in `stream2table`, argument handling in a connected
sort and the exit code for malformed SQL in a newly created SQLite file.

Across the 192 disagreements, **59 matched exactly, 37 were intended
differences and 96 remain open**. Of those 96, 90 concern diagnostic
wording, locations or repetition. Two named-file snippet errors and two
invalid multiplex commands returned 255 where Perl returned 25 and 2,
respectively. The last two concern numeric output. A correlation printed
as `-1.0` instead of `-1` and a computed percentile printed as `0.0`
instead of `0`. The intended differences concern Unicode, malformed
input, exact arithmetic, reference addresses, Perl hash order and the
floating-point type of a percentile selected from the input `1e2`.

All 14 malformed UTF-8 probes stopped the native reader with status 2.
In one pipeline the final count was 2 instead of Perl's 4, and the
consumer returned zero. Use `pipefail` to detect a reader failure.
The error did not identify the file and line. Even `topn -n 1` read
enough input to encounter an invalid later record.

### Forty-second independent review

A new reviewer tested [f564133](https://github.com/benbernard/RecordStream/tree/f5641333eab5db921127673894b93b93aa81e111)
(SHA-256 `a492bb96b8b38fb8f9f18020d402bf6262092782e469cb20fd99c76d602c8be4`,
seed 550142907). The reviewer saw the previous report and five commit
subjects and tested the binary without reading the code. All 398 initial
cases and 80 follow-ups ran in Rust, including 218 that also used a Perl
interpreter. Perl and native outputs, files or exit status differed on
95 cases, with 84 more differences confined to stderr. Both engines
failed in 48 cases, including invalid examples. TypeScript differed
from Perl in 403 cases even with the Perl language selected and the
`recs-` prefix removed from chain stages.

The reviewer found **one high and three medium issues**, all in chains.

* In 16 cases a fuzzy lookup after `flatten` saw null. In one example
  `grep '{{host}}'` dropped every row, even though `host-name` was present.
  The fix binds each resulting leaf, including a null leaf. Removing a
  parent no longer reserves that name for subsequent reads.
* In 18 cases overlapping windows or incremental groups disagreed about
  edits to a shared record. A later stage now sees the current value of
  each member, including edits to the records in a group without a bucket.
* Five examples copied a nested value with `{{copy}}={{host}}`. The
  two names now refer to the same container in subsequent stages, even
  after sorting. A synchronous chain discards the previous row's edits
  before reading the next row.
* Four cases lost a change made through a saved reference, including
  in a final callback. The worker now hands back the changed records.

On [b9e0c60](https://github.com/benbernard/RecordStream/tree/b9e0c60aef37f1d350c50d4736c03e44021f5531)
all 43 matched on stdout, files, status and diagnostic presence.
One differed in warning text and repetition. Additional fixes cover
invalid arguments in chains, unknown file operands, two references
to the same input in `delta`, plain hashes passed to operations that
require a record object, and field resolution after `stream2table`.

Follow-up checks caught a separate failure in two fused native
transforms and a regression in a `substream` predicate receiving the
same record twice. Both now pass. In a native chain that copied a
nested field and then updated the copy, both paths showed the update
on every row. Peak resident memory was 11,088 KiB on 10,000 rows and
11,140 KiB on 100,000 rows. Neither invocation started an interpreter.
Three SQLite writer tests previously shared a temporary path and could
interfere with one another in parallel. They now have distinct output
paths and the runner rejects shared artifacts before dispatch.

Of 179 disagreements, **45 matched exactly, 41 were intended differences
and 93 remain open**. Of those 93, 90 concern diagnostic wording, source
locations or repetition. An invalid named-file key lookup returned 255
instead of 25. Two computed maxima differed by the presence of `.0`,
one on nonnumeric input and one on squared values. Intended differences
cover Unicode, malformed input, TypeScript-only commands, reference
addresses, retaining floating-point input types and two tied modes.
Across twelve hash seeds Perl returned both modes in each tie, including
the native result.

All twelve malformed UTF-8 probes stopped the native reader with status
2. Streaming output could include the valid prefix, including an unclosed
`tojsonarray` array. A downstream count returned 1 with status 0 where
Perl counted 3. Use `pipefail` to detect that failure. The diagnostic
did not identify the file or line.

### Forty-third independent review

A new reviewer ran 400 initial cases and 79 follow-ups on
[b9e0c60](https://github.com/benbernard/RecordStream/tree/b9e0c60aef37f1d350c50d4736c03e44021f5531)
(SHA-256 `89a81275d57e1d88c00a8d617123dfd745440475eb272476f741ae8a85d376a7`,
seed 30265854). The reviewer saw the previous report and five recent
commit subjects and used black-box tests. All 479 native calls traced
to Rust, including 218 that also ran a Perl interpreter. Native and
Perl differed in output, files or status on 77 cases and only on stderr
in another 40. Both engines failed in 36 cases. TypeScript differed from
Perl on 411, including diagnostics, even with the Perl language selected
and the `recs-` prefix removed from the names of chain stages.

The reviewer reported **one high and four medium findings**. The
previous round's high finding no longer reproduced on new inputs.

* In three cases `annotate` followed by `flatten --separator / -2 h`
  replaced a later record's nested `h` with null. The first annotated
  record in the group lacked `h`. The fix reproduces Perl's empty
  key in that case, preserving the later records' nested fields.
* In seven cases `--fk src/file` or a similar filename key tried to
  descend into a field such as `src_line`. Filename keys now use
  literal components unless the user asks for a fuzzy lookup with
  `@`. Nine additional comparisons combined files, redirected stdin
  and pipes with a native assignment, a Perl snippet and a chain.
  All preserved an existing `src_info` object, including its own
  `file` key, and wrote the filename to `src/file`.
* Five cases lost edits made by the begin predicate of `substream` to
  annotated rows. Two others wrote through to both aliases when
  annotating a record. Perl ties each ordinary container in a group's
  first row separately. Later rows get the saved changes in place.
* Seven cases exposed further sharing errors between `collate` outputs.
  The fixes keep the same group array for `--no-bucket`, preserve edits
  through intervening sorts and filters and keep accumulators available
  across interleaved incremental groups.

On [8c1d696](https://github.com/benbernard/RecordStream/tree/8c1d696e52ec6cdc3ecb63b52b766990e9476681)
all 24 matched on output, files, status and diagnostic presence.
The three examples of the high finding still differ in warning text.
Additional checks cover empty keys in `toprettyprint`, numeric strings
read from tied records and edits to buffered rows made by end predicates.

Of 117 disagreements, **34 matched exactly, 34 were intended differences
and 49 remain open**. Of those 49, 43 concern diagnostic text, location
or repetition. Two key errors on named files returned 255 instead of 25,
two computed maxima differed by `.0`, and a numeric string converted to
0 instead of -0. In one `--show-chain` case Perl passed its description
through the shell stage and reported invalid JSON. Native printed a
table. Intended differences cover Unicode, preserving floating-point
input types, hash order and process-dependent reference addresses,
including arithmetic on them.

The eleven malformed UTF-8 probes stopped the native reader with status
2 or exposed the reader's diagnostic in a shell pipeline. One downstream
count returned 2 instead of Perl's 4. Without `pipefail` the pipeline
returned 0.

### Forty-fourth independent review

A new reviewer tested
[8c1d696](https://github.com/benbernard/RecordStream/tree/8c1d696e52ec6cdc3ecb63b52b766990e9476681)
(SHA-256 `8db10010e334d29408da7397eeb7e0162d4c553e8e01ee5e9ac8ddc3de7c12b4`,
generator seed 71440923) with 399 initial cases and 80 follow-ups.
The reviewer had the prior report and five recent commit subjects, and
used black-box probes. All 479 native traces reported Rust, including
254 with a Perl snippet interpreter. Perl and native differed on output,
files or status in 100 cases and on stderr alone in 69. TypeScript
differed from Perl in 416, including diagnostics. Both native and Perl
failed on 69 inputs, including 24 with quoting mistakes. Those failures
provide little evidence about valid invocations.

The reviewer reported **one high and three medium findings**. All four
involved connected stages in `chain`.

* In 12 cases a `substream` predicate editing a nested field after
  `annotate` could replace the entire object with one from an earlier
  record. This changed a downstream sum. The interpreter now sees
  the tied record itself. The end predicate runs after downstream
  consumers receive the current row.
* Fifteen cases exposed two names for the same nested value. Perl
  copies plain hashes and arrays independently when it ties the first
  member of a group. Later members retain their aliases. The native
  stages now distinguish the two and track nested writes through
  shallow copies such as `decollate`. Where Perl code stores through
  two paths to one array slot, replay follows that interpreter's
  hash iteration order. Changing the hash seed changed which value won.
* Five cases created cyclic Perl references, including storing
  `$A->[0]` on an annotated record with `xform -A 1`. A private
  handle now carries the back reference between stages. A later
  stage can remove it or count rows without serializing the cycle.
  Public JSON still cannot represent a cycle.
* Three cases mutated a nested `first` or `last` result from
  `collate --incremental`. The next emission now sees the edit.
  A new non-null sample supersedes the previous `last` value.

On [6e0119f](https://github.com/benbernard/RecordStream/tree/6e0119f967b9caa3d4bc111a3807e6cb32ba4a21)
all 35 examples matched on bytes, diagnostics, files and status. The
differential suite gained 21 focused cases. On JSON::XS, six produced
the same values in a different key order inside a tied `hh` object.
The test records that exception and checks the bytes of each member,
the surrounding output, stderr class and exit status separately.

Of 169 disagreements, **45 matched exactly, 47 were intended differences
and 77 remain open**. Seventy concern warning text, location or repetition.
One numeric warning was missing on a table sort. A maximum printed as
`3` instead of `3.0`, a missing parent stayed null instead of becoming
an object with a null child after sorting, and an overlapping
`multiplex` window missed the previous window's `delta` edit. Invalid
`flatten` depth and a bad aggregator under `multiplex` each gave a
different status. The `--show-chain` shell diagnostic still differed.
The intended differences cover Unicode, malformed input, numeric
representation after arithmetic, reference addresses, hash order and
a closed pipe's timing-dependent exit status.

The reviewer saw the same winning mode on 14 short hash seeds. A
follow-up on the same input used a full 32-byte Perl hash seed.
Repeating byte 00 selected `a` and repeating byte 02 selected `c`.
The counts were four each, so the tied winner is an intentional
hash-order exception. Twelve malformed UTF-8 examples returned 2
from the reader, including two shell examples that exposed the stage
status separately from the final command.

### Forty-fifth independent review

A new reviewer tested the binary from
[6e0119f](https://github.com/benbernard/RecordStream/tree/6e0119f967b9caa3d4bc111a3807e6cb32ba4a21)
(SHA-256 `25550817b6473eacaa4b53fa52c99722781dfdb389d1bb932227166e182d8157`,
seed 772969880). The 398 initial cases and 80 follow-ups all reported
Rust, including 246 that invoked Perl snippets. No probe timed out.
Against Perl, 69 differed in output, status or files and 60 more
differed only in diagnostics. TypeScript differed on 399, including
diagnostics. The reviewer repeated the TypeScript side using its own
chain stage names and `--lang perl` after its first run rejected
the `recs-` prefixes. The ledger uses the corrected comparison. Both native and Perl rejected 75 probes, many of which
were invalid aggregator commands. A 3,000-record pipeline, a SQLite
round trip and a grouped `multiplex` transform matched. Fresh valid
inputs did not reproduce round 44's high or medium issues.

The reviewer reported **one high and one medium finding**, both in
`chain`.

* Eleven cases lost an edit when two operations changed different parts
  of a nested field after `annotate`. For example, a calculated total
  disappeared when a subsequent operation formatted a CPU statistic.
  The expected totals were 88 and 77. If the segment already requires
  a Perl interpreter, the intervening ordinary Perl assignments now
  use the same tied record. A fully native segment still runs in Rust.
* Nine cases used a path such as `h/x` after flattening `h`. Perl's
  accessor cache joins path components with hyphens, so the name
  `h-x` bound during flattening is also used for `h/x`. Symptoms
  included an empty stream, a wrong sum and incorrect sort order.
  The pipeline now registers nested paths while building the stages
  and preserves this binding for later reads and writes. Registration
  is bounded by paths in the command line.

On [04cc3c6](https://github.com/benbernard/RecordStream/tree/04cc3c6a908bbc82fa974fd617532b8b5505abba)
all 20 examples matched exactly, including diagnostics. The 22 new
regression cases passed on all four decoder profiles.

Additional checks cover missing leaves in tied hashes, `substream`
end edits visible to buffered consumers, invalid registry lookups,
and `delta` applied to overlapping `multiplex` windows. The latter
also addresses the preceding review's `f/27`. Its `b/75` sort and
`f/22` invalid child aggregator now agree in output, files, diagnostic
presence and status, with different warning text.

Of 129 disagreements, **30 matched exactly, 35 were intended differences
and 64 remain open**. Sixty-one concern diagnostic text, location or
repetition. A missing argument to `toptable -x` and an invalid option
to `frommultire` produced usage instead of treating arguments as files.
The `--show-chain` shell diagnostic still differed.

The intended differences include Unicode, rejection of malformed input,
preserving integral floating-point types, hash order and memory addresses.
The `toprettyprint` array in `b/45` had the same elements in a different
order. Perl sorts references by address. Native also accepts the
TypeScript extension `expandjson` and treats filenames such as `|p`
and `>w` literally. It does not launch a command or truncate a file
implicitly when reading those names.

### Forty-sixth independent review

A new reviewer exercised
[04cc3c6](https://github.com/benbernard/RecordStream/tree/04cc3c6a908bbc82fa974fd617532b8b5505abba)
(SHA-256 `26e12f80f07526518e4761386e90f7d38f9654d03f40c8f57d359718b1327be0`,
seed 992792234). All 399 initial and 78 follow-up probes reported Rust,
201 with snippet interpreters. None timed out. The reviewer tested the
archived binary without consulting the patch. A process listing exposed
part of a subsequent edit after the final probe. The reviewer reported
that it did not influence the results.

Against Perl, 56 cases differed in output, files or status and 49 more
in diagnostics. TypeScript differed on 402 including diagnostic text,
343 without it. The reviewer adapted chain names and snippet languages
for TypeScript. Grouped `multiplex`, a 4,000-line pipeline and an ASCII
SQLite write and grouped read matched Perl. Neither the 95 random chains
nor the targeted examples reproduced round 45's lost edits.

**No high findings and one medium finding.** Eighteen probes exposed more
places where the old field name after `flatten` lost its value. Besides
`normalizetime`, this affected `stream2table`, `join`, `todb` and quoted
domain language operands of `collate` and `decollate`. In particular, a
successful SQLite insert stored four empty strings instead of 40, 55,
60 and 15. The additional readers now register their key paths during
planning. On [3def844](https://github.com/benbernard/RecordStream/tree/3def8446597cb9c52e03b0895fca425a3179c6e3)
all 18 probes matched, including a dump of that database.

The three low findings concerned a missing blank column from `totable`,
the wrong usage page on a bad `tognuplot` stage and generic diagnostics.
The first two now match in output, diagnostic presence and status. Invalid
CSV delimiters, conflicting table sort options and several other invalid
invocations now explain the specific error. Some message text still
differs. Additional checks cover the plan printed into shell pipes by
`chain --show-chain`, bad arguments, and distinguishing Perl clumpers from
field names in aggregate expressions.

Of the 105 disagreements, **21 matched exactly, 36 were intended
differences and 48 remain open**. All remaining differences involve
diagnostic wording, repetition or location. The state of each probe
is recorded in the exploratory ledger.

The intended differences include 15 unstable hash orders, five
reference-address effects, six Unicode cases and the exit status of
`seq` when a downstream reader closes early. Both recs processes in
that pipeline reported SIGPIPE. The remaining nine cases deliberately
reject malformed UTF-8 with status 2. That stops later files too. A
streaming command can emit a valid prefix, a buffered command can emit
nothing and a JSON array can remain incomplete. Check the reader's exit
status or use `set -o pipefail` in Bash. Otherwise a later command can
report success on partial input. Diagnostics still lack a line number.

### Forty-seventh independent review

A fresh reviewer tested
[3def844](https://github.com/benbernard/RecordStream/tree/3def8446597cb9c52e03b0895fca425a3179c6e3)
(SHA-256 `9f8c148649d8dc80f6409075a048f7087409e41cb248c887bc752f3db40c91f3`,
seed 1652688132) with 395 initial cases and 80 follow-ups. All 475
reported Rust. Of those, 150 used a Perl snippet interpreter. No probe
timed out. Perl and native differed on 84 outputs, statuses or files and
99 further diagnostics. TypeScript differed from Perl on 382 cases, 361
excluding stderr. Some TypeScript probes had invalid argument translations
for snippets inside `multiplex`. Fifty-five cases failed in both Perl and
native, including invalid probes. These counts measure differences in
the observed runs, not the number of supported commands.

**One high and two medium findings.** Given keys `k1, k2, k1`, a join on
`h/v` followed by `flatten -k h` and `collate -k h/v -a ct` silently
counted just one record. I reproduced this independently. The first
flattened output changed the reader used by subsequent joins. The two
medium issues affected which key was read after flattening, depending
on whether an earlier stage had used the nested path. Affected stages
included explicit clumpers, fuzzy `normalizetime` and `multiplex -L`.
The corrected build [ffc46bd](https://github.com/benbernard/RecordStream/tree/ffc46bd9db70939ca5111fb17f9ccc667cae6fd1)
binds the join reader before the first match is emitted and shares the
bound names across those stages. It reports counts of two and one. All
21 high and medium cases matched Perl exactly on replay.

Other corrections cover sharing between aggregates, timestamp variance,
percentile output, missing leaves on tied records, literal slash keys,
unknown options, unblessed replacement hashes and gnuplot output. For
the timestamp sample the new standard deviation matches Perl's 87.64,
although a centered calculation gives 85.09. Matching the reference
does not make the raw moment calculation numerically stable.

Of 183 disagreements, **36 matched exactly, 38 were intended differences
and 109 remain open**. The open cases differ in diagnostic text, location
or repetition. The intended cases include 21 malformed UTF-8 inputs,
six Unicode operations, one suppressed wide-character warning and ten
hash order or reference address effects, including arithmetic on
aggregator objects. In the malformed-input pipeline in `47/f/20`, the
reader stopped after two of four lines and exited with status 2. The
downstream counter still exited successfully. A shell can hide this
failure without `pipefail`. The review did not exercise external database
servers, other operating systems or large-file performance.

### Forty-eighth independent review

A new reviewer tested
[ffc46bd](https://github.com/benbernard/RecordStream/tree/ffc46bd9db70939ca5111fb17f9ccc667cae6fd1)
(SHA-256 `a982694ce859786b2d06014b873aec0a4765e80024cfa28db82055a41d91a90b`,
seed 709337378). All 400 initial cases and 79 follow-ups reported Rust,
123 with a Perl snippet interpreter. None timed out. There were 67
differences in output, files or exit status and 80 more in diagnostics.
Perl and native both failed in 61 cases, including deliberately invalid
inputs. TypeScript differed from Perl in 414 probes, or 381 after ignoring
stderr and JSON object field order. The reviewer adapted
the arguments for TypeScript only outside shell scripts, so some shell
differences reflect invocation syntax.

**No high findings and one medium finding.** The join count was correct
on new inputs. Using one nested field before a `flatten` in `chain`
could still change how a later stage read a sibling. This affected 28
cases, including 17 with wrong values, missing rows or a failed command.
For example, a filter read `ev/ty`, then `flatten -k ev` and `delta -k ev/n`
left 100, 130 and 180 in the output. Perl wrote 30, 50 and −5. One
`topn` case returned only one of four records. The ordinary shell
pipelines agreed.

The corrected build [6e7e168](https://github.com/benbernard/RecordStream/tree/6e7e16892b72d57d4e4fb71b709e197c81e03ced)
indexes the literal key group paths in a chain when parsing the stages.
It binds secondary sort keys when a tie actually requires them, including
across spilled runs. A multiplex callback retains the original key label
when its reader was bound to a different field. All 28 medium cases
matched exactly on replay. The reviewer's fuzzy time probe failed in
both programs. A separate regression uses `@clock/sta` to resolve
`clock/start` and verifies the resulting CSV.

Of 147 disagreements, **31 matched exactly, 31 were intended differences
and 85 remain open**. The open cases differ in diagnostic text, location
or repetition. The intended cases include 15 malformed UTF-8 inputs,
three Unicode corrections, a suppressed wide-character warning, eight
address or hash order effects and three numeric spellings that depend
on earlier fractional operands in Perl. The final case preserves a
caught exception object in `$@`. Compiling the first key lookup can
clear it in Perl. A reduced variant even caused a Perl freed-scalar
panic. Saving `$@` to a lexical before the lookup worked in both.

Named-file regression tests also check status 25 for fatal field errors
on Linux. The same input on a pipe can yield 255. The earlier named-file
observation in this report used a build that returned 255 in both modes.

### Forty-ninth independent review

A fresh reviewer compared
[6e7e168](https://github.com/benbernard/RecordStream/tree/6e7e16892b72d57d4e4fb71b709e197c81e03ced)
(SHA-256 `c884eefc561bcb4d24bb9b56b74e6019059069f1c8e2b170b93e077b0c8c1b7f`,
seed 591156350) with Perl and TypeScript. All 400 initial cases and
75 follow-ups used Rust. Of those, 127 also used a Perl snippet worker.
None timed out. Both programs failed on 58 probes, many intentionally
invalid. TypeScript differed from Perl in 408 cases, or 372 after
ignoring stderr and JSON field order. The reviewer corrected TypeScript
chain syntax for the first batch. The shell scripts pass identical
arguments to all three engines.

**Two medium findings and no high findings.** The previous top-level
`flatten` fix held. Using a nested operand such as `flatten -k job/res`
could still leave a later stage reading the wrong field. In one case
`collate` produced a single group with a null sum. Perl produced two
groups with sums 450 and 260. The corrected build
[1f00b84](https://github.com/benbernard/RecordStream/tree/1f00b84c1ed2c51704d8cc12d32e2d14e9ecc840)
looks up the complete path when binding a flattened field and keeps
the deletion step separate from the first write. All 21 cases agreed
exactly on replay. An additional test covers overlapping selections
such as `flatten -k p,p/a`.

The other finding affected microsecond timestamps. After a numeric
comparison Perl can have both an exact integer key and a floating-point
JSON spelling for the same scalar. Using the 15-digit display value for
both merged three groups and lost two join matches. Private chain frames
now preserve both forms. Tests check all four distinct groups, both
matches, the SQLite text columns, CSV, HTML, topn and the JSON spelling.
Ordinary shell pipes still cross a JSON encoding boundary.

Nine of the 12 numeric probes now match exactly. The two HTML cases
agree after removing reference addresses. In the last probe, `ka/25`,
native keeps the exact whole decimal digits of `123456789012345678.0`.
Perl prints `1e+15` for the next key. Running that row first or alone
changes the Perl result to `1000000000000000`, which native uses in
both orders.

Of 169 differences, **31 matched exactly, 45 were intended and 93
remain open**. All open cases concern stderr wording, location or
repetition. The low findings included named-file errors, surplus
`multiplex` operands and a malformed `collate -n` argument. Their output
and status now agree with Perl. The diagnostic for missing `delta` keys
matches, the missing join file is named and a malformed second row
in `totable` is reported on line two. The intended differences cover
numeric precision and order independence, Unicode, hash order, memory
addresses and treating filenames as literal paths.

### Fiftieth independent review

A new reviewer compared
[1f00b84](https://github.com/benbernard/RecordStream/tree/1f00b84c1ed2c51704d8cc12d32e2d14e9ecc840)
(SHA-256 `29923f841dfb76f27ccc59ccbe1998a00e1abe448a7c88e3b28ff0f1d6e66c03`,
seed 168868189) with Perl and TypeScript. All 400 initial comparisons
and 79 follow-ups ran in Rust. Of these, 208 used a Perl snippet worker.
An extra manual Perl smoke test is outside these counts. No test timed
out. Both Perl and Rust failed on 54 inputs, including invalid commands.
TypeScript differed on 365 after excluding stderr and object key order.
The reviewer verified the previous nested flatten and microsecond fixes.

**One medium finding and no high findings.** Multiplying fractional
seconds by a billion produces floating-point values beyond the exact
integer range of binary64. An intermediate stage could read their
shortest decimal representation as exact integers. That split a group
of three into three separate groups and silently lost nine matches in
a join to a file produced by the same tool.

[279c059](https://github.com/benbernard/RecordStream/tree/279c05942ed4f0380210ca3789123b146bb6239b)
preserves floating-point type and value between stages. The chain and
shell pipeline both return ten matches. The same fix restores Perl's
delta of 2048, previously 2000, for two computed timestamps.
Of the 25 affected probes, 21 now agree byte for byte. The other four
agree on the groups, counts and selected rows. They preserve the exact
input token `1.712345678111221e18` in JSON where Perl emits the rounded
`1.71234567811122e+18`. XS string context uses 15 significant digits for
both input floats and computed floats, including CSV, SQLite text and
group keys. This also brings the first CSV value in round 49's `ka/25`
into agreement. Bare integer keys still keep their full digits.

The five low findings concerned numeric spelling, empty table keys,
invalid commands and aggregate snippets. Empty column selection now
uses the default columns. The invalid invocations agree on status and
stdout. Remaining numeric exceptions preserve input precision or avoid
history-dependent typing. The reviewer also confirmed that rejecting
malformed UTF-8 can leave a partial output stream, including an open
JSON array, and that a later process can mask the error without shell
`pipefail`. The rejection is deliberate.

Of 147 differences, **32 matched exactly, 34 were intended and 81 remain
open**. All open cases concern diagnostic wording, location or repetition.
Other intended differences cover Unicode, memory addresses and Perl hash
order. The review used small local inputs. It did not exercise remote
databases, packet capture, process listings, Atom feeds, graphs, performance
or other operating systems.

### Fifty-first independent review

A new reviewer compared
[279c059](https://github.com/benbernard/RecordStream/tree/279c05942ed4f0380210ca3789123b146bb6239b)
(SHA-256 `10f269d54ec67e79c676679e5641ebd8d46f94629a12cd7eb459e37870681762`,
seed 889315018) with Perl and TypeScript. All 399 initial cases and 80
follow-ups ran in Rust. Of these, 184 also used a Perl snippet worker.
No test timed out. TypeScript differed from Perl in 419 cases excluding
stderr and field order, or 426 including diagnostics. Most randomized programs required Perl. The 34 focused
single-expression follow-ups ran in Rust. Eighteen other probes failed
in both implementations because of a mistake in the generated program.
The first two TypeScript smoke commands preceded an argument correction.

**One medium finding and no high findings.** Fresh probes confirmed the
round 50 fix. A second path still converted an integral floating-point
result to integer text, including the sum of `1.5e18` and `5e17`.
Joining that sum to a reference file returned one row where both older
implementations returned two. A related filter for `2e+18` returned
no rows and status 1.

[15a6cac](https://github.com/benbernard/RecordStream/tree/15a6cac452950a97c7be8b91c7914bd387503622)
keeps the exponent spelling in native Perl expressions, sums and means
when re-reading that spelling gives the exact integer. This preserves
the extra digit in `1e18 + 1`. All eight probes that lost rows, matches
or groups now agree byte for byte, including joins through files and CSV.

The lower-severity findings included numeric formatting, nonfinite values
turning into empty keys, integer conversion below the signed lower bound,
options following positional snippets and a bare substitution operator
in a deaggregator. The chain now groups infinity, negative infinity and
NaN separately. Grouping after an ordinary JSON pipe still sees the
encoder's representation. The bounds check distinguishes the minimum
signed integer from a smaller value rounded to that limit. The option
and deaggregator examples agree on output and status.

Of 179 differences, **24 matched exactly, 48 were intended and 107 remain
open**. Of those open cases, 93 differ only in diagnostic text, 12 differ
in whole-number or signed-zero spelling after coercion, one differs in
the last digit of a variance with a tied mode and one sorts NaN in a
different position. The latter preserves all values and reports a warning.
The intended cases cover exact source digits, Unicode, hash traversal and
process-specific references. The reviewer did not test other operating
systems, remote servers, packet capture, process listings, Atom feeds,
graphs or large-file performance.

### Fifty-second independent review

A fresh reviewer tested
[15a6cac](https://github.com/benbernard/RecordStream/tree/15a6cac452950a97c7be8b91c7914bd387503622)
(SHA-256 `6f9f28613fd258ba2d878e051bf33131ee25218cf682eddc42d69f532093e655`,
seed 26111561) against Perl and TypeScript in 399 initial cases and 80
follow-ups. One malformed invocation failed before reaching any CLI.
Of the remaining 478 Rust traces, 125 also invoked a Perl snippet worker.
The 155 native single-expression probes include error cases. Several
random programs used invalid aggregator lists. No test timed out.
The reviewer counted 413 TypeScript differences excluding diagnostic
text and object field order. The wrapper selected Perl syntax for TS
and adapted the chain and multiplex commands.

**One medium finding and no high findings.** Eleven probes lost rows,
split groups or changed filter status after computing a whole floating
value. Eight more differed in number spelling alone. For example, three
deltas joined to a lookup file in Perl and TypeScript. Rust joined none.
The previous fixes to sum, mean and simple arithmetic held up.

[969c4e6](https://github.com/benbernard/RecordStream/tree/969c4e6d15aeca766a32db4c96b908399bd7a278)
preserves floating keys across `delta`, `abs`, division and the private
messages sent to Perl snippets and map-reduce aggregators. All 19 probes
now agree, including the shell pipe and in-process chain versions of
the three-row join. Remainders keep their integer spelling.

The reviewer withdrew an initial high finding because a fuzzy assignment
to `{{total}}` can legitimately select `subtotal`. We still matched Perl
in all eight join examples. Opening a lookup file now binds literal keys
before an earlier snippet resolves its destination, so the assignment
leaves `subtotal` alone in those chains. A separate `collate` example
still omits a null field on a retained record.

Of 151 disagreements, **38 matched exactly, 55 were intended and 58
remain open**. Of the open cases, 49 differed only in diagnostic text,
seven included numeric spelling differences, one sorted NaN in a
different position and one omitted the null field described above.
The intended differences cover exact integer operands, Unicode and
malformed input, unordered output and process-specific addresses.
All four quoted ID examples now keep the long ID as text. Two still
differ because Perl rounds a separate unquoted integer. The reviewer
did not test remote services, capture, live process lists, feeds,
graphs, large files, timing or other platforms.

### Fifty-third independent review

A new reviewer compared
[969c4e6](https://github.com/benbernard/RecordStream/tree/969c4e6d15aeca766a32db4c96b908399bd7a278)
(SHA-256 `8b432e8094d6e09493c47f974aebbb6a77d976439ac654d981d2ebfdb576992d`,
seed 38680930) with Perl and TypeScript in 397 initial cases and 80
follow-ups. Two invalid argument probes failed in the wrapper. The
other 475 ran in Rust, including 95 with a Perl snippet worker.
There were 152 native single-expression probes, including failures.
No probe timed out. The reviewer counted 411 TypeScript differences
excluding diagnostics and field order and adapted the TS invocation for
Perl snippets and pipeline syntax.

**Two medium findings and no high findings.** Fresh probes confirmed the
round 52 fixes. Twenty-three cases rejected valid flags inside `chain`
or `multiplex`, including `recs-flatten --1 h`. Two pipelines lost a
join match after `max` compared a large integer and a floating-point
number. Five more extrema probes differed in spelling alone.

[6d66218](https://github.com/benbernard/RecordStream/tree/6d662185062e4307fbd6c05abb9b53be2d2a89b1)
applies the standalone option parser to nested commands. Comparing
mixed numbers in `min` and `max` now preserves two forms of a winning
integer. Inside a Perl chain the original integer text remains available
as a key. On a JSON pipe XS writes the floating-point spelling. We only
use that spelling if decoding it recovers the same integer. The tests
exercise both input orders and both ways of connecting the commands.

All 25 medium examples and five related extrema examples now match.
The broader suite also caught a regression in a small difference between
large counters. Subtracting `1e18` from `1000000000000000002` must yield
the exact integer `2`. The reverse order must yield `-2`. Both are tested.

Of 143 disagreements, **32 matched exactly, 44 were intended and 67 remain
open**. The latter include 57 diagnostic wording differences, one missing
warning, seven numeric spelling differences, one NaN sort position and
one pipeline where the upstream writer's exit status varies with timing.
Perl treats ambiguous `flatten -d` as a file argument and the new reader
does too. Intended differences include exact arithmetic, Unicode, process
addresses and reading file names with leading or trailing spaces literally.
The reviewer did not exercise database servers, capture, live process lists,
feeds, graphs, XML content, large files, performance or other platforms.

### Fifty-fourth independent review

A new reviewer ran 400 initial comparisons and 79 follow-ups against
[6d66218](https://github.com/benbernard/RecordStream/tree/6d662185062e4307fbd6c05abb9b53be2d2a89b1)
(SHA-256 `a12bc08409cad16ab2bbd075d54c0fe51fea2615a4f48d894d0e818f17be1896`,
seed 40803026). All 479 reported Rust, 111 also used a Perl worker and
none timed out. The 127 standalone native expressions included 12 errors.
The reviewer counted 399 TypeScript differences excluding diagnostics
and field order. Three early TypeScript smoke probes used the wrong
wrapper syntax (`s/5`, `s/6`, `s/8`) and do not establish a TS difference.

**One medium finding, no high findings.** The two previous medium
findings passed fresh probes. In 18 new examples, reversing a comparison,
using two fields, dividing or running a custom reducer could change how
XS wrote a large integer. In one pipeline, grouping after division yielded
sums of 0.25 and 5 where Perl gave 3.25 and 2.

[d3dd7cb](https://github.com/benbernard/RecordStream/tree/d3dd7cbe760140c49c335a0155b7c4da5d55a8c4)
tracks the effect of floating arithmetic on either operand, including
when a stored integer reaches a Perl reducer. Division preserves the
original integer spelling when Perl can divide exactly. The tests cover
both operand orders and both built-in and snippet-based reducers.
The broader suite caught a case where grouping a squared integer
after a comparison emitted a number. The fix keeps the original digits
for JSON and preserves Perl’s string type when grouping on that value.
A long numeric string that wins a floating comparison can retain its
quotes. Nested option errors now follow Perl's treatment of unknown
arguments as filenames.

Of 125 disagreements, **24 matched exactly, 30 were intended and 71
remain open**. All 18 medium examples and six quoted extrema now match.
The open cases comprise 66 differences in diagnostic wording, four
whole-number or signed-zero spellings and one NaN sort position. We
preserve significant digits and literal filenames, including `0`, and
reject malformed UTF-8. A downstream command in a shell pipe can still
exit successfully after its producer has rejected a record. In `kd/2`
the consumer printed a count of 1 instead of 3. Check the producer's
status too, for example with Bash's `set -o pipefail`.

### Fifty-fifth independent review

A new reviewer ran 396 initial comparisons and 80 follow-ups against
[d3dd7cb](https://github.com/benbernard/RecordStream/tree/d3dd7cbe760140c49c335a0155b7c4da5d55a8c4)
(SHA-256 `aa810c96ae53e5893531d6766e15861edc738560d60a4cecb9c9a75b43206b51`,
seed 35745185). All 476 reported Rust, 150 also used a Perl worker and
none timed out. Of 109 standalone native expressions, 12 returned errors.
The reviewer counted 381 TypeScript differences ignoring diagnostics
and field order. The counts include invalid probes. In particular, 41
cases in set A and one smoke case used an invalid aggregator separator.
Most were repeated with corrected arguments.

**One medium finding, no high findings.** The round 54 examples passed.
In 26 other cases, Perl and Rust differed on when a number acquired a
second representation. In `ke/1`, two records with the same integer key
`7000000000000000` and weights 1 and 10 survived `grep '{{v}} < {{u}}'`.
A pipe into `collate -k u -a ct -a sum,w` produced separate groups instead
of a sum of 11 because only one instance of the key became `7e+15`.

[4270632](https://github.com/benbernard/RecordStream/tree/4270632324c58394e86db6436b550620d284335f)
distinguishes whole floating operands below 2^53 from fractional and
larger operands. It accounts for overflow in multiplication and waits
for the result of a nested expression before converting a field on
its left. The regression tests group after multiplication, division
and comparison with a quotient, in both input orders. When a shell
stage cannot start, the reader now attempts to decode the preceding
output as records. This prevents an invalid pipeline from printing
the entire table.

Of 151 disagreements, **28 matched exactly, 36 were intended and 87
remain open**. All 26 medium examples and two number spellings match.
The open cases include 84 diagnostic text differences, two missing
warnings and one whole-number spelling in a Perl snippet. We open
`>out` as a literal filename. In `c/8`, inserting an earlier `7e18`
record changed Perl's grouping of `2e15` after a comparison with 12.
The native result stays the same for those records in either order.

### Fifty-sixth independent review

A new reviewer ran 399 initial comparisons and 78 follow-ups against
[4270632](https://github.com/benbernard/RecordStream/tree/4270632324c58394e86db6436b550620d284335f)
(SHA-256 `10a5e1259aa14639aebc462d5b5f76bf55010d5f93fc6eb9a462425e95e8e6b1`,
seed 73471333). All 477 reported Rust, 131 also used a Perl worker and
none timed out. The 105 standalone native expressions included 99
distinct argument lists and ten error exits. The reviewer recorded 412
TypeScript differences, including rejected wrapper options. In particular,
TS `substream` rejects `--lang` and TS `annotate` takes `--keys`.

**One high finding, no medium findings.** The previous medium finding
did not recur in 25 new chains. In 16 cases an `annotate` followed by
`substream` silently changed or dropped rows. In `kf/1`, after CSV input
and annotation, an end predicate comparing points to 90 changed later
rows from the same team. Totals were 30 and 40 instead of 105 and 65.

[1bdac93](https://github.com/benbernard/RecordStream/tree/1bdac93c610c9951a6e253b93571094cd4186c13)
uses the same tied-record reads for native substream predicates and
filters. Converting a numeric string for a comparison no longer records
an assignment for the rest of the group. A buffered consumer can still
observe the end predicate's effects on ordinary records. Tests include
both predicate boundaries, an intermediate filter, a per-group limit,
CSV totals, missing timestamps, empty selectors and named input errors.

The reviewer's TS invocation failed on the high finding. In a separate
replay with the corrected flags, all three engines produced red 105
(three rows) and blue 65 (two rows). TypeScript wrote the object fields
in a different order. All 16 high examples now match Perl. The fixes
also cover both trailing-comma examples, all three extra null timestamps,
two delayed numeric conversions and the named-file error status.
The error text for that last case still differs.

Of 150 differences, **23 matched exactly, 31 were intended and 96
remain open**. These include 86 differences in diagnostic text, nine
whole-number spellings and one closed-pipe status. In the latter case,
a small producer can finish before the reader closes its pipe. The
debug replay returned 141 like Perl. The release replay returned 0.
Both emitted the same three lines.

### Fifty-seventh independent review

A fresh, read-only Claude session found **no high or medium issue** in
475 black-box comparisons of [1bdac93](https://github.com/benbernard/RecordStream/tree/1bdac93c610c9951a6e253b93571094cd4186c13)
against Perl and TypeScript. The executable's SHA-256 was
`95d3ad4d05814cffbe38f65c403a741fd2f14c11c09c57db39db067bc7bd4747`
before and after testing. Seed 66923915 produced 395 initial cases and
80 follow-ups. Every native trace identified Rust. Of those, 127 also
used a Perl snippet worker. The 183 single-command native snippet probes
covered 178 distinct argument lists and included 21 error exits.

The earlier record overwrite did not recur in 50 fresh chains containing
`annotate` and `substream`. Forty-seven matched Perl exactly. Three
differed in quoting or number spelling. Of 13 large-number grouping
checks, ten matched, two kept exact digits lost by Perl and one differed
in spelling. The reviewer found five low-severity issues.

| Area | Observed difference |
|---|---|
| Number spelling | Seven probes printed an integral value differently, such as `58` versus `58.0` for `collate -a max,b`. |
| JSON type | Three numeric reads changed whether a value was quoted, including `"50"` in a multiplexed substream. |
| Table layout | In three cases, `toptable` after `annotate --keys g` omitted Perl's empty leading column when every row lacked `g`. |
| Domain expressions | Native accepted a single-quoted string in `<<{{g}} . 'k'>>` where Perl exited 1. |
| Diagnostics | The reviewer counted 45 diagnostic-only differences. Division and modulus errors can omit the input line number. |

Fourteen malformed UTF-8 probes confirmed the deliberate stop on invalid
bytes. Earlier records may already be visible. In `57/kb/21`, a downstream
`collate -a sum,a` printed 5 instead of 14 after the producer failed.
Use `set -o pipefail` in Bash and discard output on failure. A shell
checking only the last stage can report success for a partial total.

The reviewer saved 107 differences. The ledger adds three stderr line
number differences omitted during comparison. **45 are intended and 65
remain open**. The open rows cover 14 spelling, type, layout or quoting
cases, 47 diagnostic text differences, two invalid command lines and two
modulus errors returning 255 where Perl returned 34. One of the reviewer's
45 diagnostic differences was an intentional Unicode warning difference.

TypeScript differed from Perl in 343 probes even when ignoring stderr
and field order. The wrapper removed command prefixes in TS chains and
selected Perl snippets where supported. Some TS stages still interpreted
code as JavaScript. Several invalid invocations tested error behavior
only. This round included a SQLite round trip. It did not exercise remote
databases, packet capture, process listings, feeds, images, large files,
performance or other operating systems.

The separate regression rerun used the same executable. Both versions of
Cpanel::JSON::XS (4.37 and 4.40) passed 1,673 fuzz cases each. JSON::PP
and JSON::XS passed 1,618 each. The four runs share fixtures and include
explicitly tested exceptions. The main and driver checks reproduced the
[coverage report](coverage.md) and all 46 stream checks passed.
The [follow-up measurements](performance.md#follow-up-measurements)
identify worker costs and include the same binary's 1 GB and 10 GB runs.

### Perl 5.38 arithmetic follow-up

The [first CI run after review 57](https://github.com/benbernard/RecordStream/actions/runs/52565230350)
found three differences in the round 51 and 52 regressions. A separate
Ubuntu 24.04 environment reproduced all three with Perl 5.38.2, both
with JSON::XS 4.04 and with Cpanel::JSON::XS 4.37. They concern the
[existing rule for whole decimal results](#number-literals).

* Summing `4e18`, `1e18`, `2500000000000000000` and `"3e18"` in that
  order produced `10500000000000000000` with a mean of
  `2625000000000000000`. Reversing the records gave `1.05e+19` and
  `2.625e+18`. The numerical values are equal.
* Given `1e18`, `3e18`, `5.5e18` and `6e18`, Perl 5.38.2 emitted the
  first delta as `2000000000000000000`. Joining the computed deltas to
  `2e18`, `2.5e18` and `5e17` dropped that first match. A control with
  `1e18`, `3e18`, `5e18` and `7e18` gave three equal differences.
  Perl wrote the first as an integer and the other two as `2e+18`,
  again dropping the first match.

These are **intended arithmetic differences**. Perl 5.40.1 with XS and
the reviewed executable use the exponent spelling consistently and
return all three matches. The [regression checks](../../native/tests/arithmetic.py)
derive expected sums, means, deltas and joined rows with Python Decimal.
The native check requires all three matches and the correct values.
It does not assert that older Perl must lose the first row.

The Ubuntu checks also revealed that Cpanel::JSON::XS 4.37 printed
timestamp variances as `512` and `7680` with Perl 5.38.2 and as
`512.0` and `7680.0` with 5.40.1. **Both values were wrong.** This
supersedes the raw-moment compatibility choice in round 47. Native now
centers large coordinates before squaring. The regression uses population
variance and standard deviation computed from the offsets, under both
input orders at two different epochs. It no longer requires either
Perl spelling or either inaccurate value.

The same environment exposed a separate **JSON type bug** in the Perl
snippet worker. A record containing `[1e18,"1e+18"]` can cross the
JSON::PP transport as two strings on Perl 5.38. The original Perl CLI
kept the first element numeric. The worker now checks the scalar's
original type before sending a wide exponent as a number. This leaves
the quoted value alone. A 100-record regression exercises positive and
negative numbers beside their text equivalents across worker batches.
The check compares the full output directly with Perl.

### Fifty-eighth independent review

A fresh read-only review tested the Linux x86-64 artifact from
[run 52579133032](https://github.com/benbernard/RecordStream/actions/runs/52579133032)
at `1fe49876` against Perl, TypeScript and exact arithmetic. It found
**zero high, one medium and two low issues**. Seed 580417231 produced
410 initial cases and 50 follow-ups, including invalid invocations.
Of 460 comparisons, 88 differed from Perl on output, status or files,
and 67 more differed only on diagnostics. Thirteen new chains did not
reproduce the earlier record overwrite. The review did not exercise
remote services or other platforms.

* **Medium, statistics.** With seven values in eighths added to
  60,000,000, `var` reported 3.918367 instead of 4.244898. Covariance
  was 1.5 instead of 1.384566. The previous origin shift only applied
  beyond a cutoff. The new [accumulator](../../native/src/collate/moments.rs)
  works relative to the first observation in each group and updates
  central moments at every step. It updates the regression residual
  directly and retains the exact direction of a straight line. This
  avoids amplifying slope rounding in the intercept of a translated fit.
* **Low, operand type.** A native expression such as
  `{{x}}={{v}}/2` could turn `"9007199254740993"` in `v` into a JSON
  number. Native arithmetic now reads a temporary operand. The
  [literal tests](../../native/tests/literals.py) check nested and flat
  input, both operands, filters and explicit reassignment.
* **Low, open, error locations.** An arithmetic error or invalid UTF-8
  can lack the input position. A malformed JSON record on line 50 can
  say line 1. The parallel reader reports a chunk error without a
  global line count. Fixing this requires tracking positions across
  buffered and parallel reads.

Two ungraded observations also remain open. Both Perl and native can
apply a downstream edit to a cached annotation twice, and a top-level
array such as `[1]` can become an object with an address-like key.

The [independent arithmetic checks](../../native/tests/moments.py) use
fractions for the original 18 bases, negative and opposite-sign bases,
values straddling zero and integers above 2⁵³. Run
`python3 native/tests/moments.py` after building. It checks 3,014
outputs across 137 groups with both input orders, prefix results and
sliding windows, including standard errors. A one-row prefix has no
correlation or fitted line. The CLI checks require the existing error
exit for both under `--incremental`. See the
[paired throughput comparison](performance.md#streaming-statistics).

### Reading the exploratory ledger

The ledger is separate from the passing regression suite. Each line is
one comparison, so many examples can expose the same bug. A fixed row
matched on replay. An intended difference records the specific exception.
An open bug means the divergence remains, even when it is confined to
warnings, malformed input or an uncommon option combination. A matching
result on a previously nondeterministic probe does not establish that it
will always match. `at_review` and `replay` give the differing dimensions.
`out` is stdout, `fmt` means the JSON parsed equally but differed in bytes,
`rc` is exit status, `warn`, `diagnostic` and `err` describe stderr, and
`files` covers generated files. `errtext` marks differing diagnostic text even when both processes wrote to stderr. The second reviewer compared diagnostic
classes. The first replay compared diagnostic presence.

This snapshot replays the small fixtures and stream tests from
reviews two and four through nine on [0daf28f](https://github.com/benbernard/RecordStream/tree/0daf28f5cf7b8b74bff9a140f327018c6de10adf).
Reviews ten through fifty-five were replayed on `a4bb344`, `101edf1`,
`72326c7`, `a592fda`, `78bd2a7`, `33aa15a`, `c30d2a6`, `a0248a8`, `14fec1b`,
`6d80a3b`, `742fed3`, `e393de4`, `3d49b0c`, `d14984a`, `0836eab`, `3ded2e2`, `adf76ea`, `ca0592c`, `0c4b62c`, `bfaf314`, `b86da9a`, `a5c0929`, `c9e87f5`, `aedd513`, `0cfb7eb`, `34f135c`, `aa6fd4d`, `8376d97`, `732465a`, `001f91f`, `35a9749`, `f564133`, `b9e0c60`, `8c1d696`, `6e0119f`, `04cc3c6`, `3def844`, `ffc46bd`, `6e7e168`, `1f00b84`, `279c059`, `15a6cac`, `969c4e6`, `6d66218`, `d3dd7cb` and `4270632` respectively.
Reviews 56 and 57 both used `1bdac93` for replay.
The third review's streams were checked on `ef9bf47` and its live checks
on `dcf16a7`. These counts include discrepancies found during replay,
including byte differences omitted by looser comparisons during the reviews.

| Review | Fixed | Intended | Open bug |
|---|---:|---:|---:|
| 1 | 2,365 | 409 | 447 |
| 2 | 3,190 | 553 | 907 |
| 3 | 279 | 251 | 70 |
| 4 | 141 | 142 | 37 |
| 5 | 81 | 99 | 20 |
| 6 | 56 | 81 | 20 |
| 7 | 72 | 159 | 17 |
| 8 | 74 | 87 | 43 |
| 9 | 136 | 171 | 425 |
| 10 | 35 | 39 | 265 |
| 11 | 47 | 27 | 119 |
| 12 | 26 | 40 | 80 |
| 13 | 54 | 20 | 86 |
| 14 | 55 | 38 | 99 |
| 15 | 39 | 34 | 91 |
| 16 | 22 | 50 | 66 |
| 17 | 47 | 97 | 70 |
| 18 | 41 | 51 | 99 |
| 19 | 46 | 55 | 92 |
| 20 | 45 | 91 | 73 |
| 21 | 31 | 82 | 76 |
| 22 | 6 | 75 | 122 |
| 23 | 15 | 38 | 76 |
| 24 | 19 | 64 | 79 |
| 25 | 33 | 38 | 85 |
| 26 | 36 | 29 | 89 |
| 27 | 42 | 42 | 81 |
| 28 | 39 | 40 | 122 |
| 29 | 23 | 55 | 126 |
| 30 | 30 | 63 | 72 |
| 31 | 34 | 42 | 107 |
| 32 | 30 | 54 | 81 |
| 33 | 31 | 40 | 100 |
| 34 | 51 | 53 | 112 |
| 35 | 30 | 54 | 97 |
| 36 | 26 | 44 | 101 |
| 37 | 43 | 92 | 76 |
| 38 | 45 | 66 | 68 |
| 39 | 48 | 27 | 86 |
| 40 | 40 | 29 | 87 |
| 41 | 59 | 37 | 96 |
| 42 | 45 | 41 | 93 |
| 43 | 34 | 34 | 49 |
| 44 | 45 | 47 | 77 |
| 45 | 30 | 35 | 64 |
| 46 | 21 | 36 | 48 |
| 47 | 36 | 38 | 109 |
| 48 | 31 | 31 | 85 |
| 49 | 31 | 45 | 93 |
| 50 | 32 | 34 | 81 |
| 51 | 24 | 48 | 107 |
| 52 | 38 | 55 | 58 |
| 53 | 32 | 44 | 67 |
| 54 | 24 | 30 | 71 |
| 55 | 28 | 36 | 87 |
| 56 | 23 | 31 | 96 |
| 57 | 0 | 45 | 65 |

The separate [TypeScript comparison index](results/exploratory-ts.csv.gz)
lists saved differences between TypeScript and Perl, including probes
where Rust matched Perl. It records the arguments and differing dimensions
at review time. Perl remains the reference for the default interface.
For example, the same snippet text can be valid Perl and invalid default
JavaScript. These observations do not count as native failures. No
complete per-case TypeScript capture survives from review one. Cases
without a TypeScript comparison are omitted. Stream comparisons use saved
digests and diagnostic presence where available, with one entry per
original probe even when multiple transport modes were replayed.

The [input archive](results/exploratory.jsonl.gz) contains synthetic
arguments and input fixtures without local paths or captured process data.
Large streams use the [original seeded generation order](../../native/tests/exploratory_streams.py).
Use the following commands to check the index, inspect arguments, or write
input. The reader never executes the saved programs.

```sh
python3 native/tests/exploratory.py
python3 native/tests/exploratory.py 1/xs1/782
python3 native/tests/exploratory.py 1/xs1/782 --stdin
python3 native/tests/exploratory.py 2/big/s1/0 --stdin > sample.jsonl
python3 native/tests/exploratory.py 4/s/34/pipe --stdin > stream.jsonl
python3 native/tests/exploratory.py 5/g77/10 --file s.json > s.json
python3 native/tests/exploratory.py 6/g4242/25 --file scalar.jsonl > scalar.jsonl
```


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
* XS string context uses 15 significant digits for floating-point fields,
  even if their decimal digits represent an exact integer above 2⁵³.
  For example, CSV and join keys use `1.71234567811122e+18` for
  `1.712345678111221e18`. Bare integer keys retain all their digits.
  A computed float remains a float across in-memory stages. An integral
  result of an expression, sum or mean with a wide decimal operand keeps
  the exponent form if the 15-digit spelling preserves its exact value.
  For example, `1e18 * 2` yields `2e+18` and `1e18 + 1` yields
  `1000000000000000001`. Plain `eval` of a field uses Perl XS as its
  text oracle, separately from the exact arithmetic checks.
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
TS exits 0 and Rust receives SIGPIPE on Unix, with empty stderr. The
shell reports 141 and a waiting parent can see the signal directly. The
test covers ten closed readers and nine writers held open, including an
interpreter-backed transform and a chain. Two checks cover invalid or truncated UTF-8 after a complete JSON array.
Three further cases place invalid UTF-8 after 600,000 valid lines. File arguments, redirects and pipes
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
`vim`. It receives a private, disposable copy of the selected stage's
records or rendered text. Closing the editor restores the Explorer
screen and removes the copy. The original input stays unchanged.

The native builder includes the active file, explicit snippet language
and enabled fork prefix in exported pipelines. The chain command uses
`recs-` names to select native stages. Some commands, including `tochart`,
need the pipe script. The [tmux suite](../explorer/testing.md) reads back
the actual copy requests from a detached server, runs the resulting
commands in Bash and compares stdout byte for byte with the selected
pipeline's final output.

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
