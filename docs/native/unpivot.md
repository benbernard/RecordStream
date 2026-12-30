# Unpivot selected columns with decollate

Use the existing one-record-to-many deaggregator interface. An aggregator
would collapse records and a clumper would group them. No grouping is needed.

```text
recs decollate -d unpivot,feb,jan,mar
in   {"id":7,"jan":null,"feb":15}
out  {"id":7,"key":"feb","value":15}
     {"id":7,"key":"jan","value":null}
```

`--deaggregator` and `-d` accept the same comma form. As with other
deaggregators, separate successive steps with a colon or repeat the flag.
Use `--list-deaggregators` to discover it and `--show-deaggregator unpivot`
for the following help.

```text
Usage: unpivot,[--skip-missing,]<field>[,<field>...]
   Emit key/value rows in field order, removing all selected columns.
   Skip absent columns. Existing key or value fields are an error.
```

Each input record starts a new expansion. Names must be nonempty and
distinct. Commas and colons are separators. Slashes and @ are literal,
so no key-spec expansion or sorting occurs. An existing `key` or `value`
field is an error, including explicit nulls. Missing columns emit no row.
Values retain their JSON types. The earlier `--skip-missing` spelling is
also accepted and has the same behavior. Other fields survive unless the
TS CLI or native `--ts` route uses `--only`. No new domain-language syntax
is introduced. The existing `unhash` still sorts its keys and retains its
source field.
