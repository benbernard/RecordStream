# toindex

Store full JSON records in SQLite under unique string or safe integer keys.

## Synopsis

```bash
recs toindex -k <key> [--upsert] INDEX
```

## Description

Store full JSON records in SQLite under unique string or safe integer keys. Commit once at EOF. By default require a new index and unique input keys.

## Options

| Flag | Description |
|------|-------------|
| `--key` / `-k` `<key>` | Index by one concrete key spec. |
| `--upsert` | Update a matching index. Last input row wins. |

## Examples

### Build an index
```bash
recs toindex -k sku catalog.idx
```

### Replace matching rows
```bash
recs toindex -k sku --upsert catalog.idx
```

## See Also

- [todb](./todb)
- [fromdb](./fromdb)
