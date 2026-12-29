# Building reports in native Explorer

```text
Native Explorer · two free-form tmux sessions during development at 80×24

The input files are examples. The lines between headings are capture-pane text.

The status row and tab delimiter display changed later. See the walkthrough for the release build.

------- access.log

2026-12-25T12:02:10Z GET /browse 200 187
2026-12-25T12:02:12Z POST /cart 500 380
2026-12-25T12:02:20Z GET /pay 503 900
2026-12-25T12:02:23Z GET /browse 200 110
2026-12-25T12:03:45Z POST /cart 500 587
2026-12-25T12:05:08Z POST /cart 200 301
2026-12-25T12:08:09Z GET /pay 429 221
2026-12-25T12:09:02Z GET /pay 503 999
2026-12-25T12:09:22Z GET /browse 404 19
2026-12-25T12:11:33Z GET /pay 500 431

------- recs explorer access.log

 recs explorer  /  access.log                                   undo 0  redo 0
 ▸ Pipeline             0/0 │ Inspector · input · 10 lines · text
────────────────────────────┼───────────────────────────────────────────────────
 (empty pipeline)           │ 2026-12-25T12:02:10Z GET /browse 200 187
 a  Add a stage             │ 2026-12-25T12:02:12Z POST /cart 500 380
 i  Choose input            │ 2026-12-25T12:02:20Z GET /pay 503 900
                            │ 2026-12-25T12:02:23Z GET /browse 200 110
                            │ 2026-12-25T12:03:45Z POST /cart 500 587
                            │ 2026-12-25T12:05:08Z POST /cart 200 301
                            │ 2026-12-25T12:08:09Z GET /pay 429 221
                            │ 2026-12-25T12:09:02Z GET /pay 503 999
                            │ 2026-12-25T12:09:22Z GET /browse 404 19
                            │ 2026-12-25T12:11:33Z GET /pay 500 431
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
 input                                                       10L cached · 0 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit

------- a  fromre  Enter  -k method,route,status,ms '(GET|POST) (\S+) (\d+) (\d+)$'

 recs explorer  /  access.log                                   undo 0  redo 0
 Edit: fromre · stage 1    Ctrl+O change operation
────────────────────────────────────────────────────────────────────────────────
 Args [insert] -k method,route,status,ms '(GET|POST) (\S+) (\d+) (\d+)$'▏
  recs fromre [options] <re> [<files>]
  The regex <re> is matched against each line of input (or lines of <files>).
  Each successful match results in one output record whose field values are
  the capture groups from the match. Lines that do not match are ignored. Keys
  are named numerically (0, 1, etc.) or as given by --key.
  $ recs fromre --key name,age '^Hello, my name is (.*) and I am (\d*) years?
  old$'
  $ recs fromre --key time '^(\d+)'
  --key, -k Comma separated list of key names. May be specified multiple
────────────────────────────────────────────────────── docs 1–9 / 12  PgUp/PgDn
   Input · 10 rows                      │   Output preview · 10 rows
   2026-12-25T12:02:10Z GET /browse 200…│   method=GET  ms=187  route=/browse  …
   2026-12-25T12:02:12Z POST /cart 500 …│   method=POST  ms=380  route=/cart  s…
   2026-12-25T12:02:20Z GET /pay 503 900│   method=GET  ms=900  route=/pay  sta…
   2026-12-25T12:02:23Z GET /browse 200…│   method=GET  ms=110  route=/browse  …
   2026-12-25T12:03:45Z POST /cart 500 …│   method=POST  ms=587  route=/cart  s…
   2026-12-25T12:05:08Z POST /cart 200 …│   method=POST  ms=301  route=/cart  s…
   2026-12-25T12:08:09Z GET /pay 429 221│   method=GET  ms=221  route=/pay  sta…

 Enter apply   | next stage   Tab preview   Esc normal   Esc twice cancel

------- Tab  Tab  Enter

 recs explorer  /  access.log                                   undo 0  redo 0
 Record #1 of 10     ←/→ previous/next    Space fold   y copy
────────────────────────────────────────────────────────────────────────────────
 ›   method  "GET"
     ms  "187"
     route  "/browse"
     status  "200"
















 j/k field   h/l record   [ ] pan   Space fold   y copy   q/Esc back

------- Esc  Esc  Enter  Tab  h  F

 recs explorer  /  access.log                                   undo 1  redo 0
 Field Spotlight · status   10 records · 5 unique
 Min 200.0    Mean 393.900    Max 503.0
    Value                                     Count        %
 ›  "200"                                         3    30.0%  █████
    "500"                                         3    30.0%  █████
    "503"                                         2    20.0%  ███
    "404"                                         1    10.0%  ██
    "429"                                         1    10.0%  ██














 j/k value   Enter filter   s sort   c collate   Esc back

------- Enter  Ctrl+U  --lang fast '{{status}} >= 400'  Enter

 recs explorer  /  access.log                                   undo 2  redo 0
 ▸ Pipeline             2/2 │ Inspector · grep · 7 records · table
────────────────────────────┼───────────────────────────────────────────────────
  1 fromre        10 cached │   #  method   ms     route     status
    -k 'method,route,status…│ › 1  POST     380    /cart     500
 ›2 grep           7 cached │   2  GET      900    /pay      503
    --lang fast '{{status}}…│   3  POST     587    /cart     500
                            │   4  GET      221    /pay      429
                            │   5  GET      999    /pay      503
                            │   6  GET      19     /browse   404
                            │   7  GET      431    /pay      500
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
 grep --lang fast '{{status}} >= 400'                         7 cached · 63 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit

------- Tab  l  l  l  c  append -a worst=max,ms  Enter

 recs explorer  /  access.log                                   undo 3  redo 0
 ▸ Pipeline             3/3 │ Inspector · collate · 3 records · table
────────────────────────────┼───────────────────────────────────────────────────
  1 fromre        10 cached │   #  count   route     worst
    -k 'method,route,status…│ › 1  2       /cart     587
  2 grep           7 cached │   2  4       /pay      999
    --lang fast '{{status}}…│   3  1       /browse   19
 ›3 collate        3 cached │
    -k route -a count -a 'w…│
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
                            │
 collate -k route -a count -a 'worst=max,ms'                  3 cached · 19 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit

------- a  sort -k count=-n|tochart -k count --label-key route --title Failures --width 40 --no-color  Enter

 recs explorer  /  access.log                                   undo 5  redo 0
 ▸ Pipeline             5/5 │ Inspector · tochart · 5 lines · text
────────────────────────────┼───────────────────────────────────────────────────
  1 fromre        10 cached │                 Failures
    -k 'method,route,status…│
  2 grep           7 cached │    /pay  █████████████████████████████ 4
    --lang fast '{{status}}…│   /cart  ██████████████▌ 2
  3 collate        3 cached │ /browse  ███████▎ 1
    -k route -a count -a 'w…│
  4 sort           3 cached │
    -k 'count=-n'           │
 ›5 tochart       5L cached │
    -k count --label-key ro…│
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
 tochart -k count --label-key route --title Failures --wid…  5L cached · 39 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit

------- k  k  k  e  Esc  F  4  r  5

 recs explorer  /  access.log                                   undo 5  redo 0
 Edit: grep · stage 2    Ctrl+O change operation
────────────────────────────────────────────────────────────────────────────────
 Args [normal] --lang fast '{{status}} >= ▏500'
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
   Input · 10 rows                      │   Output preview · 5 rows
   method=GET  ms=187  route=/browse  s…│   method=POST  ms=380  route=/cart  s…
   method=POST  ms=380  route=/cart  st…│   method=GET  ms=900  route=/pay  sta…
   method=GET  ms=900  route=/pay  stat…│   method=POST  ms=587  route=/cart  s…
   method=GET  ms=110  route=/browse  s…│   method=GET  ms=999  route=/pay  sta…
   method=POST  ms=587  route=/cart  st…│   method=GET  ms=431  route=/pay  sta…
   method=POST  ms=301  route=/cart  st…│
   method=GET  ms=221  route=/pay  stat…│

 Enter apply   | next stage   Tab preview   Esc normal   Esc twice cancel

------- Enter  End

 recs explorer  /  access.log                                   undo 6  redo 0
 ▸ Pipeline             5/5 │ Inspector · tochart · 4 lines · text
────────────────────────────┼───────────────────────────────────────────────────
  1 fromre        10 cached │                 Failures
    -k 'method,route,status…│
  2 grep           5 cached │  /pay  ███████████████████████████████ 3
    --lang fast '{{status}}…│ /cart  ████████████████████▋ 2
  3 collate        2 cached │
    -k route -a count -a 'w…│
  4 sort           2 cached │
    -k 'count=-n'           │
 ›5 tochart       4L cached │
    -k count --label-key ro…│
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
 tochart -k count --label-key route --title Failures --wid…  4L cached · 69 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit

------- X  Esc  S  Incidents by route  Enter  k  k  f  a  toprettyprint  Enter  Enter

 recs explorer  /  access.log  ·  Incidents by route            undo 8  redo 0
   main   [fork-1]
 ▸ Pipeline             4/4 │ Inspector · toprettyprint · 8 lines · text
────────────────────────────┼───────────────────────────────────────────────────
  1 fromre        10 cached │ --------------------------------------------------
    -k 'method,route,status…│ count = 2
  2 grep           5 cached │ route = "/cart"
    --lang fast '{{status}}…│ worst = 587
  3 collate        2 cached │ --------------------------------------------------
    -k route -a count -a 'w…│ count = 3
 ›4 toprettyprint 8L cached │ route = "/pay"
                            │ worst = 999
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
 toprettyprint                                               8L cached · 31 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit

------- b  k  Enter  Tab  t  t  t

 recs explorer  /  access.log  ·  Incidents by route            undo 8  redo 0
  [main]   fork-1
 Pipeline               3/5 │ ▸ Inspector · collate · 2 records · schema
────────────────────────────┼───────────────────────────────────────────────────
  1 fromre        10 cached │ Field             Filled  Types · Sample
    -k 'method,route,status…│ count             100%    number · 2, 3
  2 grep           5 cached │ route             100%    string · /cart, /pay
    --lang fast '{{status}}…│ worst             100%    number · 587, 999
 ›3 collate        2 cached │
    -k route -a count -a 'w…│
  4 sort           2 cached │
    -k 'count=-n'           │
  5 tochart       4L cached │
    -k count --label-key ro…│
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
 field 1/3   x+0                                              2 cached · 61 ms
 j/k scroll  h/l column or pan  [ ] pan  t view  Enter detail  Esc back  ? help

------- locations.tsv

store	item	qty	sold	shipping_cost
東京	paper	22	20	15.90
Paris	ruler	120	117	5.50
London	binder	100	58	10.50
東京	polybag	90	43	12.00
Montréal	paper	20	2	8.00
Paris	binder	7	6	1.80
Dublin	ruler	70	12	12.10

------- Open locations.tsv from Welcome, then Tab  h  F

 recs explorer  /  locations.tsv                                undo 0  redo 0
 Field Spotlight · store   7 records · 5 unique
    Value                                     Count        %
 ›  "Paris"                                       2    28.6%  █████
    "東京"                                        2    28.6%  █████
    "Dublin"                                      1    14.3%  ██
    "London"                                      1    14.3%  ██
    "Montréal"                                    1    14.3%  ██















 j/k value   Enter filter   s sort   c collate   Esc back

------- c  append -a inventory=sum,qty -a shipped=sum,sold

 recs explorer  /  locations.tsv                                undo 0  redo 0
 Edit: collate · stage 2    Ctrl+O change operation
────────────────────────────────────────────────────────────────────────────────
 Args [insert] -k store -a count -a inventory=sum,qty -a shipped=sum,sold▏
  recs collate [options] [files...]
  Take records, grouped together by --keys, and compute statistics (like
  average, count, sum, concat, etc.) within those groups.
  $ recs collate --key x --aggregator count
  $ recs collate --key date,hour --aggregator worst_latency=max,latency
  --key, -k Comma-separated list of key fields for grouping. May be a key spec
  or key group.
  --aggregator, -a Colon-separated aggregator specification in the form
  [<fieldname>=]<aggregator>[,<arguments>].
────────────────────────────────────────────────────── docs 1–9 / 33  PgUp/PgDn
   Input · 7 rows                       │   Output preview · 5 rows
   item=paper  qty=22  shipping_cost=15…│   count=2  inventory=112  shipped=63 …
   item=ruler  qty=120  shipping_cost=5…│   count=2  inventory=127  shipped=123…
   item=binder  qty=100  shipping_cost=…│   count=1  inventory=100  shipped=58 …
   item=polybag  qty=90  shipping_cost=…│   count=1  inventory=20  shipped=2  s…
   item=paper  qty=20  shipping_cost=8.…│   count=1  inventory=70  shipped=12  …
   item=binder  qty=7  shipping_cost=1.…│
   item=ruler  qty=70  shipping_cost=12…│

 Enter apply   | next stage   Tab preview   Esc normal   Esc twice cancel

------- Tab  Tab  Enter

 recs explorer  /  locations.tsv                                undo 0  redo 0
 Record #1 of 5     ←/→ previous/next    Space fold   y copy
────────────────────────────────────────────────────────────────────────────────
 ›   count  2
     inventory  112
     shipped  63
     store  "東京"
















 j/k field   h/l record   [ ] pan   Space fold   y copy   q/Esc back

------- Esc  Esc  |xform --lang fast '.available = .inventory - .shipped'  Enter

 recs explorer  /  locations.tsv                                undo 2  redo 0
 ▸ Pipeline             3/3 │ Inspector · xform · 5 records · table
────────────────────────────┼───────────────────────────────────────────────────
  1 fromcsv        7 cached │   #  available   count   inventory   shipped   st
    --header --delim '  '   │ › 1  49          2       112         63        東
  2 collate        5 cached │   2  4           2       127         123       Pa
    -k store -a count -a 'i…│   3  42          1       100         58        Lo
 ›3 xform          5 cached │   4  18          1       20          2         Mo
    --lang fast '.available…│   5  58          1       70          12        Du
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
                            │
 xform --lang fast '.available = .inv…  5/7 (71%) · 5 cached just now · 304 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit

------- a  sort -k available=-n|tochart -k available --label-key store --title 'Available by store' --width 45 --no-color  Enter

 recs explorer  /  locations.tsv                                undo 4  redo 0
 ▸ Pipeline             5/5 │ Inspector · tochart · 7 lines · text
────────────────────────────┼───────────────────────────────────────────────────
  1 fromcsv        7 cached │              Available by store
    --header --delim '  '   │
  2 collate        5 cached │   Dublin  ████████████████████████████████ 58
    -k store -a count -a 'i…│       東京  ███████████████████████████ 49
  3 xform          5 cached │   London  ███████████████████████▏ 42
    --lang fast '.available…│ Montréal  █████████▉ 18
  4 sort           5 cached │    Paris  ██▎  4
    -k 'available=-n'       │
 ›5 tochart       7L cached │
    -k available --label-ke…│
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
 tochart -k available --label-key store --title '…  7L cached just now · 27 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit

------- k  k  Tab  h

 recs explorer  /  locations.tsv                                undo 4  redo 0
 Pipeline               3/5 │ ▸ Inspector · xform · 5 records · table
────────────────────────────┼───────────────────────────────────────────────────
  1 fromcsv        7 cached │   #  count   inventory   shipped  ▸store
    --header --delim '  '   │ › 1  2       112         63       ▸東京
  2 collate        5 cached │   2  2       127         123      ▸Paris
    -k store -a count -a 'i…│   3  1       100         58       ▸London
 ›3 xform          5 cached │   4  1       20          2        ▸Montréal
    --lang fast '.available…│   5  1       70          12       ▸Dublin
  4 sort           5 cached │
    -k 'available=-n'       │
  5 tochart       7L cached │
    -k available --label-ke…│
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
 Column store · g grep  s sort  c collate  F spotlight  Esc clear
 j/k scroll  h/l column or pan  [ ] pan  t view  Enter detail  Esc back  ? help

------- Esc  Esc  a  grep --lang fast '.available >= 40'  Enter

 recs explorer  /  locations.tsv                                undo 5  redo 0
 ▸ Pipeline             4/6 │ Inspector · grep · 3 records · table
────────────────────────────┼───────────────────────────────────────────────────
  1 fromcsv        7 cached │   #  available   count   inventory   shipped   st
    --header --delim '  '   │ › 1  49          2       112         63        東
  2 collate        5 cached │   2  42          1       100         58        Lo
    -k store -a count -a 'i…│   3  58          1       70          12        Du
  3 xform          5 cached │
    --lang fast '.available…│
 ›4 grep           3 cached │
    --lang fast '.available…│
  5 sort           3 cached │
    -k 'available=-n'       │
  6 tochart       5L cached │
    -k available --label-ke…│
                            │
                            │
                            │
                            │
                            │
                            │
                            │
 grep --lang fast '.available >= 40'     3/7 (43%) · 3 cached just now · 22 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit

------- End

 recs explorer  /  locations.tsv                                undo 5  redo 0
 ▸ Pipeline             6/6 │ Inspector · tochart · 5 lines · text
────────────────────────────┼───────────────────────────────────────────────────
  1 fromcsv        7 cached │              Available by store
    --header --delim '  '   │
  2 collate        5 cached │ Dublin  ██████████████████████████████████ 58
    -k store -a count -a 'i…│     東京  ████████████████████████████▊ 49
  3 xform          5 cached │ London  ████████████████████████▋ 42
    --lang fast '.available…│
  4 grep           3 cached │
    --lang fast '.available…│
  5 sort           3 cached │
    -k 'available=-n'       │
 ›6 tochart       5L cached │
    -k available --label-ke…│
                            │
                            │
                            │
                            │
                            │
                            │
                            │
 tochart -k available --label-key store --title '…  5L cached just now · 18 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit

------- k  k  f  S  Stock available  Enter  a  tocsv -k store,inventory,shipped,available  Enter

 recs explorer  /  locations.tsv  ·  Stock available            undo 7  redo 0
   main   [fork-1]
 ▸ Pipeline             5/5 │ Inspector · tocsv · 4 lines · text
────────────────────────────┼───────────────────────────────────────────────────
  1 fromcsv        7 cached │ store,inventory,shipped,available
    --header --delim '  '   │ "東京",112,63,49
  2 collate        5 cached │ London,100,58,42
    -k store -a count -a 'i…│ Dublin,70,12,58
  3 xform          5 cached │
    --lang fast '.available…│
  4 grep           3 cached │
    --lang fast '.available…│
 ›5 tocsv         4L cached │
    -k 'store,inventory,shi…│
                            │
                            │
                            │
                            │
                            │
                            │
                            │
                            │
 tocsv -k 'store,inventory,shipped,available'       4L cached just now · 29 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit

------- X  Esc  b  Up  Enter  End  q  then recs explorer -s 'Stock available'

 recs explorer  /  locations.tsv  ·  Stock available            undo 7  redo 0
  [main]   fork-1
 ▸ Pipeline             6/6 │ Inspector · tochart · 5 lines · text
────────────────────────────┼───────────────────────────────────────────────────
  1 fromcsv        7 cached │              Available by store
    --header --delim '  '   │
  2 collate        5 cached │ Dublin  ██████████████████████████████████ 58
    -k store -a count -a 'i…│     東京  ████████████████████████████▊ 49
  3 xform          5 cached │ London  ████████████████████████▋ 42
    --lang fast '.available…│
  4 grep           3 cached │
    --lang fast '.available…│
  5 sort           3 cached │
    -k 'available=-n'       │
 ›6 tochart       5L cached │
    -k available --label-ke…│
                            │
                            │
                            │
                            │
                            │
                            │
 tochart -k available --label-key store --title 'A…  5L cached 26s ago · 18 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit
```

