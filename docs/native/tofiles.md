# Route records to files

This output command owns file handles, validates destinations and publishes
documents. A clumper can group rows, but cannot manage that file lifecycle.
Use the command directly after a shell pipe.

```text
Usage: recs tofiles --by <key> [options] DIRECTORY
  --by, --key, -k <key>    Read the filename stem from a scalar key spec.
  --max-open N             Keep at most N open append handles (default 32).
  --replace-document       Atomically replace one JSON document per row.

recs tofiles --by site logs/
recs tofiles --by sku --replace-document products/
```

The command reads JSON objects from stdin. A missing, null, empty, boolean
or structured key is an error. Use a string or a safe integer. The stem
must start with an ASCII letter or digit, followed by up to 119 ASCII
letters, digits, hyphens or underscores. Reject reserved Windows device
names, path separators, dot segments, and different input keys that would
name the same file on a case-insensitive filesystem. A numeric key and
the corresponding string also collide. Use explicit, non-fuzzy key specs.

Use a trusted local directory whose parent and contents cannot be changed
by another writer during the run. Create it if needed. Reject a symlink as
the final directory, symbolic links or non-regular files at the destination,
and multiply linked files. Never invoke a shell. On Unix, new files are
private to the writer. Existing append files retain their permissions.

Default mode appends one compact JSON object plus LF to each NAME.jsonl
in input order. Eviction closes the least recently used handle. An evicted
file reopens for append. N must be an integer between 1 and 65536.
Document mode writes a temporary file in the same directory, closes it
and renames it over NAME.json. A later row with the same key replaces the
earlier document. Clean up unpublished temporary files on ordinary errors.
Neither mode rolls back earlier records on an error. Empty input creates
no output files. Successful calls print nothing.

The collision table applies within a single invocation. Use the same key
type and case on later runs. A replacement document always gets private
permissions on Unix, including when replacing a more permissive file.
All numbers must be finite. Check that existing append files end with LF
before resuming after an interrupted write. Otherwise the next row appends
directly to the previous fragment. Pass options before the directory.
