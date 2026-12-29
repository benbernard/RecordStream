# Verifying native Explorer

## Run the checks

Use a checkout with Rust, Python 3, Bash and tmux. The terminal tests create private, detached tmux servers. They work without an attached terminal, a desktop, a real clipboard or a configured editor. Node is needed for the cases that use JavaScript snippets. Run from the repository root.

```bash
cargo test --locked --manifest-path native/Cargo.toml explorer
cargo build --release --locked --manifest-path native/Cargo.toml
python3 native/tests/exports.py
python3 native/tests/explorer_tmux.py --large --captures .cache/explorer-frames
```

Without `--large` the driver skips three disk-intensive cases. The first responsiveness test writes 262,144 JSON objects of 4 KiB each, exactly 1 GiB. It measures the first records, opens Help during indexing, resizes the window, checks the final count, seeks to the last row and resumes there. On Linux it checks the Explorer process’s peak memory against 256 MiB. The memory measurement covers the Explorer process during inspection. Individual operations have their own memory requirements.

`requests_dashboard` writes a second file just over 1 GiB. It generates nested HTTP requests and independently counts failures by service. The test filters the requests, groups and sorts them, verifies an exported chart byte for byte, resumes and filters a fork through Spotlight. Only one large test file is needed at a time.

To run a subset or point the driver at another binary, use the following pattern.

```bash
python3 native/tests/explorer_tmux.py \
  --binary native/target/release/recs \
  --filter 'walkthrough|middle|resume|kill|export' \
  --captures .cache/explorer-focused
```

Each test has its own directory of `capture-pane` text files and a `keys.txt` transcript. The driver uses `send-keys`, literal input, bracketed paste and actual resizes. After a resize it checks for a separator spanning the new width to distinguish a fresh frame from reflowed text. It waits for observable conditions and saves the failing frame on timeout. The Linux x64 native workflow runs the large cases and uploads **explorer-frames**, including failed runs. The screens in these guides come from the `walkthrough` case. Use its `orders-*.txt` frames to check the examples against the current binary.

The existing compatibility checks also run with Bun as a test harness. `native/tests/explorer.py` replays the original model, session, Vim and executor assertions through the Rust test executable. `native/tests/wiring.py` checks the native source connections. `native/tests/terminal.py` runs the original ten terminal smoke cases. The new tmux driver exercises the shipped executable, including the paged execution path and its subprocesses.

On Unix, `cancel_stage_process_group` starts a command that holds an advisory file lock in a child process. It presses Esc, waits for the cancellation frame and acquires the lock. On Linux, `terminal_killed_with_running_child` also checks the separate case of killing Explorer while a command is running.

## Free-form sessions

