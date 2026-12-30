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
* **Reading a record.** Reading never changes a record; only an
  assignment does. `{{x}}` on a record without `x` is undefined and adds
  nothing, in a snippet, a key, a join or a sort. Perl added `"x":null`,
  and a nested read such as `{{a/b}}` created `a`. `has_key_spec` says
  whether the field is there and creates nothing. `frommultire` flushes
  the record it has as it is: Perl looked for the field of the matching
  line first, and so flushed `{"x":null}`. A quoted number read
  as a number stays quoted, and a number read as text stays a number, in
  native expressions and in Perl snippets alike. A Perl older than 5.36
  cannot say how a value was made: there the type a field arrived with
  holds while its value does, and a value the snippet stored and then
  read both ways is what Perl's JSON module writes for it, mostly a
  string; a record the
  snippet copied, as in `$r = {%$r}`, is one it stored. A snippet that
  uses a missing field as a container, `@{ {{x}} }`, creates it, which
  is Perl's own doing. An aggregator that
  picks one of the values (`first`, `last`, `min`, `max`, `perc`,
  `percmap`, `array`, `uarray`) hands it back with its type and spelling:
  with an XS JSON module Perl made the largest of `"99.295"` and `3` a
  number. Assigning still creates what it needs: `{{a/b}} = 1` makes `a`.