## A gigabyte of HTTP requests

I started with `recs explorer 'December edge requests.jsonl'` at 80×24. The file contains 1,409,024 generated requests, including 14,792 server errors. Each request has a timestamp, several service hops and a customer with a name and language. The generator in `test_requests_dashboard` records an independent tally as it writes the file.

I selected the last record while indexing. Then I returned to the pipeline and entered these four stages, one at a time.

```text
grep --lang fast '{{status}} >= 500'
collate -k service -a count
sort -k count=-n,service
tochart -k count --label-key service --width 43
```

The chart matched all seven counts. I saved the exported pipeline and ran it with the same native executable on `PATH`. Its output matched all 671 bytes of the cached color chart. The terminal view below strips color codes.

**Server errors by service**

```text
 recs explorer  /  December edge requests.jsonl                 undo 4  redo 0
 ▸ Pipeline             4/4 │ Inspector · tochart · 7 lines · text
────────────────────────────┼───────────────────────────────────────────────────
  1 grep       14792 cached │    payments  █████████████████████████ 3096
    --lang fast '{{status}}…│    tracking  █████████████████████████ 3096
  2 collate        7 cached │      search  ████████████████▋ 2064
    -k service -a count     │     baskets  █████████████▉ 1720
  3 sort           7 cached │     catalog  █████████████▉ 1720
    -k 'count=-n,service'   │     indexer  █████████████▉ 1720
 ›4 tochart       7L cached │ fulfillment  ███████████▏ 1376
    -k count --label-key se…│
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
 tochart -k count --label-key service --width 43    7L cached just now · 13 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit
```

