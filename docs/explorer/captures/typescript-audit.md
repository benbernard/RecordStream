# Additional TypeScript runs

```text
------- Tab l F
│Inspector: fromcsv (2 records, cached 14s ago)                                │
│#   name   price                                                              │
│  2 Paris  3                                                                  │
│                                                                              │
└Column: name | g:grep s:sort c:collate F:spotlight Esc:clear──────────────────┘
Error: JSON Parse error: Unexpected identifier "name"                     undo:5
┌──────────────────────────────────────────────────────┐
│                                                      │
│ Field Spotlight: name                    [Esc] close │
│                                                      │
│ 2 records | 2 unique values                          │
│                                                      │
│   Value                            Count      %  Bar │
│ > 東京                                   1   50.0%   │
│ ░░░░░▒▒▒▒▒                                           │
│   Paris                                1   50.0%     │
│ ░░░░░▒▒▒▒▒                                           │
│                                                      │
│                                                      │
│                                                      │
│                                                      │
│ ↑↓:navigate  Enter:grep value  s:sort  c:collate     │
│ Esc:close                                            │
└──────────────────────────────────────────────────────┘

------- j Enter
│                                                                      │
│ Edit: recs grep                 [Esc(2x)] cancel  [Tab] switch panel │
│                                                                      │
│ $ recs grep '${name} eq "Paris"'                                     │
│                                                                      │
│ Args: [I] '${name} eq "Paris"'                                       │
│                                                                      │
│ Filter records where an expression evaluates to true. The expression │
│  is evaluated on each record with r set to the current Record object │
│  and line set to the current line number (starting at 1). Records    │
│ Options:h the expression is truthy are passed through.               │
│ ↓ ^D                                                                 │
│                                                                      │
│ ┌────────────────────────────────┐ ┌───────────────────────────────┐ │
│ │ Input                  2 recs  │ │ Output                  error │ │
│ │   #   name   price             │ │ Failed to compile code snippe │ │
│ │     1 東京     10              │ │                               │ │
│ │     2 Paris  3                 │ │                               │ │
│ │                                │ │                               │ │
│ └────────────────────────────────┘ └───────────────────────────────┘ │
│                                                                      │
│ Enter:confirm  Esc:vim  Esc(2x):cancel  Tab:input                    │
│                                                                      │
└──────────────────────────────────────────────────────────────────────┘

------- new orders.csv
recs explorer                                 input:orders.csv   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header                                                        │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (not cached)                                               │
│No cached output. Press r to execute.                                         │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:2
















------- a @sort Enter @-k name Enter
recs explorer                                 input:orders.csv   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs annotate                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: annotate — ERROR                                                   │
│Error: Must specify at least one --key, maybe you want xform instead?         │
└──────────────────────────────────────────────────────────────────────────────┘
Added annotate stage                                                      undo:3
















------- k
recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs annotate                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached 1s ago)                                 │
│#   name   price                                                              │
│  1 東京     10                                                               │
│  2 Paris  3                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
Added annotate stage                                                      undo:3














------- A @sort Enter Escape Escape
recs explorer                                 input:orders.csv   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs sort | recs fromcsv --header [2] | recs annotate                        │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: sort — ERROR                                                       │
│Error: JSON Parse error: Unexpected identifier "name"                         │
└──────────────────────────────────────────────────────────────────────────────┘
Error: JSON Parse error: Unexpected identifier "name"                     undo:4
















------- new orders.csv

























------- Tab j
recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2]                                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached 1s ago)                                 │
│#   name   price                                                              │
│  1 東京     10                                                               │
│  2 Paris  3                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
↑↓:scroll t:view Tab:back                                                 undo:2














------- Enter
recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
└─recs fromcsv --header [2]────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached 1s ago)                                 │
│  1 東京     10                                                               │
└  2 Paris  3    ──────────────────────────────────────────────────────────────┘
↑↓:scroll t:view Tab:back                                                 undo:2
┌──────────────────────────────────────────────────────────────┐
│                                                              │
│ Record #1 of 2                  [Esc] close  [←/→] prev/next │
│                                                              │
│   name: "東京"                                               │
│   price: "10"                                                │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│ ↑↓:navigate  Space:toggle  ←→:prev/next record  y:copy       │
│ Esc:close                                                    │
└──────────────────────────────────────────────────────────────┘




------- q
recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2]                                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached 1s ago)                                 │
│#   name   price                                                              │
│  1 東京     10                                                               │
│  2 Paris  3                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
↑↓:scroll t:view Tab:back                                                 undo:2














------- v
recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2]                                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached 1s ago)                                 │
│#   name   price                                                              │
│  1 東京     10                                                               │
│  2 Paris  3                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
↑↓:scroll t:view Tab:back                                                 undo:2
TS exited













------- new events.jsonl
recs explorer                               input:events.jsonl   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ (empty pipeline — press a to add a stage)                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: (select a stage)                                                   │
│Select a stage to inspect its output                                          │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:1
















------- new orders.csv
recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2]                                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached just now)                               │
│#   name   price                                                              │
│  1 東京     10                                                               │
│  2 Paris  3                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:2














------- Tab j Enter
recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
└─recs fromcsv --header [2]────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached 3s ago)                                 │
│  1 東京     10                                                               │
└  2 Paris  3    ──────────────────────────────────────────────────────────────┘
↑↓:scroll t:view Tab:back                                                 undo:2
┌──────────────────────────────────────────────────────────────┐
│                                                              │
│ Record #1 of 2                  [Esc] close  [←/→] prev/next │
│                                                              │
│   name: "東京"                                               │
│   price: "10"                                                │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│ ↑↓:navigate  Space:toggle  ←→:prev/next record  y:copy       │
│ Esc:close                                                    │
└──────────────────────────────────────────────────────────────┘




------- q l g
│                                                                      │
│ Edit: recs grep                 [Esc(2x)] cancel  [Tab] switch panel │
│                                                                      │
│ $ recs grep '${name} eq "東京"'                                      │
│                                                                      │
│ Args: [I] '${name} eq "東京"'                                        │
│                                                                      │
│ Filter records where an expression evaluates to true. The expression │
│  is evaluated on each record with r set to the current Record object │
│  and line set to the current line number (starting at 1). Records    │
│ Options:h the expression is truthy are passed through.               │
│ ↓ ^D                                                                 │
│                                                                      │
│ ┌────────────────────────────────┐ ┌───────────────────────────────┐ │
│ │ Input                  2 recs  │ │ Output                  error │ │
│ │   #   name   price             │ │ Failed to compile code snippe │ │
│ │     1 東京     10              │ │                               │ │
│ │     2 Paris  3                 │ │                               │ │
│ │                                │ │                               │ │
│ └────────────────────────────────┘ └───────────────────────────────┘ │
│                                                                      │
│ Enter:confirm  Esc:vim  Esc(2x):cancel  Tab:input                    │
│                                                                      │
└──────────────────────────────────────────────────────────────────────┘

------- Enter
recs explorer                                 input:orders.csv   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs grep '${name} eq "東京"'                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: grep — ERROR                                                       │
│Error: Failed to compile code snippet: Unexpected token '{'. Expected ')' to  │
│end a compound expression.                                                    │
│Code: return (${name} eq "東京")                                              │
└──────────────────────────────────────────────────────────────────────────────┘
Added grep on name                                                        undo:3














------- new orders.csv
recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2]                                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached just now)                               │
│#   name   price                                                              │
│  1 東京     10                                                               │
│  2 Paris  3                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:2














------- a
│                                                                      │
│ Add Stage (after: fromcsv)            [Esc(2x)] cancel  [Tab] stream │
│                                                                      │
│ $ [I] recs                                                           │
│                                                                      │
│ TRANSFORM            annotate                                        │
│ > annotate           Evaluate an expression on each record and cache │
│   assert              the resulting changes by key grouping. When a  │
│   collate            record with the same key values is seen again,  │
│   decollate          the cached annotation is applied instead of     │
│   delta                --keys, -k <<keys>>ression. Only use this if  │
│   ↓ more                 Keys to match records by. May be specified  │
│                      ↓ Ctrl+D times. May be a keygroup or keyspec.   │
│                                                                      │
│ ┌──────────────────────────────────────────────────────────────────┐ │
│ │ Stream Preview                                             2 rec │ │
│ │   #   name   price                                               │ │
│ │     1 東京     10                                                │ │
│ │     2 Paris  3                                                   │ │
│ └──────────────────────────────────────────────────────────────────┘ │
│                                                                      │
│ ↑↓:navigate  Enter:select  Esc:vim  Esc(2x):cancel  ^D/^U:scroll     │
│ docs                                                                 │
└──────────────────────────────────────────────────────────────────────┘

------- @totable
│                                                                      │
│ Add Stage (after: fromcsv)            [Esc(2x)] cancel  [Tab] stream │
│                                                                      │
│ $ [I] recs totable                                                   │
│                                                                      │
│ RESULTS              totable                                         │
│ > totable            Pretty prints a table of records to the screen. │
│   toptable            Will read in the entire record stream to       │
│                      determine column size and number of columns.    │
│                      Options:                                        │
│                          Do not print column headers.                │
│                      ↓ Ctrl+D                                        │
│                                                                      │
│                                                                      │
│ ┌──────────────────────────────────────────────────────────────────┐ │
│ │ Stream Preview                                             2 rec │ │
│ │   #   name   price                                               │ │
│ │     1 東京     10                                                │ │
│ │     2 Paris  3                                                   │ │
│ └──────────────────────────────────────────────────────────────────┘ │
│                                                                      │
│ ↑↓:navigate  Enter:select  Esc:vim  Esc(2x):cancel  ^D/^U:scroll     │
│ docs                                                                 │
└──────────────────────────────────────────────────────────────────────┘

------- Enter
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
│ │ Input                  2 recs  │ │ Output                3 lines │ │
│ │   #   name   price             │ │   name    price               │ │
│ │     1 東京     10              │ │   -----   -----               │ │
│ │     2 Paris  3                 │ │   東京    10                  │ │
│ │                                │ │                               │ │
│ └────────────────────────────────┘ └───────────────────────────────┘ │
│                                                                      │
│ Enter:confirm  Esc:vim  Esc(2x):cancel  Tab:input                    │
│                                                                      │
└──────────────────────────────────────────────────────────────────────┘

------- Enter
recs explorer                         input:orders.csv (0 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs totable [4☰]                               │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: totable (4 lines (text output), cached just now)                   │
│name    price                                                                 │
│-----   -----                                                                 │
│東京    10                                                                    │
│Paris   3                                                                     │
└──────────────────────────────────────────────────────────────────────────────┘
Added totable stage                                                       undo:3













------- k
recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs totable [4☰]                               │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached 6s ago)                                 │
│#   name   price                                                              │
│  1 東京     10                                                               │
│  2 Paris  3                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
Added totable stage                                                       undo:3














------- a
│                                                                      │
│ Add Stage (after: fromcsv)            [Esc(2x)] cancel  [Tab] stream │
│                                                                      │
│ $ [I] recs                                                           │
│                                                                      │
│ TRANSFORM            annotate                                        │
│ > annotate           Evaluate an expression on each record and cache │
│   assert              the resulting changes by key grouping. When a  │
│   collate            record with the same key values is seen again,  │
│   decollate          the cached annotation is applied instead of     │
│   delta                --keys, -k <<keys>>ression. Only use this if  │
│   ↓ more                 Keys to match records by. May be specified  │
│                      ↓ Ctrl+D times. May be a keygroup or keyspec.   │
│                                                                      │
│ ┌──────────────────────────────────────────────────────────────────┐ │
│ │ Stream Preview                                             2 rec │ │
│ │   #   name   price                                               │ │
│ │     1 東京     10                                                │ │
│ │     2 Paris  3                                                   │ │
│ └──────────────────────────────────────────────────────────────────┘ │
│                                                                      │
│ ↑↓:navigate  Enter:select  Esc:vim  Esc(2x):cancel  ^D/^U:scroll     │
│ docs                                                                 │
└──────────────────────────────────────────────────────────────────────┘

------- @sort
│                                                                      │
│ Add Stage (after: fromcsv)            [Esc(2x)] cancel  [Tab] stream │
│                                                                      │
│ $ [I] recs sort                                                      │
│                                                                      │
│ RESULTS              Sort records from input or from files. You may  │
│ > sort               sort on a list of keys, each key sorted         │
│                      lexically (alpha order) or numerically. The     │
│                      Options:e may be prefixed with '-' to indicate  │
│                          Sort key specification. May be  be          │
│                      comma-separated, may be specified multiple e    │
│                      times. Each keyspec is a name or name=sortType. │
│                      ↓ Ctrl+Dpe may be lexical, numeric, nat, lex,   │
│                                                                      │
│ ┌──────────────────────────────────────────────────────────────────┐ │
│ │ Stream Preview                                             2 rec │ │
│ │   #   name   price                                               │ │
│ │     1 東京     10                                                │ │
│ │     2 Paris  3                                                   │ │
│ └──────────────────────────────────────────────────────────────────┘ │
│                                                                      │
│ ↑↓:navigate  Enter:select  Esc:vim  Esc(2x):cancel  ^D/^U:scroll     │
│ docs                                                                 │
└──────────────────────────────────────────────────────────────────────┘

------- Enter
│                                                                      │
│ Edit: recs sort                 [Esc(2x)] cancel  [Tab] switch panel │
│                                                                      │
│ $ recs sort (no args)                                                │
│                                                                      │
│ Args: [I] --key value ...                                            │
│                                                                      │
│ Sort records from input or from files. You may sort on a list of     │
│ keys, each key sorted lexically (alpha order) or numerically. The    │
│ sort type may be prefixed with '-' to indicate decreasing order. The │
│ Options:pe may be postfixed with '*' to sort the special value 'ALL' │
│ ↓ ^Dthe end (useful with collate --cube).                            │
│                                                                      │
│ ┌────────────────────────────────┐ ┌───────────────────────────────┐ │
│ │ Input                  2 recs  │ │ Output                 2 recs │ │
│ │   #   name   price             │ │   #   name   price            │ │
│ │     1 東京     10              │ │     1 東京     10             │ │
│ │     2 Paris  3                 │ │     2 Paris  3                │ │
│ │                                │ │                               │ │
│ └────────────────────────────────┘ └───────────────────────────────┘ │
│                                                                      │
│ Enter:confirm  Esc:vim  Esc(2x):cancel  Tab:input                    │
│                                                                      │
└──────────────────────────────────────────────────────────────────────┘

------- @-k name
│                                                                      │
│ Edit: recs sort                 [Esc(2x)] cancel  [Tab] switch panel │
│                                                                      │
│ $ recs sort -k name                                                  │
│                                                                      │
│ Args: [I] -k name                                                    │
│                                                                      │
│ Sort records from input or from files. You may sort on a list of     │
│ keys, each key sorted lexically (alpha order) or numerically. The    │
│ sort type may be prefixed with '-' to indicate decreasing order. The │
│ Options:pe may be postfixed with '*' to sort the special value 'ALL' │
│ ↓ ^Dthe end (useful with collate --cube).                            │
│                                                                      │
│ ┌────────────────────────────────┐ ┌───────────────────────────────┐ │
│ │ Input                  2 recs  │ │ Output                 2 recs │ │
│ │   #   name   price             │ │   #   name   price            │ │
│ │     1 東京     10              │ │     1 Paris  3                │ │
│ │     2 Paris  3                 │ │     2 東京     10             │ │
│ │                                │ │                               │ │
│ └────────────────────────────────┘ └───────────────────────────────┘ │
│                                                                      │
│ Enter:confirm  Esc:vim  Esc(2x):cancel  Tab:input                    │
│                                                                      │
└──────────────────────────────────────────────────────────────────────┘

------- Enter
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
Added sort stage                                                          undo:5














------- j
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
Added sort stage                                                          undo:5













------- k
recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs sort -k name [2] | recs totable [4☰]       │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: sort (2 records, cached 1s ago)                                    │
│#   name   price                                                              │
│  1 Paris  3                                                                  │
│  2 東京     10                                                               │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:5














------- e
│                                                                      │
│ Edit: recs sort                 [Esc(2x)] cancel  [Tab] switch panel │
│                                                                      │
│ $ recs sort -k name                                                  │
│                                                                      │
│ Args: [I] -k name                                                    │
│                                                                      │
│ Sort records from input or from files. You may sort on a list of     │
│ keys, each key sorted lexically (alpha order) or numerically. The    │
│ sort type may be prefixed with '-' to indicate decreasing order. The │
│ Options:pe may be postfixed with '*' to sort the special value 'ALL' │
│ ↓ ^Dthe end (useful with collate --cube).                            │
│                                                                      │
│ ┌────────────────────────────────┐ ┌───────────────────────────────┐ │
│ │ Input                  2 recs  │ │ Output                 2 recs │ │
│ │   #   name   price             │ │   #   name   price            │ │
│ │     1 東京     10              │ │     1 Paris  3                │ │
│ │     2 Paris  3                 │ │     2 東京     10             │ │
│ │                                │ │                               │ │
│ └────────────────────────────────┘ └───────────────────────────────┘ │
│                                                                      │
│ Enter:confirm  Esc:vim  Esc(2x):cancel  Tab:input                    │
│                                                                      │
└──────────────────────────────────────────────────────────────────────┘

------- C-u @-k 'a|b'
│                                                                      │
│ Add Stage (after: sort)               [Esc(2x)] cancel  [Tab] stream │
│                                                                      │
│ $ [I] recs                                                           │
│                                                                      │
│ TRANSFORM            annotate                                        │
│ > annotate           Evaluate an expression on each record and cache │
│   assert              the resulting changes by key grouping. When a  │
│   collate            record with the same key values is seen again,  │
│   decollate          the cached annotation is applied instead of     │
│   delta              Options:ating the expression. Only use this if  │
│   ↓ more                 Keys to match records by. May be specified  │
│                      ↓ Ctrl+D times. May be a keygroup or keyspec.   │
│                                                                      │
│ ┌──────────────────────────────────────────────────────────────────┐ │
│ │ Stream Preview                                             2 rec │ │
│ │   #   name   price                                               │ │
│ │     1 東京     10                                                │ │
│ │     2 Paris  3                                                   │ │
│ └──────────────────────────────────────────────────────────────────┘ │
│                                                                      │
│ ↑↓:navigate  Enter:select  Esc:vim  Esc(2x):cancel  ^D/^U:scroll     │
│ docs                                                                 │
└──────────────────────────────────────────────────────────────────────┘

------- Escape Escape
recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2] | recs sort -k ab [2] | recs totable               │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: sort (2 records, cached 1s ago)                                    │
│#   name   price                                                              │
│  1 東京     10                                                               │
│  2 Paris  3                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:6














------- new -p 'sort -k name | totable' orders.csv
recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2]                                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached just now)                               │
│#   name   price                                                              │
│  1 東京     10                                                               │
│  2 Paris  3                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:2














------- f
recs explorer                       input:orders.csv (2 rec)   fork:fork-1   [?]
 main [fork-1]
┌──────────────────────────────────────────────────────────────────────────────┐
│ (empty pipeline — press a to add a stage)                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached 1s ago)                                 │
│#   name   price                                                              │
│  1 東京     10                                                               │
│  2 Paris  3                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
Created fork "fork-1" at cursor                                           undo:3













------- a
│                                                                      │
│ Add Stage (after: fromcsv)            [Esc(2x)] cancel  [Tab] stream │
│                                                                      │
│ $ [I] recs                                                           │
│                                                                      │
│ TRANSFORM            annotate                                        │
│ > annotate           Evaluate an expression on each record and cache │
│   assert              the resulting changes by key grouping. When a  │
│   collate            record with the same key values is seen again,  │
│   decollate          the cached annotation is applied instead of     │
│   delta                --keys, -k <<keys>>ression. Only use this if  │
│   ↓ more                 Keys to match records by. May be specified  │
│                      ↓ Ctrl+D times. May be a keygroup or keyspec.   │
│                                                                      │
│ ┌──────────────────────────────────────────────────────────────────┐ │
│ │ Stream Preview                                             2 rec │ │
│ │   #   name   price                                               │ │
│ │     1 東京     10                                                │ │
│ │     2 Paris  3                                                   │ │
│ └──────────────────────────────────────────────────────────────────┘ │
│                                                                      │
│ ↑↓:navigate  Enter:select  Esc:vim  Esc(2x):cancel  ^D/^U:scroll     │
│ docs                                                                 │
└──────────────────────────────────────────────────────────────────────┘

------- @sort
│                                                                      │
│ Add Stage (after: fromcsv)            [Esc(2x)] cancel  [Tab] stream │
│                                                                      │
│ $ [I] recs sort                                                      │
│                                                                      │
│ RESULTS              Sort records from input or from files. You may  │
│ > sort               sort on a list of keys, each key sorted         │
│                      lexically (alpha order) or numerically. The     │
│                      Options:e may be prefixed with '-' to indicate  │
│                          Sort key specification. May be  be          │
│                      comma-separated, may be specified multiple e    │
│                      times. Each keyspec is a name or name=sortType. │
│                      ↓ Ctrl+Dpe may be lexical, numeric, nat, lex,   │
│                                                                      │
│ ┌──────────────────────────────────────────────────────────────────┐ │
│ │ Stream Preview                                             2 rec │ │
│ │   #   name   price                                               │ │
│ │     1 東京     10                                                │ │
│ │     2 Paris  3                                                   │ │
│ └──────────────────────────────────────────────────────────────────┘ │
│                                                                      │
│ ↑↓:navigate  Enter:select  Esc:vim  Esc(2x):cancel  ^D/^U:scroll     │
│ docs                                                                 │
└──────────────────────────────────────────────────────────────────────┘

------- Enter
recs explorer                               input:orders.csv   fork:fork-1   [?]
 main [fork-1]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs sort                                                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────┐
│                                                                      │
│ Edit: recs sort                                     [Esc(2x)] cancel │
│                                                                      │
│ $ recs sort (no args)                                                │
│                                                                      │
│ Args: [I] --key value ...                                            │
│                                                                      │
│ Sort records from input or from files. You may sort on a list of     │
│ keys, each key sorted lexically (alpha order) or numerically. The    │
│ sort type may be prefixed with '-' to indicate decreasing order. The │
│   --key, -k <<keyspec>>ixed with '*' to sort the special value 'ALL' │
│     Sort key specification. May be comma-separated, may be specified │
│  multiple times. Each keyspec is a name or name=sortType. Sort type  │
│ ↓ ^Dbe lexical, numeric, nat, lex, n, or l. May be prefixed with '-' │
│                                                                      │
│ Enter:confirm  Esc:vim  Esc(2x):cancel                               │
│                                                                      │
└──────────────────────────────────────────────────────────────────────┘

------- @-k name
recs explorer                               input:orders.csv   fork:fork-1   [?]
 main [fork-1]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs sort                                                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────┐
│                                                                      │
│ Edit: recs sort                                     [Esc(2x)] cancel │
│                                                                      │
│ $ recs sort -k name                                                  │
│                                                                      │
│ Args: [I] -k name                                                    │
│                                                                      │
│ Sort records from input or from files. You may sort on a list of     │
│ keys, each key sorted lexically (alpha order) or numerically. The    │
│ sort type may be prefixed with '-' to indicate decreasing order. The │
│   --key, -k <<keyspec>>ixed with '*' to sort the special value 'ALL' │
│     Sort key specification. May be comma-separated, may be specified │
│  multiple times. Each keyspec is a name or name=sortType. Sort type  │
│ ↓ ^Dbe lexical, numeric, nat, lex, n, or l. May be prefixed with '-' │
│                                                                      │
│ Enter:confirm  Esc:vim  Esc(2x):cancel                               │
│                                                                      │
└──────────────────────────────────────────────────────────────────────┘

------- Enter
recs explorer                               input:orders.csv   fork:fork-1   [?]
 main [fork-1]
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs sort -k name                                                            │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: sort — ERROR                                                       │
│Error: JSON Parse error: Unexpected identifier "name"                         │
└──────────────────────────────────────────────────────────────────────────────┘
Error: JSON Parse error: Unexpected identifier "name"                     undo:5















------- b k Enter
recs explorer                                 input:orders.csv   fork:main   [?]
[main] fork-1
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2]                                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: (select a stage)                                                   │
│Select a stage to inspect its output                                          │
└──────────────────────────────────────────────────────────────────────────────┘
Error: JSON Parse error: Unexpected identifier "name"                     undo:5















------- j
recs explorer                         input:orders.csv (2 rec)   fork:main   [?]
[main] fork-1
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2]                                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached 7s ago)                                 │
│#   name   price                                                              │
│  1 東京     10                                                               │
│  2 Paris  3                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
Error: JSON Parse error: Unexpected identifier "name"                     undo:5













------- S @nova Enter
recs explorer — nova                  input:orders.csv (2 rec)   fork:main   [?]
[main] fork-1
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2]                                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached 8s ago)                                 │
│#   name   price                                                              │
│  1 東京     10                                                               │
│  2 Paris  3                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
Saved as new session "nova"                                               undo:5













------- q
recs explorer — nova                  input:orders.csv (2 rec)   fork:main   [?]
[main] fork-1
┌──────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2]                                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached 8s ago)                                 │
│#   name   price                                                              │
│  1 東京     10                                                               │
│  2 Paris  3                                                                  │
└──────────────────────────────────────────────────────────────────────────────┘
Saved as new session "nova"                                               undo:5
TS exited











Saved sessions:

  nova
    1 stages, last used just now

  nova
    1 stages, last used just now

  1IyMC4Gw8c8Z6lDtBVGnZ
    3 stages, last used just now

  24QSA5Li3V8MVptM3dfn6
    1 stages, last used just now

  fuoTNXRiagyZ1-EekgTMD
    2 stages, last used 1m ago

  WUVbJQjxeKffvWKK4yurJ
    2 stages, last used 1m ago

  g660J2-ZTFwqc3akhnaxn
    0 stages, last used 2m ago

  wQzPLTpPRgrYA-DHCBoh7
    1 stages, last used 2m ago

  tokyo
    1 stages, last used 3m ago

  tokyo
    1 stages, last used 3m ago


------- new -s JHqT8TSzcRH-L_ZJTn2w0
recs explorer                                 input:(no input)   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ (empty pipeline — press a to add a stage)                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: (select a stage)                                                   │
│Select a stage to inspect its output                                          │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:0
















------- new
          Welcome to recs explorer

          Open a file to start building a pipeline:

          No recent sessions

          [o] Open file    [Enter] Resume session    [n] New empty
          pipeline    [q] Quit

















------- new big.jsonl
recs explorer                                  input:big.jsonl   fork:main   [?]
┌──────────────────────────────────────────────────────────────────────────────┐
│ (empty pipeline — press a to add a stage)                                    │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│Inspector: (select a stage)                                                   │
│Select a stage to inspect its output                                          │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:1
















------- new long.csv
│ 30 item30  30                                                                │
│ 31 item31  31                                                                │
│ 32 item32  32                                                                │
│ 33 item33  33                                                                │
│ 34 item34  34                                                                │
│ 35 item35  35                                                                │
│ 36 item36  36                                                                │
│ 37 item37  37                                                                │
│ 38 item38  38                                                                │
│ 39 item39  39                                                                │
│ 40 item40  40                                                                │
│ 41 item41  41                                                                │
│ 42 item42  42                                                                │
│ 43 item43  43                                                                │
│ 44 item44  44                                                                │
│ 45 item45  45                                                                │
│ 46 item46  46                                                                │
│ 47 item47  47                                                                │
│ 48 item48  48                                                                │
│ 49 item49  49                                                                │
│ 50 item50  50                                                                │
│... (57 total)                                                                │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:2

------- Tab j j
│ 30 item30  30                                                                │
│ 31 item31  31                                                                │
│ 32 item32  32                                                                │
│ 33 item33  33                                                                │
│ 34 item34  34                                                                │
│ 35 item35  35                                                                │
│ 36 item36  36                                                                │
│ 37 item37  37                                                                │
│ 38 item38  38                                                                │
│ 39 item39  39                                                                │
│ 40 item40  40                                                                │
│ 41 item41  41                                                                │
│ 42 item42  42                                                                │
│ 43 item43  43                                                                │
│ 44 item44  44                                                                │
│ 45 item45  45                                                                │
│ 46 item46  46                                                                │
│ 47 item47  47                                                                │
│ 48 item48  48                                                                │
│ 49 item49  49                                                                │
│ 50 item50  50                                                                │
│... (57 total)                                                                │
└──────────────────────────────────────────────────────────────────────────────┘
↑↓:scroll t:view Tab:back                                                 undo:2

------- Enter
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│ ↑↓:navigate  Space:toggle  ←→:prev/next record  y:copy       │
│ Esc:close                                                    │
└──────────────────────────────────────────────────────────────┘

------- size 132 38
│ 50 item50  50                                                                                                                    │
└... (57 total)────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
┌────────────────────────────────────────────────────────────────────────────────────────────────────────┐                    undo:2
│                                                                                                        │
│ Record #1 of 57                                                          [Esc] close  [←/→] prev/next  │
│                                                                                                        │
│   name: "item1"                                                                                        │
│   price: "1"                                                                                           │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│                                                                                                        │
│ ↑↓:navigate  Space:toggle  ←→:prev/next record  y:copy  Esc:close                                      │
│                                                                                                        │
└────────────────────────────────────────────────────────────────────────────────────────────────────────┘

------- size 80 24
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│                                                              │
│ ↑↓:navigate  Space:toggle  ←→:prev/next record  y:copy       │
│ Esc:close                                                    │
└──────────────────────────────────────────────────────────────┘

------- Escape Escape
│ 30 item30  30                                                                │
│ 31 item31  31                                                                │
│ 32 item32  32                                                                │
│ 33 item33  33                                                                │
│ 34 item34  34                                                                │
│ 35 item35  35                                                                │
│ 36 item36  36                                                                │
│ 37 item37  37                                                                │
│ 38 item38  38                                                                │
│ 39 item39  39                                                                │
│ 40 item40  40                                                                │
│ 41 item41  41                                                                │
│ 42 item42  42                                                                │
│ 43 item43  43                                                                │
│ 44 item44  44                                                                │
│ 45 item45  45                                                                │
│ 46 item46  46                                                                │
│ 47 item47  47                                                                │
│ 48 item48  48                                                                │
│ 49 item49  49                                                                │
│ 50 item50  50                                                                │
│... (57 total)                                                                │
└──────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help   undo:2

T14  orders.csv · X Down Enter · xclip records bytes under a disposable HOME

------- Down
┌────────────────────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2]                                                                  │
└────────────────────────────────────────────────────────────────────────────────────────────┘
┌────────────────────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached just now)                                             │
│#   name   price                                                                            │
│  1 東京     10                                                                             │
│  2 Paris  3                                                                                │
└────────────────────────────────────────────────────────────────────────────────────────────┘
a:add d:del e:edit S:save f:fork b:forks i:input x:export u:undo ?:help q:quit          undo:2
┌────────────────────────────────────────────────┐
│                                                │
│ Export Pipeline                   [Esc] cancel │
│                                                │
│   Pipe script                                  │
│     Multi-line shell script with | piping      │
│ (copied to clipboard)                          │
│ > Chain command                                │
│     Single-line recs chain command (copied to  │
│ clipboard)                                     │
│   Save to file                                 │
│     Write executable pipe script to a file     │
│                                                │
│ ↑↓:navigate  Enter:select  Esc:cancel          │
│                                                │
└────────────────────────────────────────────────┘

------- Enter
recs explorer                                       input:orders.csv (2 rec)   fork:main   [?]
┌────────────────────────────────────────────────────────────────────────────────────────────┐
│ recs fromcsv --header [2]                                                                  │
└────────────────────────────────────────────────────────────────────────────────────────────┘
┌────────────────────────────────────────────────────────────────────────────────────────────┐
│Inspector: fromcsv (2 records, cached just now)                                             │
│#   name   price                                                                            │
│  1 東京     10                                                                             │
│  2 Paris  3                                                                                │
└────────────────────────────────────────────────────────────────────────────────────────────┘
Copied chain command!                                                                   undo:2
















Clipboard bytes
recs chain fromcsv --header

T14  events.jsonl · x · xclip records bytes under a disposable HOME

------- x
recs explorer                                             input:events.jsonl   fork:main   [?]
┌────────────────────────────────────────────────────────────────────────────────────────────┐
│ (empty pipeline — press a to add a stage)                                                  │
└────────────────────────────────────────────────────────────────────────────────────────────┘
┌────────────────────────────────────────────────────────────────────────────────────────────┐
│Inspector: (select a stage)                                                                 │
│Select a stage to inspect its output                                                        │
└────────────────────────────────────────────────────────────────────────────────────────────┘
Copied pipe script!                                                                     undo:1


















Clipboard bytes
#!/usr/bin/env bash
```
