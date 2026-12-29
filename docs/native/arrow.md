# Arrow IPC

These are direct binary sources and sinks. A clumper, aggregator or
deaggregator sees decoded records and cannot own an IPC header or footer.
Use a shell pipe between commands. The Rust binary includes the codec in
both modes. The Perl and TypeScript launchers use that same codec via
RECS_NATIVE (the absolute path of the built native recs executable).
They do not require separate Arrow installations.

    Usage: recs toarrow [--batch-rows N] [--schema NAME:TYPE,...] (--stream | [--replace] FILE)
    Write an Arrow IPC stream to stdout or a seekable IPC file.
      --stream         Write stdout. No filename or --replace.
      --replace        Replace FILE after the complete file has been validated.
      --batch-rows N   Rows per batch, 1 through 1048576. Default 4096.
      --schema SPEC    Nullable columns of type i64, f64, bool or string.
      -h, --help       Show this help.

    Usage: recs fromarrow [-k FIELD,...] [--stream] [FILE]
    Read Arrow IPC as one JSON object per row.
      --stream         Read stream framing from stdin or FILE. File framing needs FILE.
      -k, --key LIST   Select top-level field names in order. May repeat.
      -h, --help       Show this help.

Writers read one JSON object per stdin line. They infer nullable scalar
columns from the first batch in first-seen order. Integers are signed
64-bit. Mixing integers and fractional numbers infers binary64. Specify
the schema for empty input or all-null columns. Missing fields become null.
Blank lines, unknown fields, nested input, an empty schema and later type
conflicts fail with a row number where applicable. With explicit schema an
empty input produces a valid empty file or stream. A stream may contain
earlier batches on failure. Files are staged beside the destination and
published only after the footer is complete. Existing paths require --replace.

The reader expands dictionaries, preserves nulls and nested arrays and
objects, and uses the Arrow JSON representation for temporal values.
Projection accepts literal top-level field names, without nested traversal.
Unknown or duplicate selections fail. Each batch is processed before the
next. Use trusted IPC files sized to fit memory, including their dictionaries.

On Unix, replacement preserves the regular file's access mode. New files
are private. Replacing symlinks and special files is refused. Non-finite
floating-point values read from files become JSON null. Treat binary files
as trusted input. Corrupt metadata can require excessive memory or cause
the underlying decoder to abort.
IPC supports uncompressed, LZ4 and Zstandard batches and named time zones.

Only -k and --key may repeat. The TS launcher and native --ts mode expand
command aliases before invoking the codec. Publication is atomic for live
readers. It does not guarantee durability after a power loss. Replacing
a file creates a new inode and does not copy its group or ACLs.
