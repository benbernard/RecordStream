# Explorer

Build a pipeline one stage at a time in the terminal. The left pane lists the pipeline. The right pane shows what the selected stage produced, including the actual text of tables, CSV, prettyprinted records and terminal charts.

From the root of a native checkout, put the compiled binary on your path and try the sample orders.

```bash
cargo build --release --locked --manifest-path native/Cargo.toml
export PATH="$PWD/native/target/release:$PATH"
recs explorer docs/explorer/orders.csv
```

The [walkthrough](getting-started.md) builds this four-stage pipeline at 80×24. Here the selection is on the final table.

<!-- screen:orders-table -->

```text
 recs explorer  /  orders.csv                                   undo 3  redo 0
 ▸ Pipeline             4/4 │ Inspector · totable · 7 lines · text
────────────────────────────┼───────────────────────────────────────────────────
  1 fromcsv        8 cached │ amount   city       order   status
    --header                │ ------   --------   -----   ------
  2 grep           5 cached │ 82       Paris      406     paid
    --lang fast '{{status}}…│ 60       Boston     407     paid
  3 sort           5 cached │ 44       東京       401     paid
    -k 'amount=-n'          │ 35       Montréal   405     paid
 ›4 totable       7L cached │ 27       Paris      403     paid
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
 totable                                            7L cached just now · 29 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit
```

<!-- end-screen -->

Use `j` and `k` to compare stages. Press `a` to add after the selection, `A` to insert before it, or `e` to change it. `Tab` takes you into the data. `?` opens the scrollable key list. Quit with `q`. Run `recs explorer` again to choose a saved session.

## Start from a command

```bash
recs explorer -p 'sort -k amount=-n | totable' docs/explorer/orders.csv
recs explorer --list
recs explorer --session "paid orders"
```

The first command adds the CSV reader for you. You can also paste a pipeline starting with a reader, such as `-p 'recs fromcsv --header orders.csv | recs totable'`. Quotes protect literal pipes in arguments. The Explorer command parser does no shell expansion. Explicit external stages start with `!`.

Explorer uses the native executable for its stages. The UI and standard native transformations need no language runtime. A user-supplied snippet can require its own interpreter. Use `--lang fast` for the native expression evaluator where supported.

## Guides

- [Getting started](getting-started.md) walks through filtering, inserting a sort, repairing an error, resuming and exporting.
- [Features](features.md) covers the inspector, forks, preview, storage, compatibility and limits.
- [Keyboard reference](keyboard-reference.md) lists keys by focus and Vim mode.
- [Intentional differences from Perl](intentional-differences.md) explains option errors, incomplete input and typed filters.
- [Baseline inventory](inventory.md) records the older TypeScript and native behavior and how to reproduce the defects.
- [Verification](testing.md) explains how to run the headless tests and inspect the terminal captures.