I named the session `Gateway failures` and resumed it. Later I returned to the first stage with `Home`, forked with `f` and used `Tab h F End Enter` to filter on the last user-agent value. I entered the keys before the frequencies had finished loading.

**Spotlight scanning the filtered requests**

```text
 recs explorer  /  December edge requests.jsonl  ·  Gateway f…  undo 7  redo 0
 Field Spotlight · user_agent
 Computing frequencies… 1791 records scanned



















 Waiting for frequencies · Esc cancels navigation
 j/k value   Enter filter   s sort   c collate   Esc back
```

**Filter draft for the last value**

```text
 recs explorer  /  December edge requests.jsonl  ·  Gateway f…  undo 7  redo 0
 Edit: grep · stage 2    Ctrl+O change operation
────────────────────────────────────────────────────────────────────────────────
 Args [insert] --lang fast '{{user_agent}} eq "Desktop (서울)/4.9"'▏
  recs grep [options] <expression> [files...]
  Filter records where an expression evaluates to true. The expression is
  evaluated on each record with r set to the current Record object. Records
  for which the expression is truthy are passed through.
  --lang fast for native expressions, js (default) or python for snippets
  $ recs grep --lang js 'r.get("name") === "John"'
  $ recs grep --lang fast '{{price}} >= 10'
  --invert-match, -v Anti-match: records NOT matching the expression will be
  returned.
────────────────────────────────────────────────────── docs 1–9 / 17  PgUp/PgDn
   Input · 32 rows                      │   Output preview · 1 row
   at=2026-12-26T00:00:00  customer={"a…│   at=2026-12-26T00:01:09  customer={"…
   at=2026-12-26T00:00:03  customer={"a…│
   at=2026-12-26T00:00:06  customer={"a…│
   at=2026-12-26T00:00:09  customer={"a…│
   at=2026-12-26T00:00:12  customer={"a…│
   at=2026-12-26T00:00:15  customer={"a…│
   at=2026-12-26T00:00:18  customer={"a…│

 Enter apply   | next stage   Tab preview   Esc normal   Esc twice cancel
```

