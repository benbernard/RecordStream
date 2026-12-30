# tofiles

Append records by key to local JSONL files or atomically replace JSON documents.

## Synopsis

```bash
recs tofiles --by <key> [options] DIRECTORY
```

## Description

Append records by key to local JSONL files or atomically replace JSON documents.

## Options

| Flag | Description |
|------|-------------|
| `--by` / `--key` / `-k` `<key>` | Read a safe filename stem from this key spec. |
| `--max-open` `<N>` | Keep at most N append handles open (default 32). |
| `--replace-document` | Atomically replace one JSON document per row. |

## Examples

### Append per-site logs
```bash
recs tofiles --by site logs/
```

### Replace product documents
```bash
recs tofiles --by sku --replace-document products/
```

## See Also

- [multiplex](./multiplex)
