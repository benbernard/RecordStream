# Intentional differences from Perl

Commands, arguments, input formats and documented behavior follow Perl.
When Perl versions disagree or a result depends on unrelated earlier rows,
the tests check the correct result directly. The differential reports still
show what each program produced.

* **Version line.** `recs --version` keeps Perl's leading `recs/4.0.25`
  and then names this executable, for example
  `recs/4.0.25 (native, commit 0123456789ab)`. Perl prints its packaging
  there, `(fatpacked)`. A build outside CI prints `(native, local build)`.
* **Thread limit, `-j N` and `--jobs N`.** Every native command accepts
  this option among its own options and uses at most N threads. Perl and
  TypeScript have no such option on any command, and no command of theirs
  has an option that starts with `j`. Perl reads the two words as input
  file names: `recs sort -j 2` warns that it cannot open `-j` and `2`.
  TypeScript rejects an unknown option. In native recs a file that is
  really named `-j` must follow `--` or an operand, where the words are
  never read as the option, and an option's own value is left alone:
  `fromsplit -d -j` still splits on `-j`. `recs help COMMAND` and
  `recs COMMAND --help` end with a three-line note on the option, after the
  text they share with Perl or TypeScript. The output does not depend on N.
  See [multicore.md](multicore.md).
* **Numbers and joins.** Whole values within the supported integer range
  keep their digits. Adding 1 to `1e18` yields `1000000000000000001`.
  Equal computed decimal keys keep a consistent spelling. Subtracting
  successive values `1e18, 3e18, 5e18, 7e18` and joining to `2e18`
  returns three matches. Perl 5.38 can drop the first. Ordering the same
  four values differently can also change how Perl prints a sum and mean.
  A comparison keeps all the digits of integer microseconds. For example,
  `1700000000123456` and `1700000000123458` remain distinct in JSON even
  if Perl prints both as `1.70000000012346e+15`.
  [The arithmetic tests](../../native/tests/arithmetic.py) use exact decimal
  calculations for these cases.
* **[Dedup keys](dedup.md).** A comparison has the same key as the
  corresponding JSON boolean. It never matches the strings `"1"` or `""`.
  Distinct decoded numbers stay distinct even when a Perl decoder or
  formatter rounds both to the same decimal. Equivalent numeric spellings
  such as `1` and `1.0` still match.
* **Arithmetic operands.** Reading a quoted number in a native arithmetic
  expression keeps the original field a string. For example,
  `xform '{{x}}={{v}}/2'` on `{"v":"12"}` leaves `v` quoted and sets
  `x` to a number. Some Perl JSON encoders change the source type.
  An explicit assignment to `v` can still change its type.
* **Comparison operands.** A filter returns its input. `grep '{{v}} > 5'`
  on `{"v":"12"}` prints `{"v":"12"}`. Perl with an XS JSON module marks
  the compared string as a number and prints `{"v":12}`, so every numeric
  filter after `fromcsv` changed the type of the column it tested.
* **Missing values.** A record without the field is not a sample of 0.
  `avg`, `var`, `stddev`, `cov`, `corr` and `linreg` skip it, as `sum`,
  `min`, `max` and `perc` do in Perl too, and `recformin` and `recformax`
  never pick it. For `10, 20` and two records without the field, Perl
  prints an average of `7.5`, below the minimum. A group left with too
  few complete pairs for `corr` or `linreg` gets null. `delta` gives null only
  when a value is missing: from 0 to 5 it is 5, where Perl tested truth
  and printed null. `ct` still counts every record.
* **Group keys.** In `collate`, `multiplex` and `topn` a key written out
  in full, such as `-k n/x`, groups every record, with an empty value
  where the field is missing. Perl takes the key list from the first
  record and drops a nested key that record lacks, which puts the whole
  stream in one group. Fuzzy keys and key groups are still resolved from
  the first record, and the commands that print or rewrite the selected
  fields (`tocsv`, `totable`, `flatten`, `delta`) select as Perl does.
* **CSV quotes.** Blanks between a closing quote and the delimiter are
  padding, as blanks before an opening quote are: `1,"2" ` reads as `2`.
  Text::CSV_XS kept the quote in the value. `--quote ''` turns quoting
  off, so a quote character is ordinary text.
