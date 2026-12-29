# Build or update a local SQLite index

This sink owns the output database and commits once at end of input.
A clumper or aggregator would split the transaction across groups.
No other command, including join, changes its accepted file formats.

```text
Usage: recs toindex -k <key> [--upsert] INDEX
  --key, -k <key>   Index by one concrete key spec.
  --upsert          Update an existing recs index. Last input row wins.

recs toindex -k sku catalog.idx
recs toindex -k sku --upsert catalog.idx
```

Read JSON objects from stdin. A key must be a nonempty string without NUL
or an integer between -9007199254740991 and 9007199254740991. The string
"7" and the number 7 are distinct. Nested fields and array indices such
as items/#0/id are allowed. No fuzzy lookups or key groups.

Create a new private index by default. Refuse an existing destination or
duplicate key. With --upsert require an existing index with the same key
spec. Replace each matching row, keep the last row for each repeated key,
and leave keys absent from the input untouched. Empty input creates an
empty index or leaves an existing one unchanged. Do not print records.

Commit the whole stream in a single transaction. A bad key, malformed
input, duplicate in create mode or write error rolls back the batch. Publish
a new index only after a successful commit. Use a trusted local directory
and a regular database file. Reject symlinks and multiply linked index
files. An abrupt process termination can leave a private staging file.

The index is ordinary SQLite. The recs_index table has one row containing
version 1 and the key_spec. In records, kind is 'string' or 'integer',
key is text and record is the original JSON object stored as text. The
primary key is (kind, key). For example, run the following query in SQLite.

```sql
SELECT record FROM records WHERE kind = 'string' AND key = 'A';
```

Use a shell pipe to feed this sink. TypeScript and native recs require
direct input. The Perl implementation needs DBI and DBD::SQLite.

Key validation uses the decimal input token before floating-point rounding.
The final occurrence of a repeated field wins. Reject invalid Unicode,
more than 127 nested containers, and semicolons in database paths.
Symlinked parent directories are supported. The final component must be
a regular file for updates. Do not run this sink inside multiplex.

Put options before the index path. Every number must be finite in binary64, even when it is outside the key. Array indices contain only decimal digits after #.

An index path must name a file. A trailing directory separator is an error,
including with `--upsert`. Stripping it during path normalization could
create or change a different path from the one requested.
See [Intentional differences from Perl](intentional-differences.md).
