# Publish JSONL shards

`tojsonl` is a sink. Rotation, locking and a final manifest commit span
the entire input stream. No aggregator, clumper or deaggregator owns that
output lifecycle.

```text
Usage: recs tojsonl [options] DIRECTORY
  --rows N         Rotate after N records (default 100000).
  --gzip           Write gzip-compressed .jsonl.gz files.
  --batch-id ID    Commit a named batch at most once.

recs tojsonl --rows 2 events/
recs tojsonl --batch-id day7 --gzip events/
```

Read one UTF-8 JSON object per physical line from stdin. Store the original
bytes, normalizing CRLF, a final bare CR and a missing final newline to LF.
Use the command directly on stdin. In TypeScript and native recs use a shell
pipe to feed this sink, since chain and multiplex cannot preserve raw bytes.
Input must contain Unicode scalar values, finite double-precision numbers
and at most 127 nested containers. Check every token, even for duplicate keys.
Preserve key
order and number spelling. Blank lines and invalid records fail. Print
nothing on success. Row limits range from 1 to 2147483647. Batch IDs
are 1–128 ASCII letters, digits, periods, underscores or hyphens and never
form paths. Empty input creates no shards. An explicitly named empty batch
is committed so that its ID cannot later identify different data.

The directory is local and dedicated to this writer. Use a trusted parent.
On Unix both the manifest and shards are private to the writer (mode 0600
subject to umask). The final directory must not be a symbolic link.
New files are numbered from 0001, padding to at least four digits.
`manifest.json` contains a version and an ordered list of batches. Each
batch has a nullable id, the SHA-256 of the normalized uncompressed input
and an ordered list of shard names and row counts. With an ID, identical
input is a no-op even if output settings differ. Different input fails.
Without an ID each run appends a batch. Existing shards are immutable.

A single writer claims `.recs-lock` by exclusive creation. A concurrent
writer fails. New files use exclusive creation and are invisible to
manifest readers until an atomic rename publishes the new manifest. On
error remove only this invocation's unpublished files. A hard interruption
can leave a lock and unlisted shards. Verify no writer is active, move
unlisted files aside, then remove the stale lock before retrying. Never
remove a listed shard. There is no power-loss durability guarantee.