**Last matching request after Enter, Tab, End, Enter, End**

```text
 recs explorer  /  December edge requests.jsonl  ·  Gateway f…  undo 8  redo 0
 Record #344 of 344     ←/→ previous/next    Space fold   y copy
────────────────────────────────────────────────────────────────────────────────
         service  "indexer"
         span  "req-002231-hop-05"
     ▾ [6]  (3)
         duration  451
         service  "search"
         span  "req-002231-hop-06"
     method  "PUT"
     millis  3727
     referrer  "https://example.org/baskets/shipment/2231"
     region  "서울"
     request  1407159
     service  "baskets"
     status  500
   ▾ tags  (3)
       [0]  "staging"
       [1]  "op-47"
       [2]  "baskets"
     url  "/v2/baskets/receipt/2231/detail?currency=EUR"
 ›   user_agent  "Desktop (서울)/4.9"

 j/k field   h/l record   [ ] pan   Space fold   y copy   q/Esc back
```

## Adding late reports

The night shift logged 1,602 outages. A second file arrived later with reports from the same depots. The log and the late reports used different formats.

```text
2026-11-01T08:23:00Z EV-00001 depot="Salé" downtime=79 state=closed
```

```json
{"code":"EV-01602","depot":"Fort Lee","minutes":67,"status":"closed"}
```

