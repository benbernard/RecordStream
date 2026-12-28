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
