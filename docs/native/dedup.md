# Keep the first record for each key with collate

Use a clumper. Like `window`, it opens and immediately closes groups as
input arrives. Each first occurrence becomes one group of one record,
so `--no-bucket` emits the original record in input order. A deaggregator
would not have access to earlier records. No new command is needed.

```text
Usage: dedup,<key>[,<previous rows>|memory=<keys>]
   Open a single-record group on first occurrence of a scalar key.
   Use --no-bucket to keep the original row. A number limits history to
   that many preceding input rows. memory=N sets the exact spill limit.

recs collate --no-bucket -c dedup,id
recs collate --no-bucket -c dedup,meta/id,20
recs collate --no-bucket -c dedup,sku,memory=5000
```

Use `--clumper` or `-c` with an explicit key spec. The seen set spans
input files. Exact mode spills to a private temporary database after
100000 distinct keys by default. The memory setting counts keys, not bytes,
and zero spills from the first key. The set remains exact. Temporary files
are removed at stream completion or error.

Window mode uses memory only. Every row advances the window, including
duplicates. Zero passes every record. A limit must be an integer from 0
through 2147483647. A missing key, null, a boolean, a number and a string
are distinct. Use strings for identifiers beyond the safe JavaScript
integer range. Key groups, fuzzy names and structured key values are not
supported. An empty stream produces no groups. Each group can also feed
aggregators. With normal bucket output and no aggregators, it emits {}.

Place dedup after any parent grouping keys, as in
`-k tenant -c dedup,id`. A parent owns its own history. Evicting an
adjacent or size-limited parent drops that history. For spill files the
Perl implementation loads DB_File, while native recs and Bun use SQLite.
None of these temporary databases is intended for reuse.

Each active parent has its own limit and can hold a database descriptor.
Bound the number of live parents with --size when necessary. Perl requires
the optional DB_File module only when spilling. On Unix the database file
is unlinked immediately after opening. On systems without this capability
an abrupt termination may leave private temporary storage behind.

TypeScript stops on invalid dedup keys and storage errors. Existing handling
of malformed JSON and exceptions in other commands is unchanged.

Numeric keys compare by value. Comparisons group with JSON booleans.
Use string keys when the spelling itself identifies a key. See
[Intentional differences from Perl](intentional-differences.md).
