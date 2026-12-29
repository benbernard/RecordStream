# Fifteen possible additions to recs

These are proposals. None of the proposed commands or extensions is implemented.
I checked the names against the [Perl inventory](../../native/options.tsv) and
the [TS operation directories](../../src/operations). The first three I
would try are **fromparquet**, **toparquet** and the **dedup clumper**.
Together they let someone inspect a large export, clean it and keep a smaller, typed copy
without loading the whole dataset into memory.

The first group covers sinks, meaning commands that write results. If
“sync” means keeping a destination up to date, the second example of each
sink shows a synchronization operation. These modes need explicit conflict
and retry rules. None should implicitly delete unmentioned rows.

Each example shows the proposed invocation, sample input and expected output.
A slash between JSON objects on a line separates records. File examples
describe logical contents or show hex bytes. Sizes estimate the work for
one developer, including tests, docs and portable builds. **XS** means
1–2 days, **S** 2–4 days, **M** 1–2 weeks and **L** 3–5 weeks. Cross-platform testing of
new file formats and recovery from interrupted writes are the biggest
sources of uncertainty.

## Five sinks

### 1. toparquet · L

Save a JSON stream as typed, compressed row groups for repeated queries.
CSV has no schema, and loading a database is unnecessary for a portable
archive. Start with explicit schemas or bounded inference and report a
later type conflict with its row number. For partition replacement, stage
complete new partitions and commit via an atomic manifest update.

```text
recs toparquet --schema 'id:i64,ms:f64' times.parquet
in   {"id":7,"ms":1.5}
out  times.parquet, one row group, id=7 and ms=1.5

recs toparquet --partition day --replace-partitions archive/
in   {"day":"Mon","id":8} / {"day":"Mon","id":9}
out  Mon now contains IDs 8 and 9. Existing Tue data is unchanged.
```

### 2. toarrow · M

Write Arrow IPC batches for programs that consume columns directly.
`tojsonarray` still requires each consumer to parse every number and
string. A file mode could publish a complete replacement snapshot after
validating the final batch. A pipe needs no seek or footer in stream mode.

```text
recs toarrow --stream --batch-rows 2
in   {"x":1} / {"x":2} / {"x":3}
out  IPC stream with column x and batches [1,2] and [3]

recs toarrow --replace snapshot.arrow
in   {"sku":"B","qty":5}
out  snapshot.arrow now contains one row, sku=B and qty=5
```

### 3. tojsonl · M

Write rotated, optionally compressed JSONL shards with a manifest. Shell
redirection cannot coordinate record boundaries, retries and atomic
publication across several files. Allow a batch ID to make resubmitting
the same data harmless. Reject reuse of an ID with different data.

```text
recs tojsonl --rows 2 events/
in   {"i":1} / {"i":2} / {"i":3}
out  0001.jsonl contains rows 1 and 2. 0002.jsonl contains row 3.

recs tojsonl --batch-id day7 events/
in   {"i":4} submitted twice in separate calls
out  one committed day7 shard with {"i":4}, one manifest entry
```

### 4. toindex · L

Build a local disk-backed lookup index for repeat joins and updates.
The current join must build its lookup from records again. A named index
could enforce a unique key, store the original row and support atomic
upserts without rewriting a large JSONL file. Keep the first format
simple enough to query with an ordinary SQLite client.

```text
recs toindex -k sku catalog.idx
in   {"sku":"A","qty":1} / {"sku":"B","qty":2}
out  index keys A and B map to their respective full rows

recs toindex -k sku --upsert catalog.idx
in   {"sku":"A","qty":9}
out  A maps to {"sku":"A","qty":9}. B still has qty=2.
```

### 5. tofiles · M

Route records to safe local filenames without running a shell or keeping
one process and file handle per key. Multiplex can group by a field, but
a file writer can bound open handles and atomically replace each logical
document. Reject path traversal, collisions and symlink escapes.

```text
recs tofiles --by site logs/
in   {"site":"a","v":1} / {"site":"b","v":2}
out  logs/a.jsonl holds the first row. logs/b.jsonl holds the second.

recs tofiles --by sku --replace-document products/
in   {"sku":"A","qty":8}
out  products/A.json now holds {"sku":"A","qty":8}
```

## Five sources

### 6. fromparquet · L

Read only requested columns and skip irrelevant row groups using metadata.
`fromdb` requires a database and `fromcsv` must scan every field. Start
with local files and a documented conversion for decimals, timestamps,
nested columns and nulls. Keep residual filtering correct even when
statistics are missing or incomplete.

```text
recs fromparquet -k id,ms times.parquet
in   columns id=[7], ms=[1.5], text=["ok"]
out  {"id":7,"ms":1.5}

recs fromparquet --where 'ms > 10' -k id times.parquet
in   columns id=[7,8], ms=[1.5,12.5]
out  {"id":8}
```

### 7. fromarrow · M

Consume an IPC stream or a seekable file, expanding dictionary-encoded
values while keeping a single batch in memory. Existing spreadsheet and
JSON readers cannot recover Arrow schemas, null masks or batch boundaries.

```text
recs fromarrow --stream
in   IPC batch, id=[1,2] and ok=[true,null]
out  {"id":1,"ok":true} / {"id":2,"ok":null}

recs fromarrow -k city places.arrow
in   dictionary=["Rome","Lima"], city indices=[1,0], id=[8,9]
out  {"city":"Lima"} / {"city":"Rome"}
```

