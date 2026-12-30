# Original native Explorer in tmux

```text
Native Explorer baseline at ddb3cdb, tmux 80x24.
Launch: recs explorer orders.csv (two data rows).

N4   i d

 recs explorer    Pipeline     main
 Inputs     Enter a file path or choose an input   d▏
 › orders.csv




















 ↑ ↓  Select     Enter  Confirm     Esc  Back     Ctrl+C  Quit

N8   d n

 recs explorer    Pipeline     main
 Delete stage?





















 ↑ ↓  Select     Enter  Confirm     Esc  Back     Ctrl+C  Quit

N7   e Ctrl+O

 recs explorer    Pipeline     main
 Edit: stage arguments   --header▏
 › 1 fromcsv --header   2 records
 Inspector     2 records     table    focus pipeline
  name   price
  東京   10
  Paris  3
















 ↑ ↓  Select     Enter  Confirm     Esc  Back     Ctrl+C  Quit

N6   a tochart Enter -k price --width 30 Enter

 recs explorer    Pipeline     main
   1 fromcsv --header   2 records
 › 2 tochart -k price --width 30
 Inspector     0 records     table    focus pipeline



















Invalid Explorer stage: tochart
```
