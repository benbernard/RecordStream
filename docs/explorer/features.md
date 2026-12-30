# Explorer features

## Inputs and starting pipelines

Run `recs explorer` to pick earlier work, open a file with `o` or start empty with `n`. `recs explorer FILE` looks for saved sessions using that file, including sessions with multiple inputs. Choose one or press `n` to start fresh. `-p` / `--pipeline` starts directly with the supplied stages.

| File | Starting view |
|---|---|
| `.csv` | `fromcsv --header` |
| `.tsv` | `fromcsv --header` with a tab delimiter, displayed as `⇥` |
| `.xml` | `fromxml` with the first direct child as the suggested `--element` when detectable. Press `e` to choose a different element |
| `.json`, `.jsonl`, `.ndjson` | One JSON object per nonblank line, visible without adding a stage |
| `.log` and plain text | Raw lines. Add a reader such as `fromre`, `fromapache` or `fromsplit` |

For a JSON array, specify `-p 'fromjsonarray'`. Use a regular file for the data. The terminal supplies keyboard input. File arguments with spaces need quoting in the shell. Type the path itself in the file dialog.

The JSON Lines inspector skips empty lines. Commands such as `sort`, `grep` and `collate` expect one object per line, so remove blank lines before running them. If a command reports a record problem, Explorer checks the file for the offending line. An array inside an object is fine. An array in place of a record can give a misleading count, so Explorer stops that stage and keeps earlier results.

`i` opens the input list. Each input has its own cached results for the pipeline. A switch keeps the stage definitions, so use inputs with compatible formats or edit the reader. Removing an input leaves the original file intact. A file change detected on resume or rerun invalidates its old results. Press `r` on the first stage to reload a changed source.

If a source goes offline, you can still inspect, fork and extend saved stage output. Explorer refuses edits that would discard the last usable result for that input on the current fork. Restore the file before moving, editing or rerunning the reader.

## Build and edit

`a` adds a stage after the selection and `A` inserts before it. Search by name or description. The picker shows operations grouped by input, transformation and output, with usage, examples and options from the binary’s embedded help.

- Type a name and `Enter`, then arguments and `Enter`. You can also type the name, a space and its arguments without stopping.
- `e` opens the selected arguments. `Ctrl+O` lets you change the operation. Review any retained arguments. A complete `recs OPERATION ...` in the argument field also replaces the operation.
- An unquoted pipe at the end of the argument field applies the draft and opens the next picker. Quote or escape a literal pipe, including one inside a regular expression.
- You can paste `recs sort -k city | recs totable` into the picker, or `-k city | totable` into the sort argument field. Backslash line continuations and adjacent pipes such as `sort|totable` work. In a terminal with bracketed paste, Explorer waits for `Enter`. It checks the operation names and quoting together. Press `u` to undo the whole paste.
- When pasting from an exported shell command or using `-p`, omit the shell's `< FILE` or `<FILE` redirection and open the file separately with `i` or a positional file argument. Quote expressions containing comparisons such as `'{{price}} < 10'`.
- A quoting error leaves your draft open. A failing operation remains editable and blocks its descendants. Select the failed stage, fix it with `e` and confirm, or use `u`. Earlier results remain available.
- Move stages with `J` and `K`. Disable a stage with `Space` to pass its input through. Press `d` to request deletion and `y` to confirm. Each change recomputes the affected suffix. A running stage above the change continues.

### Preview and external commands

The form samples up to 32 input rows within 512 KiB. A short pause after typing starts a preview for local, read-only operations. Press `Tab` to select the sample and `Enter` to inspect a record. A sample can miss rare values, and a global sort or aggregate can give a different result on the full input.

For `--filename-key`, the preview uses the real name when the entire source fits. A larger sample uses standard input, displayed as `-`. The `multiplex` stage always reads standard input because its nested operation cannot accept a source filename. Binary readers such as `fromtcpdump` show the file size. Use `Ctrl+E` to preview a binary input up to 512 KiB, or `Enter` to apply the reader to the full file.

Use `!program` for an external command, for example `!head -n 10`. Quote paths containing spaces or pipes, as in `!"/opt/report tools/summary" --limit 10`. You can also remove the `recs ` prefix in the picker. Arguments are passed directly to the executable. To use shell features, run a shell explicitly and quote its script as one argument.

User code, external programs, network sources and writers can have side effects. Where automatic preview is off, `Ctrl+E` requests a real sample run. This can change files or contact services. A preview has a three-second execution limit. Confirming runs the actual stage again. On resume, an uncached saved command that needs explicit execution stays stale. Review the active branch, then use `r` to run it. Confirming an edited command permits that command alone. Neither gesture grants permission on a different branch.

