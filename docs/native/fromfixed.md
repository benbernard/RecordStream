# Read fixed-width UTF-8 exports

`fromfixed` is an input command. Aggregators, clumpers and deaggregators
receive records after parsing, too late to recover byte boundaries or padding.

```text
Usage: recs fromfixed --fields name:width[:int][,...] [options] [files...]

  --fields, --key, -k SPEC   Append fields in input order. Repeatable.
  --chars                    Count Unicode code points instead of bytes.
  --no-trim                  Preserve ASCII space and tab padding on strings.
  --help-keyspecs            Show the recs key specification syntax.

recs fromfixed -k id:3,city:4
007Lima   -> {"city":"Lima","id":"007"}

recs fromfixed --chars --fields city:2,qty:3:int
東京007   -> {"city":"東京","qty":7}
```

With no files, read stdin. Accept LF, CRLF or an unterminated final line.
Skip a leading UTF-8 BOM. Each line must match the schema exactly, including
blank lines. Fail on the first short or long row, invalid UTF-8, split
character or invalid integer. Earlier complete records remain on stdout.
Widths are positive decimal integers up to 2147483647. Character mode counts
combining marks separately and treats a supplementary character as one.

Destinations support object paths and zero-based array steps such as
`person/city` and `items/#0`. Use distinct, non-overlapping paths. Fuzzy
names, empty components, unsafe JavaScript property names and array
indices over 100000 are invalid. No key groups. A field defaults to
`string`, preserving leading zeros. `int` accepts an optional sign and
one or more ASCII digits after removing space and tab padding, including
under `--no-trim`. Integers outside ±9007199254740991 are errors so that
the TypeScript result is exact. Empty strings are valid. Empty integers
are errors.

An external shell stage within a TypeScript or native chain buffers its input.
If a later malformed row stops that chain before the stage runs, earlier
rows may not reach the shell command. Use a shell pipeline for streaming.