* **Chain.** A stage that cannot be run, because its command is missing
  or may not be executed, ends the chain with status 1. Perl prints
  `Can't exec` and passes the records on unfiltered with status 0. `substream` ends once:
  in Perl a stage inside a chain cannot stop its input, so with no
  `--begin` it passes every record after the end. `flatten` opens a record
  made by `collate -a firstrec`, which Perl sees as an object and not as
  a hash. The value of a stage's last option is never an input file.
* **Joins.** `join --accumulate-right` without `--left` prints the
  database records that matched, with the input records accumulated onto
  them. Perl prints nothing.
* **Options.** `multiplex` takes the `--` its usage shows before the
  child command. `recs -V` and `recs -v` print the version. A help option
  is recognized anywhere among the options. `toptable --sort FIELD=nat`
  sorts numerically, an unknown sort type is an error, and a true or
  false value labels its row or column `1` or `0` (`true` or `false`
  with `--ts`).
* **Unreadable files.** A file that cannot be opened is reported and the
  remaining files are read, as for a missing file. `tochart`,
  `expandjson` and `parsedate` stop at a malformed line with status 1.
  `fromtcpdump` names the file it cannot read and says whether it is
  missing, a pcapng capture, not Ethernet or not a capture. A snippet
  file that cannot be read is named. `fromarchive` reads a tar whose
  first member name starts with `PK`.
* **Dates.** `parsedate` keeps a record whose value it cannot parse,
  reports the value and exits with status 1. TypeScript drops the record
  without a message. It reads ISO dates, the common English and US
  forms with or without a time and zone, `Dec 2024` as the first of the
  month and `12/25/24` as 2024. A year is always the four digits written
  in the text, apart from that two-digit US form.
* **JavaScript snippets.** A snippet can declare `d`, `i`, `A`, `B`,
  `filename`, `$a` and `$b`, and can end in a `//` comment. With `--ts`,
  `grep` passes on the record as its snippet left it, with every number
  the snippet did not change exactly as it was read, `xform` keeps the
  record when the snippet returns a number, string or boolean, and
  `{{n}}` names the field `n` even when its value is null.
* **XML.** `fromxml` reads a document with an external DTD without
  fetching it, and resolves internal entities in attributes.
  `fromatomfeed` follows a relative next link and finishes one feed
  before the next argument, and resolves a link against the address a
  redirect led to. Only a feed that is itself a local file can name a
  local file: a remote feed and a feed read from a pipe cannot.
* **Packets.** `fromtcpdump` writes microseconds with six digits,
  `1294004869.088858`. Perl omits the padding and prints `.88858`, a
  later time. A truncated, fragmented or unknown packet is reported at
  the deepest layer that could be read, and the capture continues.
* **Statistics.** Adding a common offset must preserve population variance,
  standard deviation, covariance, correlation and regression slope.
  For seconds `1700000001, 1700000002, 1700000004`, variance is `14/9`,
  about `1.55556`. Perl can return `512` from rounded squares. Native
  updates central moments at every offset. The
  [tests](../../native/tests/moments.py) use exact fractions to check the
  result, including regression intercepts and standard errors.
* **Text.** Text operations use Unicode characters and emit valid UTF-8.
  The main text readers stop at malformed UTF-8 with status 2. Earlier
  output can already have been written. In Bash use `set -o pipefail` and
  discard output on failure. See [Unicode behavior](README.md#unicode).
* **[Index paths](toindex.md).** A trailing directory separator is an
  error for both index creation and updates. Older path normalization
  could strip it and write to a file the caller did not name.
* **Incidental process state.** Hash iteration order, memory addresses and
  stale operating-system errors vary between invocations. Native uses
  deterministic choices for tied modes and unmatched keys, and treats
  filenames literally. An input named `>odd` is read as a file, never
  interpreted as a request to truncate `odd`.
* **[Chain output before input](asofjoin.md).** Records emitted with
  `push_output` in a pre-snippet pass through subsequent stages, as do
  ordinary input records. Perl can cache an early output destination and
  bypass the remaining transformations or a join.

The [review record](review.md) separates intentional behavior from open
bugs. An unexpected type change, missing row or unsupported documented
option remains a bug.