I opened the log, parsed the lines with `fromre`, filtered closed outages of at least 30 minutes and grouped them by depot. To add the late reports, I selected the filter and pressed `A`. The new sort takes both the current stream (`-`) and the named file. Here are the six stages after adding the final sort and chart.

```text
fromre -k code,depot,minutes,status '(EV-\d+) depot="([^"]+)" downtime=(\d+) state=(\w+)$'
sort -k code - 'late reports.jsonl'
grep --lang fast '{{status}} eq "closed" && {{minutes}} >= 30'
collate -k depot -a count -a sum,minutes -a max,minutes
sort -k sum_minutes=-n
tochart -k sum_minutes --label-key depot --width 40 --title 'Downtime · min' --no-color
```

With 40 late reports, 907 outages met the filter. I named the session, saved the script and forked at the final sort. On the fork I changed `30` to `60` in the filter, then added `tocsv -k depot,count,sum_minutes,max_minutes`. I killed the tmux server at 140×46. Reopening at 80×24 returned me to the same fork, on row 8 of stage 5.

When I replaced the file with 61 late reports and reopened the session, both forks reused the 1,602 records from the log. The main chart now covers 923 closed outages totaling 59,657 minutes.

```text
 recs explorer  /  Équipe de nuit.log  ·  Depot outage report  undo 10  redo 0
  [main]   60+ min
 ▸ Pipeline             6/6 │ Inspector · tochart · 10 lines · text
────────────────────────────┼───────────────────────────────────────────────────
  1 fromre      1602 cached │              Downtime · min
    -k 'code,depot,minutes,…│
  2 sort        1663 cached │     Salé  █████████████████████████ 8137
    -k code - 'late reports…│   Québec  ███████████████████████▊ 7730
  3 grep         923 cached │     Rīga  ███████████████████████▏ 7507
    --lang fast '{{status}}…│ Fort Lee  ██████████████████████▋ 7372
  4 collate        8 cached │    İzmir  ██████████████████████▌ 7311
    -k depot -a count -a 's…│   Málaga  ██████████████████████▍ 7288
  5 sort           8 cached │   新北市  ██████████████████████▍ 7277
    -k 'sum_minutes=-n'     │     東京  █████████████████████▋ 7035
 ›6 tochart      10L cached │
    -k sum_minutes --label-…│
                            │
                            │
                            │
                            │
                            │
                            │
 Stage input changed                                10L cached just now · 9 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit
```