A stopped command may already have changed external data. For commands that require explicit execution, these rules apply.

- If a command fails, a direct edit at or above it can retry it on the same input. Switching inputs or forks, changing a later stage, undoing or redoing an edit, and returning to a modified file leave the failed command stopped.
- If you cancel with `Esc`, switch inputs or branches, or change the input to a running command by editing, undoing or redoing an earlier stage, Explorer stops the command. It stays paused until you explicitly run or edit it. Editing a later stage lets the running command finish.
- Press `r` on the affected stage or a blocked stage to retry. Confirming a change to the command itself runs the new version.

For expressions use `--lang fast` when possible. For example, `grep --lang fast '{{amount}} >= 40'` uses native evaluation. Unqualified snippets use the Explorer’s JavaScript convention. The pipeline export includes the language choice.

For JavaScript snippets, put `node` on `PATH` or set `RECS_SNIPPET_NODE` to its path. Python snippets use `python3` or `RECS_SNIPPET_PYTHON3`. When a snippet fails and the interpreter is missing, the stage and preview show which program to make available. Native operations such as `collate -k city -a count` run without those programs.

## Read each result

Select a stage on the left. The heading on the right gives a count in records or rendered lines. The status row shows how long ago the result was cached and how long it took. When a stage changes the record count, it shows the fraction remaining relative to the first stage. For long error messages, focus the inspector with `Tab` and use the arrows, page keys or `End`. `cached` means the stage has a reusable result. `ready` is a working result under selective or no caching. `running` means the stage is executing or being indexed. `stale` means a new result is needed. `ERROR` identifies the failure and `blocked` marks its dependents. A count ending in `L` is a line count.

A `!` after the stage status means the command finished successfully but wrote a diagnostic to standard error. Select that stage to read the first warning. The preview also shows it. An unreadable file is an error. For example, `sort -k last name` asks for a file named `name`. Use `sort -k 'last name'` to sort on the two-word field.

The standalone CLI can treat a mistyped option as a filename. Explorer rejects `sort --misspelled` even if that file exists. Use `sort -k --misspelled` for a field with that name or `sort ./--misspelled` to read the file. A bad count such as `topn -n oops` also stops at that stage.

You can move into the inspector as soon as you apply a stage. If the first rows are still loading, Explorer waits to apply your navigation. `End` waits until the last row is known. Press `Esc` to cancel pending navigation. You can also move to a sample row or a Spotlight value and press `Enter` while it loads. Switching tabs or leaving the dialog drops pending gestures.

`Tab` focuses the inspector. Use `t` to cycle through the following views.

| View | What you see |
|---|---|
| Table | The selected record, aligned field values and column highlighting. Long cells end with an ellipsis |
| Prettyprint | Indented JSON with line-by-line scrolling, including within a single record |
| JSON | One complete record per line, with horizontal scrolling |
| Schema | Field names, observed types, percentage of non-null values and sample values |

`totable`, `tocsv`, `toprettyprint` and `tochart` display their own rendered lines. Scroll with arrows and page keys. `[` / `]` pan horizontally. `Home` resets the horizontal offset. Press `Enter` to see one line across the full width, then `y` to copy the visible text of that line. The UI removes terminal control sequences from displayed data. The chart preview and inspector adjust label padding for wide and combining characters so the bars start in the same terminal column. The stage file keeps the original bytes for downstream operations.

For a pivot table, `toptable -x state -y priority -v count` renders text. Add `--records` or `--recs` to inspect and process the pivot rows as records.

When you choose `tocsv -k who,who/tags,who/tags/#0`, the first column contains the whole object as JSON, the second contains the array, and the third contains its first value. The HTML renderer escapes cell text and column names. Pretty-printing keeps the original order of an array. Use `toprettyprint --nonested` for a compact value on a single line.

To run the same operation separately for each group, use `multiplex -k thread recs-topn -n 1`. This returns the first record of each thread. A formatter such as `multiplex -k thread recs-tocsv -k host,count` displays the CSV lines for each group. Older Explorer stages using `-- recs topn` or just `topn` remain editable. Explorer uses `recs-topn` in both execution and the exported script.

