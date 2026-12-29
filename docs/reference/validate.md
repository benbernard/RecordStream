# validate

Check required string, int, number, bool, array, object and null fields.

## Synopsis

```bash
recs validate --schema <key:type,...> [options] [files...]
```

## Description

Check required string, int, number, bool, array, object and null fields. Stop on invalid records unless an errors field or reject file is given.

## Options

| Flag | Description |
|------|-------------|
| `--schema` / `--key` / `-k` `<key:type,...>` | Append required key specs and types. |
| `--coerce` `<keys>` | Convert named fields from strings when possible. |
| `--errors-key` `<field>` | Attach violations in schema order. |
| `--rejects` `<file>` | Write invalid records to a new JSONL file. |

## Examples

### Collect all issues
```bash
recs validate --schema id:string,qty:int --errors-key issues
```

### Convert quantities
```bash
recs validate --schema id:string,qty:int --coerce qty
```

## See Also

- [assert](./assert)