The 60-minute fork has 533 outages totaling 42,731 minutes. I checked each depot’s count, maximum and sum against the source data in Python. Both exported scripts reproduced the cached output byte for byte with each version of the file.

```text
 recs explorer  /  Équipe de nuit.log  ·  Depot outage report  undo 10  redo 0
   main   [60+ min]
 ▸ Pipeline             6/6 │ Inspector · tocsv · 9 lines · text
────────────────────────────┼───────────────────────────────────────────────────
  1 fromre      1602 cached │ depot,count,sum_minutes,max_minutes
    -k 'code,depot,minutes,…│ "Salé",81,6341,99
  2 sort        1663 cached │ "İzmir",67,5433,99
    -k code - 'late reports…│ "新北市",67,5405,99
  3 grep         533 cached │ "東京",66,5310,99
    --lang fast '{{status}}…│ "Québec",64,5195,99
  4 collate        8 cached │ "Fort Lee",66,5194,99
    -k depot -a count -a 's…│ "Málaga",62,4942,98
  5 sort           8 cached │ "Rīga",60,4911,98
    -k 'sum_minutes=-n'     │
 ›6 tocsv         9L cached │
    -k 'depot,count,sum_min…│
                            │
                            │
                            │
                            │
                            │
                            │
 Stage input changed                                 9L cached just now · 9 ms
 a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit
```