A grouping expression and its child operation have independent language settings. For example, `multiplex --lang js --dlkey 'odd={{count}}%2' recs-grep --lang fast '{{count}} > 3'` groups by parity in JavaScript, then filters each group using the native expression evaluator. Explorer supplies `--lang js` for an unqualified grouping expression or snippet. The native `--dlkey` parser accepts a limited expression syntax. Use `{{field}}` for field access here. Calls such as `r.get("field")` and `Math.floor(...)` in that position are unsupported.

Simple grouped stages such as `multiplex -k thread recs-topn --topn=1` and ordinary pivot tables preview automatically. They also rerun after an upstream edit in a resumed session. A grouping expression or child snippet still needs `Ctrl+E` for a sample and `r` to run a stale saved command.

Press `Enter` on a row to explore the full record. Fold nested arrays or objects with `Space`, compare neighboring records with `h` / `l`, or copy one value with `y`. `v` opens a temporary copy of the entire selected stage in `$EDITOR`, defaulting to `vim`. Closing the editor brings you back to Explorer and discards the copy.

### Work from a field

In a table, use `l` to highlight the first column or `h` for the last. `g` prepares a filter on the selected row’s value. `s` prepares a sort. `c` prepares a `collate` with a count. You can adjust any of these drafts before applying it.

In schema view, move to a field with `j` or `k` and press `Enter` or `F` for Field Spotlight. This also works when the selected field is absent from the first record. Long names have an ellipsis in the name column to keep percentages aligned. Pan right with `]` to see the full spelling.

Quick filters run natively. Simple text filters use `grep --lang fast`. Numbers, booleans, nulls, empty or numeric-looking strings, objects, arrays, mixed types and reserved field names use `explorer --match-json KEY JSON`. This keeps a filter on `"1"` separate from `1` even when you switch inputs. This is a streaming filter, so exporting a filter such as `recs explorer --match-json 'a/b' '[1,2]'` does not start another terminal UI. It looks for a field named `a/b` containing the array `[1,2]`. Quick sorts and groups escape slashes. When grouping a field named `count`, the new count column is called `group_size` so both values stay visible. Rename fields containing reserved key syntax such as commas or a leading `@` before sorting or grouping. A field like `#0` can be sorted. Rename it before grouping because `collate` interprets it as an array index.

`F` opens Field Spotlight. It counts values across the whole stage, including rows outside the viewport. On large inputs you can see the number of records scanned as it works. It reports frequencies, percentages, nulls and missing fields. For numeric values it shows the minimum, mean, median and maximum. A column containing JSON numbers uses those numbers for calculations. For text columns such as CSV prices, Spotlight uses the numeric entries. It calculates the median from the two middle values for even-sized samples and rounds the mean to three decimal places. For values that would require expanding an exponent by more than 128 places or processing more than 1,024 characters per number, Spotlight keeps counts and filters available and omits the numeric summary.

Select a value to filter, or sort or group by the field. Selecting `<missing>` uses `recs explorer --match-missing KEY` to find records without that field. Selecting `null` finds explicit nulls. See [Intentional differences from Perl](intentional-differences.md) for examples.

<!-- screen:orders-spotlight -->

```text
 recs explorer  /  orders.csv                                   undo 0  redo 0
 Field Spotlight · status   8 records · 3 unique
    Value                                     Count        %
 ›  "paid"                                        5    62.5%  ██████████
    "pending"                                     2    25.0%  ████
    "returned"                                    1    12.5%  ██

















 j/k value   Enter filter   s sort   c collate   Esc back
```

<!-- end-screen -->

## Undo, forks and copies

`u` and `Ctrl+R` undo and redo up to 200 structural edits, including additions and removals of stages, inputs and forks. The counters appear in the header. A new edit clears the redo history. Cursor moves do not consume undo entries.

Press `f` to create a fork through the selected stage. The new branch shares immutable cached results with the original. Changing an inherited stage affects only the active branch. `b` switches branches, creates a named fork with `n` or deletes a fork with `d`. The main fork stays available. Each branch remembers its selected stage.

`S` names the current session. Once it has a name, `S` offers Rename and Save as new session. A new session gets its own ID, history and cache references. Subsequent edits to the copy leave the original available.

## Recovery and storage

Explorer writes to `~/.config/recs-explorer/sessions/`. It saves the pipeline, cursor, inspector state, forks, input list, history and cache manifest before drawing a frame acknowledging a change. Quitting during a run preserves completed results. An interrupted stage may need to run again. An unsubmitted draft is temporary.

```bash
recs explorer --list
recs explorer -s "paid orders"
recs explorer --session SESSION_ID
```