* **Number spelling.** A number that no command changed is printed as
  the input wrote it: `1.50`, `1E3`, `-0`, `0.1234567890123456789` and a
  30-digit integer all come out as they went in, also when a snippet read
  them. Perl printed `1.5`, `1000`, `0` and `0.123456789012346`, and
  made the long integer a string or an approximation, by which JSON
  module it had. A cell of `tocsv`, `totable`, `tohtml` or `toptable`
  and a column of `todb` show the same spelling: Perl wrote
  `1700000000.123456` to CSV as `1700000000.12346`. A number a command
  computes is printed as Perl prints it, with 15 digits, and so is the
  value of an expression, as in `eval '{{ts}}'`. A Perl snippet works
  with Perl's own numbers, so a number it stores is a computed one, also
  where it copies a field, moves the elements of an array (`shift`,
  `sort`) or rounds a number to the same 15 digits; storing the very
  same number back in its place leaves the spelling. A copy of `1e400`
  is what Perl's JSON module makes of infinity: `1e999` or null, and
  with Cpanel::JSON::XS a copy of an integer of 19 digits that the
  snippet also read as a float has 15 of them. Inside
  a Perl snippet an integer beyond 64 bits is a string of its digits.
  See [what it costs](#cost-of-keeping-spelling).
* **Number keys.** Numbers that are equal are one group in `collate`,
  one join key and one sort position however they are written, and the
  group shows the spelling it met first: `3000000000000000` and `3e15`
  are one group, and so are `1e20` and `100000000000000000000`. Whole
  numbers that differ are two, also beyond 15 digits:
  `1.712345678111220992e18` and `1.712345678111223040e18` are counted
  apart. A float is the number its double holds, as it is in
  arithmetic: the double of `1e23` is not 10 to the 23rd, so `1e23` and
  `100000000000000000000000` are two groups. Perl grouped by the text of each value, so with an XS
  JSON module the integer and the float were two groups, and whole
  floats that agree in their first 15 digits were one. A number with a
  fraction still groups by its first 15 digits, as Perl's does: `0.1 + 0.2`
  and `0.3` are one group.
* **Repeated keys.** In `{"a":1,"a":3}` the last value is kept, as in
  Perl, and the first such record is reported once on standard error:
  `recs: a record has the key "a" more than once`. Perl says nothing.
  The report is the same at every `-j`. Only a run that stops at an
  error may or may not have read as far as that record.
* **Exit status.** A command that could not read one of its inputs ends
  with status 1 after it has processed the others. This covers a
  missing file, a directory, an address that `fromxml` or
  `fromatomfeed` could not fetch, and an option the command does not have,
  such as `sort --revrse -k a file`: Perl takes the word for a file name,
  says `Can't open --revrse` and ends with 0. Native says the same, adds
  that an option must be one the command has, and ends with 1.
* **Field names.** `{{n}}` names the field `n` when the record has it,
  whatever its value. Where `n` was null Perl went on to search for
  another field starting with `n`, so `{{n}} = 1` on
  `{"n":null,"name":"John"}` overwrote `name`.
* **Tables.** `tocsv`, `totable`, `tohtml`, `toprettyprint` and
  `toptable` take a column they chose from the records by its name: a
  field named `a/b` or `@x` is shown under its own heading. Perl read
  the name as a key spec, looked for `b` inside `a` and left the cell
  empty. A key written by the user, `-k a/b`, is a key spec as
  everywhere else, and is the field named `a/b` only where the record
  has nothing at that path. An array or a hash in a cell is written as
  JSON; Perl printed `HASH(0x55d0c8a3)`, and `toptable --records` puts
  the value itself in its records. `totable` shows a field named `#0`,
  which Perl refused as an index. `totable -k a/b` no longer shares the
  lookup of a field named `a-b`. `tohtml` shows a `0`: Perl printed
  `value || ''` and left the cell empty. `todb` stores an array or a
  hash as JSON as well.
* **`grep` context.** `-A`, `-B` and `-C` print each record once, in
  input order. Perl printed a record again for every match whose context
  reached it.
* **`flatten`.** An empty array or hash stays as it is, and a field that
  is not there is left out. A flattened name that the record already has
  is an error naming the field: Perl overwrote that field and dropped
  the empty value. Another `--separator` avoids the clash.
* **Database options.** `todb` and `fromdb` read their options wherever
  they stand before the first input, as the examples in their help write
  them: `todb --dbfile F --table T --drop` writes to `T` and drops it
  first. Perl stopped reading at `--dbfile` or `--type`, took the rest
  for input files and wrote to the table `recs`. An unknown option is an
  error that names it.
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
* **Chain.** `recs chain A | B | C` prints what the same commands print
  when a shell pipe joins them. Each stage has its own snippet
  interpreter, its own guesses for a short field name, and its own
  `$filename` and `$line`: a stage after the first reads the stage
  before it, so its file name is `-`. A stage that names input files
  reads them, and a file it cannot open is an error, as in a pipe. Perl
  ran the stages in one interpreter on shared records. A later stage's
  edit showed up in the records an earlier `annotate` or `collate` had
  kept, a short name such as `{{by}}` resolved in one stage chose the
  field for every other stage, a variable set in one snippet was visible
  in the next, and file names after a later stage were dropped without
  a word. The chain ends at the first stage that fails, with the status
  that command has alone: a wrong aggregator in a later `collate` ends
  with 255 and its own message, where Perl printed the usage of `chain`
  and ended with 1. A number a stage computes reaches the next stage as
  it would be printed, to 15 digits, so a chain and its pipe agree to
  the last digit. A stage that cannot be run, because its command is
  missing or may not be executed, ends the chain with status 1. Perl
  prints `Can't exec` and passes the records on unfiltered with status
  0. `substream` ends once: in Perl a stage inside a chain cannot stop
  its input, so with no `--begin` it passes every record after the end.
  The value of a stage's last option is never an input file.
* **Joins.** `join --accumulate-right` without `--left` prints the
  database records that matched, with the input records accumulated onto
  them. Perl prints nothing.
* **Options.** `multiplex` takes the `--` its usage shows before the
  child command. `recs -V` and `recs -v` print the version. A help option
  is recognized anywhere among the options. `toptable --sort FIELD=nat`
  sorts numerically, `--sort a/b` sorts by the nested field where Perl
  left the rows as they came, an unknown sort type is an error, and a
  true or false value labels its row or column `1` or `0` (`true` or
  `false` with `--ts`).
* **Unreadable files.** A file that cannot be opened is reported and the
  remaining files are read, as for a missing file, and the command then
  ends with status 1: see Exit status above. `tochart`,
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

## Cost of keeping spelling

Keeping a number as written costs one pass over its digits when a record
is read, and a copy of the token for a number that would be printed
otherwise (`1.50`, `1E3`). A decimal of up to 15 digits such as `12.5`
needs no copy. Printing got cheaper in the same change, because a kept
token is written back as it is and other floats are printed from their
shortest digits.

CPU seconds (user plus system, one thread, best of three) on 400,000
records of eight fields, before and after, on four inputs: integers
only, plain decimals, a mix with `1.5e-01` and `3.0`, and every number
written with an exponent. Before is the build with the faster JSON
reader, without this change.

| Command | Integers | Plain decimals | Mixed | Exponents |
| --- | --- | --- | --- | --- |
| `grep '{{a}} > 500'` | 0.13 → 0.14 | 0.16 → 0.14 | 0.17 → 0.14 | 0.16 → 0.16 |
| `sort -k a=n` | 0.26 → 0.25 | 0.40 → 0.35 | 0.39 → 0.34 | 0.40 → 0.36 |
| `xform '{{t}} = {{a}} * {{b}}'` | 0.17 → 0.17 | 0.35 → 0.29 | 0.33 → 0.30 | 0.36 → 0.32 |
| `tocsv -k id,a,b,c` | 0.05 → 0.06 | 0.21 → 0.07 | 0.23 → 0.06 | 0.23 → 0.06 |
| `collate -k k -a sum,a -a max,b -a avg,c` | 0.59 → 0.62 | 0.63 → 0.69 | 0.63 → 0.72 | 0.66 → 0.84 |
| `chain xform \| grep` | 0.58 → 0.61 | 0.60 → 0.71 | 0.60 → 0.71 | 0.63 → 0.77 |
| `chain xform \| sort \| collate` | 2.94 → 2.90 | 3.13 → 3.24 | 3.12 → 3.24 | 3.19 → 3.42 |

A command that prints records is as fast as before or faster, and
`tocsv` three times as fast on decimals, since a cell is the token as it
came. `collate` reads every number and prints few, so it pays for the
tokens without the saving: 5% on integers, up to 27% where every number
has an exponent. A chain now hands each stage what the stage before
would print (see **Chain** above), which costs 5% to 22% for a stage
after a computing one.

Reading without changing costs more in a Perl snippet, where each reply
is checked for a string that was read as a number, a field the
record lacks is created only when it is assigned, and a number of more
than 15 digits is checked for whether the snippet left it alone. For
`xform 'my @p = split /,/, {{s}}; {{m}} = @p + {{a}}'` on 40,000 records
that is 12% to 14% more CPU with JSON::PP alone (7.1 s to 8.0 s), and
38% more where Cpanel::JSON::XS makes the rest of the exchange cheap
(1.85 s to 2.55 s). Where three fields of each record have more than 15
digits, long decimals or integers of 19 digits, it is 19% to 23%
(7.7 s to 9.5 s) and 57% to 62% (1.9 s to 3.1 s). An expression that
runs natively, such as `{{a}} > 500`, never starts Perl and pays none of
it.

The [review record](review.md) separates intentional behavior from open
bugs. An unexpected type change, missing row or unsupported documented
option remains a bug.
