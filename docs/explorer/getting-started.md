# Getting started with Explorer

This walkthrough uses the native binary on your `PATH`, a UTF-8 terminal at least 80 columns wide and the eight rows in `docs/explorer/orders.csv`. Run the examples from the repository root. The screens are text captured from tmux. Timings will vary.

```csv
order,city,amount,status
401,東京,44,paid
402,Boston,12,returned
403,Paris,27,paid
404,東京,19,pending
405,Montréal,35,paid
406,Paris,82,paid
407,Boston,60,paid
408,Montréal,22,pending
```

## Open and inspect the orders

```bash
recs explorer docs/explorer/orders.csv
```

If you see previous work for this file, press `n` for a fresh pipeline. Explorer inserts `fromcsv --header`. The first record is order 401 from Tokyo.

<!-- screen:orders-input -->

```text
 recs explorer  /  orders.csv                                   undo 0  redo 0
 ▸ Pipeline             1/1 │ Inspector · fromcsv · 8 records · table
────────────────────────────┼───────────────────────────────────────────────────
 ›1 fromcsv        8 cached │   #  amount   city       order   status
    --header                │ › 1  44       東京       401     paid
                            │   2  12       Boston     402     returned
                            │   3  27       Paris      403     paid
                            │   4  19       東京       404     pending
                            │   5  35       Montréal   405     paid
                            │   6  82       Paris      406     paid
                            │   7  60       Boston     407     paid
                            │   8  22       Montréal   408     pending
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
 fromcsv --header                                    8 cached just now · 12 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit
```

<!-- end-screen -->

Press `Tab` to focus the inspector. Use `j` and `k` to move the selected record. `Enter` opens its fields. Use the left and right arrows to compare records and `Esc` to close the detail view. Press `Home` to return to the first record.

## Keep paid orders

1. With the inspector focused, press `h`. The last column, `status`, is highlighted.
2. Press `F` to open Field Spotlight. Five orders are paid, two are pending and one was returned.
3. With `paid` selected, press `Enter` to prepare a `grep` stage. Explorer fills in the expression for you.

<!-- screen:orders-filter -->

```text
 recs explorer  /  orders.csv                                   undo 0  redo 0
 Edit: grep · stage 2    Ctrl+O change operation
────────────────────────────────────────────────────────────────────────────────
 Args [insert] --lang fast '{{status}} eq "paid"'▏
  recs grep [options] <expression> [files...]
  Filter records where an expression evaluates to true. The expression is
  evaluated on each record with r set to the current Record object and line
  set to the current line number (starting at 1). Records for which the
  expression is truthy are passed through.
  --lang fast for native expressions, js (default) or python for snippets
  $ recs grep 'r.name === "John"'
  $ recs grep -v 'r.ppid === 3456'
  --invert-match, -v Anti-match: records NOT matching the expression will be
────────────────────────────────────────────────────── docs 1–9 / 18  PgUp/PgDn
   Input · 8 rows                       │   Output preview · 5 rows
   amount=44  city=東京  order=401  sta…│   amount=44  city=東京  order=401  st…
   amount=12  city=Boston  order=402  s…│   amount=27  city=Paris  order=403  s…
   amount=27  city=Paris  order=403  st…│   amount=35  city=Montréal  order=405…
   amount=19  city=東京  order=404  sta…│   amount=82  city=Paris  order=406  s…
   amount=35  city=Montréal  order=405 …│   amount=60  city=Boston  order=407  …
   amount=82  city=Paris  order=406  st…│
   amount=60  city=Boston  order=407  s…│

 Enter apply   | next stage   Tab preview   Esc normal   Esc twice cancel
```

<!-- end-screen -->

The input and output samples let you check the filter before committing it. Press `Enter` to apply. To discard a draft, press `Esc` twice from insert mode. The first press enters Vim normal mode.

## Insert a sort in the middle

With the filter selected, press `a`, type `totable` and press `Enter` twice. The first Enter opens the argument field. The second accepts the defaults. The table shows five orders plus its two header lines.

Now put the largest orders first.

1. Leave `totable` selected and press `A` to insert **before** it.
2. Type `sort` and press `Enter`.
3. Type `-k amount=-n` and press `Enter`. The `-n` requests descending numeric order.
4. Inspect the five sorted records, then press `j` to see the updated table.

<!-- screen:orders-sort -->

```text
 recs explorer  /  orders.csv                                   undo 3  redo 0
 ▸ Pipeline             3/4 │ Inspector · sort · 5 records · table
────────────────────────────┼───────────────────────────────────────────────────
  1 fromcsv        8 cached │   #  amount   city       order   status
    --header                │ › 1  82       Paris      406     paid
  2 grep           5 cached │   2  60       Boston     407     paid
    --lang fast '{{status}}…│   3  44       東京       401     paid
 ›3 sort           5 cached │   4  35       Montréal   405     paid
    -k 'amount=-n'          │   5  27       Paris      403     paid
  4 totable       7L cached │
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
 sort -k 'amount=-n'                     5/8 (63%) · 5 cached just now · 11 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit
```

<!-- end-screen -->

The reader and filter stay cached. The first row of the new table is order 406 from Paris for 82.

## Repair a stage without rebuilding the pipeline

Move back to `sort` with `k`. Press `e`, then `Ctrl+U` to clear its arguments. Try `--not-a-flag` and press `Enter`.

<!-- screen:orders-error -->

```text
 recs explorer  /  orders.csv                                   undo 4  redo 0
 ▸ Pipeline             3/4 │ Inspector · sort · ERROR
────────────────────────────┼───────────────────────────────────────────────────
  1 fromcsv        8 cached │ ERROR at stage 3 · sort
    --header                │ recs: invalid arguments for sort
  2 grep           5 cached │ sort --not-a-flag
    --lang fast '{{status}}…│ e  Edit stage   r  Retry   u  Undo
 ›3 sort              ERROR │
    --not-a-flag            │
  4 totable         blocked │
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
 sort --not-a-flag
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit
```

<!-- end-screen -->

The sort reports the error. The table is blocked until you fix the sort. Press `e`, `Ctrl+U`, enter `-k amount=-n` and confirm. You can also undo a mistake with `u`. To replace the operation itself, press `e` then `Ctrl+O`. Choose a new operation and check the retained arguments before applying it.

## Save, resume and export

Press `S`, type `paid orders` and press `Enter`. Press `j` to select the table and `q` to quit. Either pick the session on the welcome screen or use its name or ID.

```bash
recs explorer --list
recs explorer -s "paid orders"
```

You return to the selected table. Press `X`, then `j` twice and `Enter` to save a Bash script. The status bar shows the file path. Check the script, then run it with `bash` and that path, with the same native `recs` on `PATH`. With an unchanged input you should see the same five paid orders. `c` copies a one-line pipeline and `x` copies the script when your terminal supports OSC 52.

For a variation, select the filter, press `f` to fork, then add a `collate` stage with `-k city -a count`. Press `b` to switch back to the sorted table. See [features](features.md) for how forks share results and [keyboard reference](keyboard-reference.md) for the complete key list.
