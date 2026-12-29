# decollate

Reverse of collate: takes a single record and produces multiple records using deaggregators.

## Synopsis

```bash
recs decollate [options] [files...]
```

## Description

Reverse of collate: takes a single record and produces multiple records using deaggregators. Decollate records of input into output records.

## Options

| Flag | Description |
|------|-------------|
| `--deaggregator` / `-d` `<deaggregators>` | Deaggregator specification (colon-separated). |
| `--dldeaggregator` / `-D` `<spec>` | Domain language deaggregator specification. Shorthand for specifying deaggregators using the same comma-separated syntax as -d. |
| `--only` / `-o` | Only output deaggregated fields, excluding original record fields. Useful when you only want the expanded data, not the source record. |
| `--list-deaggregators` | List available deaggregators and exit. |
| `--show-deaggregator` `<name>` | Show details of a specific deaggregator and exit. |

## Examples

### Split the 'hosts' field into individual 'host' fields
```bash
recs decollate --deaggregator 'split,hosts,/\s*,\s*/,host'
```

### Decollate and only keep deaggregated fields
```bash
recs decollate --only -d 'unarray,items,item'
```

### Expand a hash field into key-value records
```bash
recs decollate -d 'unhash,data,key,value'
```

### Turn February and January into key/value rows in that order and remove both columns
```bash
recs decollate -d unpivot,feb,jan
```

## See Also

- [collate](./collate)