### 8. fromlogfmt · S

Read one structured log event per line, including quoted spaces, escaped
quotes, empty values and repeated keys. Splitting on spaces breaks quoted
messages, and a fixed regex assumes a field order. Keep values as strings
by default to preserve request IDs. An optional array policy collects
duplicate keys in arrival order.

```text
recs fromlogfmt requests.log
in   id=0007 level=warn msg="upstream timed out" elapsed=2.50
out  {"elapsed":"2.50","id":"0007","level":"warn","msg":"upstream timed out"}

recs fromlogfmt --duplicates array
in   service=api tag=retry tag=slow detail=""
out  {"detail":"","service":"api","tag":["retry","slow"]}
```

### 9. fromfixed · S

Parse fixed-width exports by byte offset or character position. A regex
can approximate one schema, but leaves trimming, character boundaries,
short rows and numeric conversion to the user. Keep leading zeros unless
the schema requests numeric conversion.

```text
recs fromfixed --fields 'id:3,city:4'
in   007Lima
out  {"city":"Lima","id":"007"}

recs fromfixed --chars --fields 'city:2,qty:3:int'
in   東京007
out  {"city":"東京","qty":7}
```

### 10. fromarchive · M

Stream selected entries from ZIP or tar archives while retaining entry
names and row numbers. `fromcsv` handles files and stdin but loses entry
identity when a shell concatenates several members. Do not extract paths
to disk. Bound decompressed bytes and reject recursive archives by default.

```text
recs fromarchive --match '*.jsonl' --name-key file logs.tar
in   a.jsonl contains {"v":1}, README contains prose
out  {"file":"a.jsonl","v":1}

recs fromarchive --format csv --header --name-key file daily.zip
in   e.csv has header id and row 7, w.csv has header id and row 8
out  {"file":"e.csv","id":"7"} / {"file":"w.csv","id":"8"}
```

## Five transforms

Three fit existing extension points. A clumper can choose which records
enter each group, and a deaggregator can expand one record into several.
The five sources and five sinks above handle external formats, storage or
publication. The two remaining transforms need a second ordered input or
a separate stream of rejected records. None needs a new aggregate value.

### 11. dedup clumper for collate · M

Open and immediately close a one-record group for the first occurrence of
each key. With `--no-bucket`, this emits the original rows in input order.
Keep an exact disk-backed set beyond a memory limit. An optional final
argument limits the lookup to that many preceding input rows. Most of
the work is in spilling the set and testing eviction.

```text
recs collate --no-bucket -c dedup,id
in   {"id":7,"v":1} / {"id":7,"v":2} / {"id":8,"v":3}
out  {"id":7,"v":1} / {"id":8,"v":3}

recs collate --no-bucket -c dedup,id,1
in   {"id":1} / {"id":2} / {"id":1}
out  {"id":1} / {"id":2} / {"id":1}
```

### 12. asofjoin · M

Join each event to the most recent preceding observation in time order,
optionally by instrument or host. Ordinary join uses equality and cannot
express a time tolerance. Validate monotonic timestamps and retain only
the current observation for each active key.

```text
recs asofjoin --time t --by host --field price prices.jsonl
in   prices has {"host":"a","t":2,"price":6}, event is {"host":"a","t":3}
out  {"host":"a","price":6,"t":3}

recs asofjoin --time t --max-age 2 --field price prices.jsonl
in   prices has {"t":2,"price":6}, event is {"t":9}
out  {"price":null,"t":9}
```

### 13. validate · M

Check a declared schema and attach structured errors or split rejected
records to a separate output. Assert can stop at a failed expression but
does not collect field-level violations across an import. Keep coercion
opt-in so that identifier strings survive.

```text
recs validate --schema 'id:string,qty:int' --errors-key issues
in   {"id":"007","qty":"3"}
out  {"id":"007","issues":["qty must be int"],"qty":"3"}

recs validate --schema 'id:string,qty:int' --coerce qty
in   {"id":"007","qty":"3"}
out  {"id":"007","qty":3}
```

### 14. unpivot deaggregator for decollate · XS

Emit one key/value row for each selected top-level column in the order
given. Remove all selected columns from each row and keep the other fields.
Skip absent columns, retain explicit nulls and reject collisions with
existing `key` or `value` fields. Reuse the existing parser and expansion
loop. Test removal specifically because decollate normally merges each
result back into the source row.

```text
recs decollate -d unpivot,feb,jan
in   {"id":7,"jan":12,"feb":15}
out  {"id":7,"key":"feb","value":15} / {"id":7,"key":"jan","value":12}

recs decollate -d unpivot,a,b
in   {"a":null}
out  {"key":"a","value":null}
```

### 15. session clumper for collate · S

Within each key, start a new group when the gap between consecutive
timestamps exceeds the threshold. An equal gap stays in the same session.
Check time order per key and number sessions from one. The optional last
argument names the session field. Existing aggregators can then count
events or summarize the values within each session.

```text
recs collate -k user -c session,t,5 -a events=count
in   {"user":"a","t":1} / {"user":"a","t":6} / {"user":"a","t":12}
out  {"events":2,"session":1,"user":"a"} / {"events":1,"session":2,"user":"a"}

recs collate -k user -c session,t,5,visit -a last=last,t
in   {"user":"a","t":1} / {"user":"a","t":3}
out  {"last":3,"user":"a","visit":1}
```
