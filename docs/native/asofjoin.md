# Join ordered events to the last observation

This is a streaming two-input transform. Neither an aggregator nor a
clumper has an independently ordered lookup stream, and a deaggregator
only sees one record at a time.

```text
Usage: recs asofjoin --time <key> --field <keys> [options] OBSERVATIONS
  --time <key>          Numeric timestamp key spec in both inputs.
  --by, --key, -k       Optional scalar grouping key spec in both inputs.
  --field, -f <keys>    Copy these top-level fields. Repeat or use commas.
  --max-age <N>         Maximum age in timestamp units, inclusive.

recs asofjoin --time t --by host --field price prices.jsonl
recs asofjoin --time t --max-age 2 -f price prices.jsonl
```

Place the observation filename last, after all options. In a chain, an
invalid observation at EOF stops downstream in-memory stages before they
publish final aggregates. The usual Perl chain exit rules apply. A shell
stage separates processes, so errors after that boundary can be reported
on stderr without changing the parent process exit status.

Read events on stdin and a local JSONL observation file. Both inputs
must be globally nondecreasing by numeric time. Reject malformed records,
missing or nonnumeric timestamps, and out-of-order rows, including the
unused tail of the observation file. Use safe integer timestamps and numeric group keys for exact
comparisons. Use strings for larger identifiers because numeric comparisons
use double precision. The age limit must be a finite nonnegative JSON number.

For every event consume observations up to and including its timestamp.
Keep the last observation per group and only one lookahead row. Equal-time
observations resolve to the last in file order. An event before the first
match, an expired match, or a missing observation field yields null in
each unmatched destination. Equal age qualifies. Without --by there is
only one group. Group keys are required, non-null strings, numbers or
booleans and retain their type. Time and group paths are concrete key specs.

Emit all events in input order. Requested field names must be distinct,
nonempty top-level names. Never overwrite an existing event field, including
null. Stop at the first error. Previously printed output is not rolled back.

In a native chain, a row sent with `push_output` from a pre-snippet
passes through the remaining stages before the first input row. Later
rows take the same path. Perl can cache an early output destination and
skip later transformations or the join.
See [Intentional differences from Perl](intentional-differences.md).