The [native session captures](captures/native-manual.md) include example inputs and keystrokes from five manual sessions during development. One parses a log, uses a Vim edit to change the status threshold from 400 to 500, compares the charts and forks a pretty-printed report. The second aggregates inventory from a TSV file, computes available units, inserts a threshold before the sort, forks to CSV and resumes the chart. The third follows the HTTP log exercise through a chart and a fork. The [fourth session](captures/native-manual.md#adding-late-reports) inserts late reports from a second file and compares a chart with a CSV fork after a terminal loss. The chart and table let you check the counts and totals by hand. A fifth session [joins transit notices to a stop directory](captures/native-manual.md#transit-notices-by-priority), selects a priority with Spotlight and checks the CSV and HTML branches after a stop name changes.

## From baseline to regression tests

The [inventory](inventory.md) contains reproduction steps and the [TypeScript](captures/typescript.md), [additional TypeScript](captures/typescript-audit.md) and [native baseline](captures/native-baseline.md) terminal captures. The table lists search terms for `--filter`. Tests check actual data, saved state or command output in addition to the UI where possible. A changed prompt can also make a test fail on an older binary. The recorded reproduction, rather than a timeout alone, identifies the original behavior.

| Finding | Driver case or check |
|---|---|
| T1, N1 | `import_T1` and `auto_readers` load prefixed commands, adjacent stages, literal pipes and a pasted reader |
| T2, N2, N3 | `resume_T2`, `kill_and_recover`, `v1_session_import` and `missing_metadata` exercise pickers, IDs, cursor, forks, lost caches and interruption |
| T3, N2 | `save_T3` and `copy_session` distinguish naming, renaming and copying, and verify listing by ID |
| T4, N2, N6 | `render_T4` and `formatters` check line counts and restored output for all four renderers |
| T5 | `open_T5` and `empty_bad_and_log` cover direct records, empty input, invalid JSON and raw logs |
| T6, N5 | `large_notice`, `cache_policy`, `gibibyte` and `inputs_N4` exercise warnings, cancellation, all policies and pins |
| T7, T12, N10 | `help`, `long_T7`, `scroll_T12`, `wide_and_unicode`, `text_and_scroll` and `detail_N10` test small and large windows, scrolling, record selection and folding |
| T8, N7 | `cancel_T8`, `edit_operation` and `errors_N6` verify cancellable drafts, quoted arguments, operation replacement and error repair |
| T9, T10 | `burst_T9`, `literal_T10`, `paste_T9` and `rapid_preview` exercise batched and quoted input, paste and preview replacement |
| T11, N9 | `prefix_T11` and `fork_manager` check inherited input, independent edits, remembered cursors, deletion and undo |
| T13, N11 | `quick` and `spotlight` check filter, sort, count, numeric stats, quoting and frequencies beyond the first page |
| T14, N12 | `export` and `walkthrough` run the copied commands and saved script, with a quoted filename, JavaScript and disabled or forked stages |
| T15, N13 | `editor_T15` and `native/tests/exports.py` check terminal restoration, editor input bytes, private-file cleanup and return to the UI |
| N4 | `inputs_N4` and `welcome_paths` add, switch and remove files, recover from errors and cancel a second large input |
| N6 | `slow_N6`, `script_exit`, `terminal_killed` and `preview_after_slow` check running, stale, failed and blocked states, child termination and preview recovery |
| N8 | `middle_N7` and `rerun_N8` assert unchanged upstream file tokens, replaced downstream tokens, move, disable, confirm/cancel delete, undo and redo |
| Additional regressions | `relative_count_and_age`, `long_error_message`, `saved_stdin_capture` and `quick_nested_without_runtime` verify status information, diagnostic scrolling, embedded input export and exact field matching |
| Other key paths | `vim`, `preview`, `picked_operation`, `long_arguments`, `clipboard_detail`, `no_implicit_external`, `clean_and_list` and `no_interpreters` |

## Independent review

The first independent pass used a separate home and tmux server. The following cases reproduce what the reviewer saw. Run `--filter 'review_|guard_collate|saved_plus_pipeline'` to repeat them.

| Gesture | Check |
|---|---|
| Filter out every record, preview, then add a renderer | `review_zero_matches` checks an empty result with fast and JS expressions |
| Resume a saved program, edit another fork, return, change inputs or insert before the program | `review_consent` and `saved_plus_pipeline` check an invocation log and the paused prompt |
| Type a collate operation with a user-defined aggregator or key | `guard_collate` checks that automatic preview stays off |
| Filter 10.0, or select 1, "1", 1.0, true and the empty string in one column | `review_filter_float` compares exact records and exported output |
| Navigate without persistent caching, or edit below a slow stage | `review_none_navigation` and `review_edit_below_running` count the number of starts |
| Paste a prefixed pipeline or several stages into an argument field | `review_paste` checks validation, undo and replacement |
| Sort or group by `a/b` or `last, first` | `review_literal` checks escaped literal keys and guidance for reserved syntax |
| Temporarily move the source file, fork and extend the saved result | `review_missing_source` checks saved bytes, offline rerun and recovery |
| Go to the end of a long result or supply an invalid flag | `review_end_context` and `review_bad_option` check neighboring rows and the offending argument |

Additional free-form sessions led to `follow_preview_status` and `follow_resize_last_page`. These check the input sample while a draft is incomplete and the newly visible rows after enlarging a window. `follow_error_belongs_to` checks that a new file clears an obsolete diagnostic and editing below a failed command does not repeat it. `filename_key_in_middle` verifies that a downstream stage sees standard input instead of a temporary filename. `saved_missing_enabled` checks the saved-command prompt for a session with an incomplete stage configuration.

The recheck found more cases where an external program could run twice. Run `--filter 'repeat_|switch_while|preview_budget|catalog_search'` to exercise these and the other follow-up fixes.

| Gesture | Check |
|---|---|
| Let a program fail, switch files and forks, then quit and reopen | `repeat_failed_program` counts side effects and retries only after an explicit request |
| Cancel a slow command, insert below it, fork and resume | `repeat_cancelled_program` checks the saved cancellation and the blocked suffix |
| Switch away while an external program is running | `switch_while_program_runs` checks the invocation count before and after an explicit retry |
| Move the source offline, reorder the reader and try to undo, edit, disable and delete | `repeat_offline_edits` checks the saved file identities and verifies downstream edits still work |
| Paste a shell continuation or two operations without spaces | `repeat_multiline_paste` and `repeat_adjacent_paste` check the draft, output and undo. `repeat_redirect` checks the diagnostic for a shell redirect |
| Edit a packet reader or a CSV reader with filename metadata | `repeat_binary_preview`, `repeat_filename_preview` and `preview_budget` compare samples with the applied result |
| Search by each operation's exact name, open the form, cancel | `catalog_search_and_edit` checks the picker against the embedded operation list |

Further manual checks and review passes added the following cases.

- `inspect_while_waiting` and `inspect_waiting_error` send navigation while an external command is running and check that gestures stay on their intended stage. `gibibyte` sends `End` while indexing.
- `save_under_long_tmpdir` checks a complete path including spaces after saving and resizing. `chart_line_detail` checks a color chart in the inspector, clipboard and preview.
- `third_warning` checks diagnostics even on exit code zero. `third_redirect_attached` checks `<FILE`. `third_guard_scope` repairs a failed snippet, inserts an earlier stage and checks which stages run.
- `third_grep_example` and `picker_snippet_examples` run the commands read back from the operation help against actual records.
- `failed_after_file_change` and `failed_after_history` count external invocations after changing files, editing, undoing, redoing and explicitly retrying. `notice_wrap_words` checks the 80-column redirection warning.
- `progress_large_reader` checks the estimate against fixed-width records. `progress_consuming_input` stops a reader at 50%, opens Help, queues navigation and verifies that the progress indicator disappears on completion.

The fifth review and a manual pass over 1,409,024 generated HTTP requests uncovered additional timing and display cases.

- `retry_history_below_failure`, `retry_history_during_command` and `retry_edit_above_running` distinguish a change that interrupts a program from one that leaves it running. The tests check the actual number of invocations.
- `progress_narrow_path` checks that a long executable path leaves space for progress at 40 columns and a record count at 80 columns.
- `spotlight_early_keys`, `preview_early_keys` and `preview_early_input_wait` send gestures before records arrive. `preview_waiting_then_paused` checks how to recover if the next command needs an explicit start.
- `long_branch_tab` and `compact_session_heading` resize the window with long, multilingual names. The active fork keeps both brackets and a long filename leaves room for the session name.
- `export_offline_source` and `export_newer_source` check the warnings for missing and changed inputs, then verify the script against the restored or refreshed file.

The sixth review found that a space inside a quoted program name could advance the picker. `external_quoted_name`, `external_escaped_name` and `external_quoted_paste` exercise program names containing spaces, Japanese text and a literal pipe. The checks cover editing, explicit execution, multi-stage paste and exported scripts.

In a two-window test, opening the same session twice and moving the cursor in the second window overwrote a stage added in the first. `second_session_writer` now checks contention by name and ID, retries from the picker, and verifies the last saved branch after a forced exit. `clean_skips_open_session` checks the same lock during cleanup.

Another manual test started with a small CSV, opened an archive and switched back after the first file grew. Esc at the cache prompt used to return to Welcome. `growing_input` checks cancellation and acceptance during input changes, removal, undo, editing and rerunning. `large_vanishes_at_prompt`, `large_prompt_long_path` and `large_resume_declined` check file removal while the dialog is open, path scrolling and retrying a saved session.

`real_10k_js_group` runs the original 10,000-record JavaScript transform and count exercise through the shipped UI. Its key log records elapsed time from process start to the saved, visible result. It checks the last transformed value and all five groups. The original timing limits remain in the compatibility suite. By default `native/tests/explorer.py` builds the release CLI with Cargo and prints the executable path used for snippets. Use `--binary PATH` to test a particular build. If you supply `--units PATH` without a companion `--binary PATH`, the adapter runs in process.

`remember_draft_at_size_prompt` covers the eighth review's case of a file growing while a command is being entered. Decline the new size prompt, correct the argument at the saved cursor, then accept. A trailing pipe can still open the next picker.

`real_50k_js_filter` runs the 50,000-row filter in the actual terminal with an explicit JavaScript snippet. It opens and closes Help, then checks the count and the first and last matching values. The elapsed time includes launching, using Help and saving the result.

`schema_alignment_and_spotlight` checks one-, two- and three-digit percentages, long names and wide characters. It opens Field Spotlight directly from the schema, then filters and groups records.

In a manual test of train delays, the bars for 서울역 and 中央駅 started three cells farther right than the bars for the other stations. `chart_label_cells` checks the starting column in the inspector, argument preview and resumed session. It also compares the original chart bytes with a shell export and the output of a downstream `cat`.

The ninth review extended this to multiple series. `chart_multi_series_padding` checks a wide label followed by zero and negative values, with a numeric field name in the legend. It compares every visible line against the raw chart with the expected terminal padding. `chart_label_outside_page` checks that scrolling past the widest label keeps the bars in the same column.

A change in native key parsing caused quick grouping by `a/b` to merge three different values into one. `review_literal_sort_group` checks the actual keys and values in both sorted and grouped records and replays the exports. `quick_count_column` checks that a field named `count` survives aggregation. `quick_fuzzy_column` uses `@name` and `name` side by side, verifies that unsupported sorts and groups explain how to proceed, and filters the literal field. The tenth review found a confusing error when grouping a field named `#0`. `quick_array_like_column` checks the explanation, sorting by `#0` and grouping by `#id`.

The twelfth review found that the old `multiplex` example used a separator that the native CLI rejected. `multiplex_example` runs the command read back from the picker. `multiplex_old_sessions` and `multiplex_language` check the older forms, explicit snippet language on export and session recovery. `multiplex_output_kind` and `toptable_output_kind` compare rendered output with record-producing variants and run the exports. `picker_stream_examples` runs examples from the other updated help screens against local inputs including a workbook, packet capture and log files.

`multiplex_inline_flag` checks the `--key=thread` spelling with a CSV child operation. `multiplex_filename` checks that `--filename-key` does not send the input path to the child as an extra argument. `group_example_options` splits a delimited field and expands an array using the displayed `decollate` examples. It checks the resulting field values in the cache.

The thirteenth review found that adding `--lang js` before a grouping expression made the inspector parse a CSV child’s output as JSON. The four `multiplex_key_language` cases check CSV and record views, explicit and default languages on both sides of the child operation, argument editing, resume and byte-for-byte exports.

In a manual run on 2,118 parcel scans, changing the delay threshold after resuming left a simple grouping stage paused. `resume_plain_groups` and `resume_plain_pivot` check automatic updates. `multiplex_script_confirmation` checks that a saved snippet still waits for approval. `runtime_missing_direct` and `runtime_missing_in_group` start with only the binary on `PATH`, check the interpreter diagnostics and fix the pipeline using native operations. The fourteenth review led to `multiplex_child_equals`, which runs `--option=value` on nested top, count and sort operations and verifies all their exports.

## File arguments and invalid options

Run `--filter 'option_as_file|malformed_option_operands|named_input_after_empty_filter|third_warning'`. The driver puts a real file named `--actual` next to the input. It checks that `sort --actual` fails in the preview, pipeline and export picker, while `sort -k --actual` uses the field and `sort -- --actual` uses the file. It repeats the collision with a CSV reader, repairs missing and nonnumeric limits, and checks that ordinary warnings remain visible.

The script and one-line command must match the cached output when a stage reads its own file, with or without standard input. A filter with no matches must not prevent an independent file reader from running. Native chain mode can ignore file operands on later stages, so the export picker directs these pipelines to the pipe script.

`unquoted_field_is_missing_input` and `missing_file_blocks_partial_totals` check that unreadable files stop a stage before it can cache partial results. The tests repair the field name or restore the missing file and verify the export.

Run `--filter 'stage_input'` to check files named inside the pipeline. The cases change or remove a second data file, delete an intermediate cache, run a filter without a separate input argument and confirm that changing a snippet's input prompts for explicit execution on resume. They compare the exported output with the cached bytes and check that a missing file stops both Bash exports without closing the calling shell.

`repeated_stage_input` reads a file twice in the same pipeline. While the file is offline, retrying its second use must preserve the last saved output. Replacing the file must refresh both uses and keep the preceding CSV reader cached.

`bad_record_location_with_initial_pipeline` starts a transform on 49 valid records followed by malformed JSON, invalid UTF-8, an array, a scalar or an empty line. The message must identify line 50 and the next stage must stay blocked until the input is repaired. `named_record_error_and_array_reader` repeats the array case in a second file and checks a valid `fromjsonarray` import.

`review_filter_float_and_mixed`, `spotlight_typed_values_and_median` and `spotlight_wide_integers` check [numeric and typed value behavior](intentional-differences.md) using source records and the actual output. They cover repeated values, even and odd sample sizes, large adjacent IDs, decimal and integer spellings, strings, booleans, nulls and absent fields. `quick_filter_types_survive_input_switch` builds filters on a single type, then adds a second file containing values that look alike. Only the selected type should match.

`timestamp_spread_across_inputs` switches the same `collate` stage between elapsed times and timestamps with a large epoch offset. The cached variance and standard deviation must agree with Python’s population statistics at both epoch offsets. The driver runs the exports and compares them with each stage result.

A second case, `statistics_across_origins`, uses two fields and seven fractional observations. Adding 60 million to both fields must preserve their variance, standard deviation, covariance, correlation and regression slope. This checks a smaller offset that was still large enough to lose precision when subtracting rounded squares.

The next review found an untracked lookup in `join city city places.jsonl`. Changing the lookup left the old totals in the cache. Removing a second file could produce a partial count. Run `--filter 'join_|explicit_reader_files|xml_file_uri|snippet_program_file|substream_input|missing_primary_input'` to exercise the fix. These checks change a file, remove it, restore it and run the exported scripts. They also cover an older cache with no lookup timestamps and a saved snippet that requires confirmation.

The same review found that Spotlight combined consecutive IDs above the 64-bit range. The tests `spotlight_beyond_u64`, `wide_id_statistics_and_filter`, `wide_ids_and_literal_field_names` and `unchanged_id_through_expandjson` verify counts, filters, medians and a nested field whose name looks like an internal number tag.

A follow-up XML export showed a process-specific array label in CSV. Run `--filter 'nested_|pretty_array_indices|xml_reader_with_filename'` for the round trips. The driver includes a grouped CSV, nested field paths, HTML escaping, zero, false and a large numeric ID. It compares the saved file with the cache and checks the meaning of the individual cells with Python’s CSV and JSON readers.

## Compatibility choices

- **Saving** uses atomic snapshots before an acknowledged change reaches the screen. An additional idle 30-second rewrite would not capture any newer pipeline state. In-progress form text stays private to the dialog.
- **Caching** uses paged files and sparse indexes instead of retaining whole record arrays and spilling only after a memory threshold. Version 1 JSONL caches can be indexed. Missing formatter text from an old empty cache must be regenerated. A deleted source cannot be reconstructed from a missing cache.
- **Clipboard** follows the native terminal’s OSC 52 convention. Explorer does not launch `pbcopy` or `xclip` on the remote host, where a desktop clipboard can belong to a different machine. The export picker can save to disk without clipboard support.
- **Execution** requires explicit external commands. An unknown name from an old session or `-p` is an editable error. Use `!program` to opt into running that program. Commands that can have side effects require explicit sample execution. The native chain syntax differs from the TypeScript serializer. The pipe script covers stages the chain parser cannot represent.
- **Command help** shows single stages that use the active input. The native CLI can interpret TypeScript flags such as `collate --perfect`, `decollate --only` and `decollate -D` as filenames. The picker omits those flags. For domain language expressions in `decollate`, the native spelling is `--dldeaggregator`.
- **Grouped output** uses the native `multiplex` CLI. Its parser rejects the TypeScript-only `--output-file-key` and `--output-file-eval` switches. Explorer leaves these visible in old stages for correction. It does not silently redirect or discard those writes.
- **Editor** uses a temporary copy. Changes made there do not mutate an input, invalidate a shared cache or change what the pipeline exports.

The audit could not reproduce a blanket failure to insert between existing stages or edit an existing argument in TypeScript. Right-arrow navigation in an already-open detail tree worked as well. The original JS input-loss failure was intermittent. The inventory gives the specific confirmed failures independently of those broader reports.