## Transit notices by priority

A transit office has an XML file of 2,103 notices and a separate directory of ten stops. A single notice can include several messages. Here is an entry from the XML and its matching lookup row.

```xml
<entry code="S03" route="R17" priority="3"><note>Stop closed</note><note>Bus bay 4</note></entry>
```

```json
{"code":"S03","stop":"Gare d’Ouest","zones":[0,1],"accessible":true}
```

I opened `Transit notices.data`, pressed `a` and added `fromxml --element entry --fk notices`. I added `join code code stops.jsonl` with `a` and tried a sample with `Ctrl+E`. In the joined table I moved to `priority` with `l` and pressed `F`.

```text
 recs explorer  /  Transit notices.data                         undo 2  redo 0
 Field Spotlight · priority   2103 records · 4 unique
 Min 0    Mean 1.501    Median 2    Max 3
    Value                                     Count        %
 ›  "1"                                         526    25.0%  ████
    "2"                                         526    25.0%  ████
    "3"                                         526    25.0%  ████
    "0"                                         525    25.0%  ████















 j/k value   Enter filter   s sort   c collate   Esc back
```

I moved down twice and pressed `Enter` to choose the string `"3"`, then `Enter` again to apply the filter. I used `tocsv --key=route,stop,note,note/#0,accessible,zones` to show both the full list of messages and its first element. On a fork through the filter I added `tohtml -k stop,route,note,zones,accessible`. I saved each script from `X`.

Back on the main branch, I moved to the third line of CSV and quit.

