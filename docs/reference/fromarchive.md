# fromarchive

Read UTF-8 records from ZIP or tar without extracting paths.

## Synopsis

```bash
recs fromarchive [options] ARCHIVE
```

## Description

Read UTF-8 records from ZIP or tar without extracting paths. Use --header with CSV. Bound decompression across all members, including skipped entries. Never recurse into nested archives.

## Options

| Flag | Description |
|------|-------------|
| `--match` `<pattern>` | Select member paths with * and ? wildcards. |
| `--format` `<format>` | Read jsonl (default) or csv. |
| `--header` | Read column names from each CSV member. |
| `--name-key` `<field>` | Attach the member path. |
| `--row-key` `<field>` | Attach the one-based data row. |
| `--max-bytes` `<N>` | Limit total decompressed bytes (default 67108864). |

## Examples

### Read JSONL files
```bash
recs fromarchive --match '*.jsonl' --name-key file logs.tar
```

### Read CSV files
```bash
recs fromarchive --format csv --header --name-key file daily.zip
```

## See Also

- [fromcsv](./fromcsv)
