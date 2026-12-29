# Intentional differences from Perl

Explorer started in TypeScript. These choices apply when using native recs commands in the builder.

- **Bad options stop at the stage.** Some Perl commands can treat an unknown option or a flag missing its value as a filename. Explorer rejects `sort --typo` and `topn -n oops`. To read a file named `--typo`, use `sort ./--typo`.
- **Missing inputs block totals.** If `sort - daily.jsonl` cannot open the file, Explorer stops before the next stage. Counting just the rows from standard input would give a plausible but incomplete total. Restore the file and press `r` to retry.
- **Records must be objects.** Perl can count a JSON array as a record or turn it into an address-like field name. Explorer flags the offending line. Use `fromjsonarray` for a document containing an array of records.
- **Filters compare JSON values.** In Field Spotlight, `1` and `1.0` have the same numeric value. The string `"1"`, the boolean `true`, `null` and an absent field are separate choices. The literal filter preserves the original bytes of each matching record. Adjacent integer IDs such as `9007199254740992` and `9007199254740993` remain distinct.
- **Statistics are independent of the origin.** Adding an epoch offset to durations should leave their variance unchanged. The native tests check against independent calculations because rounding in Perl can change the result.

See the [terminal checks](testing.md#file-arguments-and-invalid-options) for examples.
