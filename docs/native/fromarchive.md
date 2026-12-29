# Read records from ZIP and tar members

This is a file source. Extension points for aggregation, deaggregation and
clumping receive records only after an input command has parsed them.

```text
Usage: recs fromarchive [options] ARCHIVE
  --match PATTERN     Select member paths with * and ? wildcards.
  --format FORMAT     Read jsonl (default) or csv.
  --header            Use each CSV member's first row as field names.
  --name-key FIELD    Attach the member path under this top-level name.
  --row-key FIELD     Attach the one-based data row within each member.
  --max-bytes N       Limit total decompressed bytes (default 67108864).

recs fromarchive --match '*.jsonl' --name-key file logs.tar
recs fromarchive --format csv --header --name-key file daily.zip
```

Put all options before the archive path. A file source must be the first
stage of a chain. It reads the archive directly and passes each row to
the next stage without reading standard input. It cannot consume a
multiplex group.

Pass one regular local classic ZIP (stored or deflated, without ZIP64) or uncompressed ustar file.
Process regular members in archive order. Directory entries produce no
rows. Names remain literal metadata, including ../ components. No paths are extracted or opened. Wildcards match case-sensitively,
including slashes. The default selects every regular member. Selected
archives inside an archive are errors. There is no recursive mode.

Read UTF-8 JSON objects one per line, or comma-separated CSV with --header
and one physical line per record. A doubled quote escapes a quote in a
quoted CSV field. Reset the header and row count for each member. CSV values
are strings. Require distinct nonempty column names and equal row widths.
Reject invalid input, duplicate metadata fields, and overwriting input fields.
--filename-key refers to the archive itself.

Count bytes from all regular members, including skipped ones. The limit
is a positive integer up to 2147483647. A single member can be buffered
up to that limit. Fail on excess bytes, read errors or unsupported input.
Earlier records can already have reached stdout. Reject encrypted ZIP,
multi-volume archives, symbolic links and special files.

Repeated member names are distinct entries. Process each occurrence in
archive order and include each in the byte limit. CSV preserves U+FEFF
in headers and data. Unquoted fields cannot contain quotes. Whitespace
between a closing quote and a delimiter is invalid.

CSV lines use LF or CRLF. Reject a bare CR at EOF. ZIP64 markers, including a 65535-entry count, are unsupported.
