# tojsonl

Write JSONL shards and commit the batch by replacing manifest.json.

## Synopsis

```bash
recs tojsonl [options] DIRECTORY
```

## Description

Write JSONL shards and commit the batch by replacing manifest.json.

## Options

| Flag | Description |
|------|-------------|
| `--rows` `<N>` | Rotate after N records (default 100000). |
| `--gzip` | Write gzip-compressed .jsonl.gz files. |
| `--batch-id` `<ID>` | Commit a named batch at most once. Reject changed data. |

## Examples

### Rotate every two rows
```bash
recs tojsonl --rows 2 events/
```

### Commit a compressed batch once
```bash
recs tojsonl --batch-id day7 --gzip events/
```

## See Also

- [tojsonarray](./tojsonarray)
