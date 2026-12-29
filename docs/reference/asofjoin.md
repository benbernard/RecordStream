# asofjoin

Both inputs must be sorted by nondecreasing numeric time.

## Synopsis

```bash
recs asofjoin --time <key> --field <keys> [options] OBSERVATIONS
```

## Description

Both inputs must be sorted by nondecreasing numeric time. Copy the last matching observation at or before each event, or null when absent or expired. Reject existing target fields and validate even the unused tail. Use safe integers for timestamps and group keys. Use strings for larger identifiers.

## Options

| Flag | Description |
|------|-------------|
| `--time` `<key>` | Numeric timestamp key in both inputs. |
| `--by` / `--key` / `-k` `<key>` | Optional grouping key in both inputs. |
| `--field` / `-f` `<keys>` | Copy top-level fields. Repeat or use commas. |
| `--max-age` `<N>` | Inclusive maximum observation age. |

## Examples

### Join prices by host
```bash
recs asofjoin --time t --by host --field price prices.jsonl
```

### Expire old observations
```bash
recs asofjoin --time t --max-age 2 -f price prices.jsonl
```

## See Also

- [join](./join)
