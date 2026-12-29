# Intentional differences from Perl

Commands, arguments, input formats and documented behavior follow Perl.
When Perl versions disagree or a result depends on unrelated earlier rows,
the tests check the correct result directly. The differential reports still
show what each program produced.

* **Numbers and joins.** Whole values within the supported integer range
  keep their digits. Adding 1 to `1e18` yields `1000000000000000001`.
  Equal computed decimal keys keep a consistent spelling. Subtracting
  successive values `1e18, 3e18, 5e18, 7e18` and joining to `2e18`
  returns three matches. Perl 5.38 can drop the first. Ordering the same
  four values differently can also change how Perl prints a sum and mean.
  [The arithmetic tests](../../native/tests/arithmetic.py) use exact decimal
  calculations for these cases.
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

The [review record](review.md) separates intentional behavior from open
bugs. An unexpected type change, missing row or unsupported documented
option remains a bug.
