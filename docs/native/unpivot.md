# Unpivot selected columns with decollate

Use the existing one-record-to-many deaggregator interface. An aggregator
would collapse records and a clumper would group them. No grouping is needed.

```text
recs decollate -d unpivot,feb,jan,mar
in   {"id":7,"jan":null,"feb":15}
out  {"id":7,"key":"feb","value":15}
     {"id":7,"key":"jan","value":null}
     {"id":7,"key":"mar"}
```

`--deaggregator` and `-d` accept the same comma form. As with other
deaggregators, separate successive steps with a colon or repeat the flag.
Use `--list-deaggregators` to discover it and `--show-deaggregator unpivot`
for the following help.

```text
Usage: unpivot,[--skip-missing,]<field>[,<field>...]
   Emit key/value rows in field order, removing all selected columns.
   Use literal top-level names. Missing fields omit value unless skipped.
```

Each input record starts a new expansion. Names must be nonempty and
distinct. Commas and colons are separators. Slashes and @ are literal,
so no key-spec expansion or sorting occurs. Output replaces any existing
`key` and `value`, even when the source is named key or value. Values keep
their JSON types. With `-d unpivot,--skip-missing,a,b` absent fields emit
no row and explicit nulls still emit one. Other fields survive unless the
TS or native `--only` option is used. No new domain-language syntax is
introduced. The existing `unhash` still sorts its keys and retains its
source field.
