# fromfixed

Read one fixed-width record per line.

## Synopsis

```bash
recs fromfixed --fields <spec> [options] [files...]
```

## Description

Read one fixed-width record per line. Require exact widths. Preserve leading zeros unless the field type is int.

## Options

| Flag | Description |
|------|-------------|
| `--fields` / `--key` / `-k` `<spec>` | Append name:width fields separated by commas. Add :int or :string to specify a type. May be repeated. |
| `--chars` | Count Unicode code points instead of UTF-8 bytes. |
| `--no-trim` | Preserve space and tab padding on string fields. |

## Examples

### Read three bytes of ID and four bytes of city
```bash
recs fromfixed --fields id:3,city:4
```

### Count characters and convert the quantity to an integer
```bash
recs fromfixed --chars -k city:2,qty:3:int
```

## See Also

- [fromsplit](./fromsplit)
- [fromcsv](./fromcsv)