Use the ID when old sessions have duplicate names. Only one native Explorer can edit a session at a time. If two windows open the same session, the second window asks you to close the first. After the first exits, press Enter again in the picker to read the latest changes. Killing the process also releases the lock. To work on two independent copies, choose **Save as new session** first.

`recs explorer --clean` **deletes saved sessions and their caches** if they were last accessed more than seven days ago. It skips open sessions and leaves the source files alone. Session data can include records, paths and command arguments. Treat the directory and any exported scripts as private.

### Large files

Files larger than 100 MiB prompt for a cache policy. The prompt shows a stronger warning from 1 GiB. The estimate uses complete lines in the first 128 KiB. Multiline records and variable line lengths can affect the estimate. An expanding stage can require considerably more disk than its input.

If an input grows while you work, Explorer checks its size again before switching back to it, applying an edit or rerunning the pipeline. The notice shows the end of a long path. Press `[` to see the beginning. Press Esc to keep the current pipeline, history and cached results. If you were editing a stage, Esc returns to your draft at the same cursor position.

| Policy | Results retained after exit |
|---|---|
| All | All completed stages |
| Selective | Stages pinned with `p`, shown with an asterisk |
| None | No saved stage results |

The inspector reads pages using a sparse index. A direct JSONL input can be indexed in place. Processing a stage uses a private working file even under the no-cache policy. Moving between stages reuses those results for the duration of this visit. While indexing large results, the first page can appear before the final count. The status row reports the percentage indexed and the number of records or lines so far. For stages reading a large file through standard input, `read 50%` means the program has read half the input bytes. It may still have work to do after reading the whole file. You can navigate, open Help or cancel during either step. Operations such as sort have their own memory and time requirements. Individual input lines above 32 MiB are rejected. Spotlight stops above 100,000 distinct values. For higher cardinalities, add a `collate` stage.

## Export and compatibility

`x` copies a Bash script. `c` copies a one-line command unless you have a column highlighted. `X` lets you choose a script, a native `recs chain` command, or a saved script file. Clipboard requests use OSC 52 and may be ignored by the terminal or multiplexer. The file option works independently of the clipboard. Run the saved file with `bash`.

Exports include the active input’s absolute path, the active fork’s full enabled pipeline and shell quoting. With no stages and a file input, the export reads the file directly. For a version 1 session that captured standard input, the script includes those records as quoted JSON. Check for private data before sharing it. Native chain mode uses `recs-` names and escaped pipe separators. When a stage needs the standalone CLI, use the pipe script. The script reruns the operations. If the source is unavailable or its size or modification time changed, Explorer warns when exporting. Restore the input or press `r` to refresh the results before comparing them. A script keeps the source path. It never depends on a private cache file. Time-dependent sources and nondeterministic snippets can give different results.

CSV, HTML and pretty-print stages use `recs explorer --render` in pipe exports. For instance, `recs explorer --render tocsv -k who` reads records on standard input and writes CSV. It runs without opening a terminal. In a native chain, the same output code runs inside `recs-toprettyprint --render`. Both forms keep nested values readable on every run.

If a stage reads its own file, use the pipe script. For example, `sort -k city second.jsonl` reads only the second file. The script finishes the earlier stages and discards their output. To include the incoming rows too, use `sort -k city - second.jsonl`. A pipeline can also begin with its only input in the command, as in `recs explorer -p 'sort -k city events.jsonl | totable'`.

Explorer checks the size and modification time of named input files on resume and rerun. Changing the second file above rebuilds the sort and later results while keeping earlier results cached. If the file is offline, Explorer warns and keeps the saved output available. Restore the file and press `r` on the sort to reload it. The exported Bash script checks those files before running. Run it from the same directory when the stage arguments use relative paths. These checks cover input arguments recognized by native recs. Files opened inside a snippet or an external program may require a manual rerun.

A join uses two inputs even when the lookup is the only filename in its arguments. For example, `join city city places.jsonl` looks up the incoming records in `places.jsonl`. If the lookup changes, a plain join refreshes on resume. If you supply an operation that runs code, the stage waits for you to press `r`. Explorer also tracks files supplied to readers, charts and snippet file options. For XML source arguments, use `file:PATH`.

Explorer reads version 1 sessions from the TypeScript and earlier native implementations. Open an old session from its original working directory once if it used relative paths. Explorer indexes intact JSONL caches, reconstructs inherited fork stages where the parent still exists and recomputes missing renderer text where possible. The older programs cannot use the new paged cache format or restore the additional UI state. Keep a separate copy before switching between implementations. See the [baseline inventory](inventory.md) for the original failures and [verification notes](testing.md) for coverage and intentional differences.
