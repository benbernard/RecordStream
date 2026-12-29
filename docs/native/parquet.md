# Parquet

These are direct file sources and sinks. Aggregators, clumpers and
deaggregators cannot control column projection, row groups or publication.
Use shell pipes to connect other commands. The Rust binary includes the
codec in both modes. The Perl and TypeScript launchers use that codec via
RECS_NATIVE (the absolute path of the built native recs executable).

    Usage: recs toparquet [--schema NAME:TYPE,...] [--batch-rows N] [--replace] FILE
           recs toparquet --partition FIELD --replace-partitions [options] DIRECTORY
    Write a Snappy-compressed Parquet file or update a partitioned dataset.
      --schema SPEC         Nullable columns of type i64, f64, bool or string.
      --batch-rows N        Rows per group, 1 through 1048576. Default 4096.
      --replace             Replace an existing file after successful close.
      --partition FIELD     Partition by one top-level string or integer field.
      --replace-partitions  Replace only partitions present on stdin.
      -h, --help            Show this help.

    Usage: recs fromparquet [-k FIELD,...] [--where 'FIELD OP NUMBER'] FILE
    Read a local Parquet file or a partition directory as JSON lines.
      -k, --key LIST    Project top-level columns in order. May repeat.
      --where EXPR      Numeric comparison using <, <=, =, !=, >= or >.
      -h, --help        Show this help.

The writer expects one JSON object per stdin line. It infers nullable
scalar columns in first-seen order from the first group. Integers are
signed 64-bit. Mixing integers and fractional numbers infers binary64.
Give a schema for all-null columns and empty files. Missing fields become
null. Blank lines, extra keys, nested input and conflicting types fail
with the input row number. Files are staged beside the destination.

Partition updates require a trusted directory and a single writer. String
and integer keys are distinct. Values never become paths. Each group may
produce several private files. An atomic replacement of manifest.json
makes all new files visible together, retaining untouched partitions.
Readers use one manifest snapshot, in sorted partition order, preserving
input order within a partition. Empty updates fail. Superseded files and
files orphaned by interruption can be reclaimed offline when no readers
are running. Updates may have different schemas across partitions.

The reader projects only requested columns and any predicate column.
Select literal top-level field names. Unknown or duplicate fields fail.
Numeric predicates support signed 64-bit integers and binary64 columns.
Null never matches. Min/max statistics can eliminate irrelevant row groups.
Every remaining row is tested, including groups with missing statistics.
Nulls and nested lists and structs are preserved. Timestamps are ISO strings
and decimals use Arrow JSON numeric notation. Use trusted files sized for
memory. A read error can follow earlier output. Snappy and uncompressed
files are supported.

On Unix, replacement preserves the regular file's access mode. New files
are private. Replacing symlinks and special files is refused. Non-finite
floating-point values read from files become JSON null. Treat binary files
as trusted input. Corrupt metadata can require excessive memory or cause
the underlying decoder to abort.

Only -k and --key may repeat. The TS launcher and native --ts mode expand
command aliases before invoking the codec. Publication is atomic for live
readers. It does not guarantee durability after a power loss. Replacing
a file creates a new inode and does not copy its group or ACLs.