```text
 recs explorer  /  Transit notices.data                         undo 6  redo 0
  [main]   fork-1
 Pipeline               4/4 │ ▸ Inspector · tocsv · 527 lines · text
────────────────────────────┼───────────────────────────────────────────────────
  1 fromxml     2103 cached │›R17,"Gare d’Ouest","[""Stop closed"",""Bus bay 4""
    --element entry --fk no…│ R05,Lakeview,"[""Board at “Spruce”"",""夜間運休"",
  2 join        2103 cached │ R12,"Café du Parc","[""Bus bay 4""]","Bus bay 4",t
    code code stops.jsonl   │ R00,"North & 2nd","[""夜間運休"",""Use #11 & #12""
  3 explorer     526 cached │ R07,"Linienstraße","[""Skip inbound"",""Rail <-> b
    --match-json priority '…│ R14,"Gare d’Ouest","[""Use #11 & #12""]","Use #11
 ›4 tocsv       527L cached │ R02,Lakeview,"[""Rail <-> bus"",""Board at “Spruce
    '--key=route,stop,note,…│ R09,"Café du Parc","[""Stop closed"",""Bus bay 4""
                            │ R16,"North & 2nd","[""Board at “Spruce”""]","Board
                            │ R04,"Linienstraße","[""Bus bay 4"",""Skip inbound"
                            │ R11,"Gare d’Ouest","[""夜間運休"",""Use #11 & #12"
                            │ R18,Lakeview,"[""Skip inbound""]","Skip inbound",t
                            │ R06,"Café du Parc","[""Use #11 & #12"",""Stop clos
                            │ R13,"North & 2nd","[""Rail <-> bus"",""Board at “S
                            │ R01,"Linienstraße","[""Stop closed""]","Stop close
                            │ R08,"Gare d’Ouest","[""Board at “Spruce”"",""夜間
                            │ R15,Lakeview,"[""Bus bay 4"",""Skip inbound"",""Ra
                            │ R03,"Café du Parc","[""夜間運休""]","夜間運休",tru
 line 3/527   x+0                                   527L cached 32s ago · 9 ms
 j/k scroll  h/l column or pan  [ ] pan  t view  Enter detail  Esc back  ? help
```

After changing the name of stop S03 to Grand & Central in the lookup, I reopened the session. The cursor was still on the third line and the name had changed.

```text
 recs explorer  /  Transit notices.data                         undo 6  redo 0
  [main]   fork-1
 Pipeline               4/4 │ ▸ Inspector · tocsv · 527 lines · text
────────────────────────────┼───────────────────────────────────────────────────
  1 fromxml     2103 cached │›R17,"Grand & Central","[""Stop closed"",""Bus bay
    --element entry --fk no…│ R05,Lakeview,"[""Board at “Spruce”"",""夜間運休"",
  2 join        2103 cached │ R12,"Café du Parc","[""Bus bay 4""]","Bus bay 4",t
    code code stops.jsonl   │ R00,"North & 2nd","[""夜間運休"",""Use #11 & #12""
  3 explorer     526 cached │ R07,"Linienstraße","[""Skip inbound"",""Rail <-> b
    --match-json priority '…│ R14,"Grand & Central","[""Use #11 & #12""]","Use #
 ›4 tocsv       527L cached │ R02,Lakeview,"[""Rail <-> bus"",""Board at “Spruce
    '--key=route,stop,note,…│ R09,"Café du Parc","[""Stop closed"",""Bus bay 4""
                            │ R16,"North & 2nd","[""Board at “Spruce”""]","Board
                            │ R04,"Linienstraße","[""Bus bay 4"",""Skip inbound"
                            │ R11,"Grand & Central","[""夜間運休"",""Use #11 & #
                            │ R18,Lakeview,"[""Skip inbound""]","Skip inbound",t
                            │ R06,"Café du Parc","[""Use #11 & #12"",""Stop clos
                            │ R13,"North & 2nd","[""Rail <-> bus"",""Board at “S
                            │ R01,"Linienstraße","[""Stop closed""]","Stop close
                            │ R08,"Grand & Central","[""Board at “Spruce”"",""夜
                            │ R15,Lakeview,"[""Bus bay 4"",""Skip inbound"",""Ra
                            │ R03,"Café du Parc","[""夜間運休""]","夜間運休",tru
 Stage input changed                              527L cached just now · 12 ms
 j/k scroll  h/l column or pan  [ ] pan  t view  Enter detail  Esc back  ? help
```

I switched to the HTML fork with `b`. The HTML included `Grand &amp; Central`. Each script produced the saved bytes for its branch. A separate check parsed both reports and compared all 526 rows of each with the XML and stop directory.
