# TypeScript Explorer in tmux

```text
│                                                                      │
│ Edit: recs totable              [Esc(2x)] cancel  [Tab] switch panel │
│                                                                      │
│ $ recs totable (no args)                                             │
│                                                                      │
│ Args: [I] --key value ...                                            │
│                                                                      │
│                                                                      │
│ Pretty prints a table of records to the screen. Will read in the     │
│ entire record stream to determine column size and number of columns. │
│ Options:                                                             │
│ ↓ ^D                                                                 │
│                                                                      │
│ ┌────────────────────────────────┐ ┌───────────────────────────────┐ │
│ │ Input                  2 recs  │ │ Output                  empty │ │
│ │   #   name   price             │ │ (no output)                   │ │
│ │     1 東京     10              │ │                               │ │
│ │     2 Paris  3                 │ │                               │ │
│ │                                │ │                               │ │
│ └────────────────────────────────┘ └───────────────────────────────┘ │
│                                                                      │
│ Enter:confirm  Esc:vim  Esc(2x):cancel  Tab:input                    │
│                                                                      │
└──────────────────────────────────────────────────────────────────────┘
recs explorer                         input:orders.csv (0 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs totable [4☰]                               │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: totable (4 lines (text output), cached 4s ago)                     │
│name    price                                                                 │
│-----   -----                                                                 │
│東京    10                                                                    │
│Paris   3                                                                     │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:3












recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs totable [4☰]                               │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached 17s ago)                                │
│#   name   price                                                              │
│  1 東京     10                                                               │
│  2 Paris  3                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:3













recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs sort [2] | recs totable [4☰]               │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: sort (2 records, cached just now)                                  │
│#   name   price                                                              │
│  1 東京     10                                                               │
│  2 Paris  3                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
Added sort stage                                                          undo:4













recs explorer                         input:orders.csv (0 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs sort [2] | recs totable [4☰]               │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: totable (4 lines (text output), cached 12s ago)                    │
│name    price                                                                 │
│-----   -----                                                                 │
│東京    10                                                                    │
│Paris   3                                                                     │
└──────────────────────────────────────────────────────────────────────────────┘
Added sort stage                                                          undo:4












│   F           Open field spotlight (column           │
│ highlighted)                                         │
│                                                      │
│                                                      │
│   Tab         Toggle focus: pipeline ↔ inspector     │
│   u           Undo last pipeline edit                │
│   Ctrl+R      Redo last undone edit                  │
│   v           Open records in $EDITOR                │
│   x           Export pipeline → clipboard            │
│   S           Save/rename sessionoose format)        │
│   f           Fork at cursor stage                   │
│   b           Switch/manage forks                    │
│   i           Switch input source                    │
│   p           Pin/unpin stage cache                  │
│   q/Ctrl+C    Quitle this help                       │
│                                                      │
│                                                      │
└──────────────────────────────────────────────────────┘






recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs sort -k name [2] | recs totable             │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: sort (2 records, cached just now)                                  │
│#   name   price                                                              │
│  1 Paris  3                                                                  │
│  2 東京     10                                                               │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:5













recs explorer                         input:orders.csv (0 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs sort -k name [2] | recs totable [4☰]       │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: totable (4 lines (text output), cached just now)                   │
│name    price                                                                 │
│-----   -----                                                                 │
│Paris   3                                                                     │
│東京    10                                                                    │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:5












recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs sort -k price=n [2] | recs sort -k name     │
│  | recs totable                                                              │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: sort (2 records, cached just now)                                  │
│#   name   price                                                              │
│  1 Paris  3                                                                  │
│  2 東京     10                                                               │
└──────────────────────────────────────────────────────────────────────────────┘
Added sort stage                                                          undo:7












recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs sort -k price=n [2] | recs sort -k name [2] │
│  | recs totable                                                              │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: sort (2 records, cached just now)                                  │
│#   name   price                                                              │
│  1 Paris  3                                                                  │
│  2 東京     10                                                               │
└──────────────────────────────────────────────────────────────────────────────┘
Added sort stage                                                          undo:7












recs explorer — trial                 input:orders.csv (0 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs sort -k price=n [2] | recs sort -k name [2] │
│  | recs totable [4☰]                                                        │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: totable (4 lines (text output), cached just now)                   │
│name    price                                                                 │
│-----   -----                                                                 │
│Paris   3                                                                     │
│東京    10                                                                    │
└──────────────────────────────────────────────────────────────────────────────┘
Saved as new session "trial"                                              undo:7



































recs explorer                                 input:(no input)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ (empty pipeline — press a to add a stage)                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: (select a stage)                                                   │
│Select a stage to inspect its output                                          │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:0















recs explorer                                 input:(no input)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ (empty pipeline — press a to add a stage)                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: (select a stage)                                                   │
│Select a stage to inspect its output                                          │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:0















	lc























│                                                                      │
│ Edit: recs collate              [Esc(2x)] cancel  [Tab] switch panel │
│                                                                      │
│ $ recs collate --key name --aggregator count,countAll                │
│                                                                      │
│ Args: [I] --key name --aggregator count,countAll                     │
│                                                                      │
│                                                                      │
│ Take records, grouped together by --keys, and compute statistics     │
│ (like average, count, sum, concat, etc.) within those groups.        │
│ Options:                                                             │
│ ↓ ^D                                                                 │
│                                                                      │
│ ┌────────────────────────────────┐ ┌───────────────────────────────┐ │
│ │ Input                  2 recs  │ │ Output                  empty │ │
│ │   #   name   price             │ │ (no output)                   │ │
│ │     1 東京     10              │ │                               │ │
│ │     2 Paris  3                 │ │                               │ │
│ │                                │ │                               │ │
│ └────────────────────────────────┘ └───────────────────────────────┘ │
│                                                                      │
│ Enter:confirm  Esc:vim  Esc(2x):cancel  Tab:input                    │
│                                                                      │
└──────────────────────────────────────────────────────────────────────┘
recs explorer                                 input:orders.csv   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2]                                                    │
│  | recs collate --key name --aggregator count,countAll                       │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: collate — ERROR                                                    │
│Error: Wrong number of arguments for aggregator count: expected 0, got 1      │
│Usage: count                                                                  │
│   Counts number of (non-unique) records.                                     │
└──────────────────────────────────────────────────────────────────────────────┘
Error: Wrong number of arguments for aggregator count: expected 0, got 1  undo:3












recs explorer                                 input:orders.csv   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2]                                                    │
│  | recs collate --key name --aggregator count,countAll                       │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: collate — ERROR                                                    │
│Error: Wrong number of arguments for aggregator count: expected 0, got 1      │
│Usage: count                                                                  │
│   Counts number of (non-unique) records.                                     │
└──────────────────────────────────────────────────────────────────────────────┘
Error: Wrong number of arguments for aggregator count: expected 0, got 1  undo:3












recs explorer                                 input:orders.csv   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2]                                                    │
│  | recs collate --key name --aggregator count,countAll                       │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: collate — ERROR                                                    │
│Error: Wrong number of arguments for aggregator count: expected 0, got 1      │
│Usage: count                                                                  │
│   Counts number of (non-unique) records.                                     │
└──────────────────────────────────────────────────────────────────────────────┘
Error: Wrong number of arguments for aggregator count: expected 0, got 1  undo:3
```
