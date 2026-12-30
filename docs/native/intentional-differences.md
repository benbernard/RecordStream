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
