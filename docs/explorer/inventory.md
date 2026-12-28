# Explorer baseline audit

Compared the February TS components and docs with native ddb3cdb. Present means implemented, including bindings identified by code inspection. Broken includes partial implementations. See [80×24 tmux captures](captures/typescript.txt) for the interactive findings.

| Feature and keys | TS | Native baseline |
|---|---|---|
| File, -p/--pipeline, -s/--session by ID, --list, --clean | present | present |
| Welcome arrows, Enter resume, n new, o open, q quit | present | present |
| CSV, TSV, XML detection | present | present |
| JSONL/JSON/NDJSON direct inspection | broken without stage | present |
| Stage arrows, h j k l | present | missing horizontal keys |
| a after, A before, search, arrows, Enter | broken cancellation | broken cancellation |
| e arguments, change operation | arguments only | arguments only |
| Edit help, preview, Tab panels, Ctrl-D/U paging, Ctrl-E external | present | missing |
| d y/n, Space enable, J K reorder, r rerun | present | broken n and downstream invalidation on r |
| Counts, cached, computing, stale, error | broken text count | missing states, blocking computation |
| Enter/Tab focus, Esc back, j k arrows, t table/pretty/json/schema | present | broken schema scroll bound |
| Table h l arrows, Esc clear, g s c quick edit | broken c | broken immediate commit, grep tests presence |
| F distribution, j k arrows | present | broken raw list |
| Detail Enter, j k h l arrows, Space expand, y copy, Esc/q | present | partial tree controls |
| u Ctrl-R history, 200 entries | present | present |
| f fork, b manager, arrows Enter switch, d delete | present | broken prefix and missing manager delete |
| i inputs, a add, d remove | present | missing removal |
| S name, autosave and reload | broken name lookup | broken name lookup, cursor-only saves, text cache |
| Large file all/selective/none, p pin | present | broken unbounded reads |
| x script, c command, X picker, file | present | broken fork export |
| v editor and return | present | exits |
| ? help, Esc/q close, q/Ctrl-C quit | broken clipping | missing q close |
| Vim insert arrows, Backspace/Delete, Ctrl-A/E/H/D/K/U/W/T, Esc normal, Esc cancel, Enter submit | present | present |
| Vim h l 0 $ w b W B e ge gi i I a A x s S C D c d f F t T ; , r ~ | present | present |

## Reproductions

Use a CSV with header name,price and rows 東京,10 and Paris,3. Wait for the table before typing.

1. Tab, l, c, Esc twice. The tentative collate survives cancellation. The resulting count,countAll aggregator raises “expected 0, got 1”. Confirming the default also selects this invalid argument.
2. Add totable via a, totable, Enter twice. The title says 0 rec above four populated output lines. The table also misaligns the price after 東京.
3. At 80×24 press ?. The first visible command is F. Earlier shortcuts are above the visible area.
4. S, trial, Enter, q, then explorer -s trial. TS opened a blank pipeline. The documented ID and the displayed name are different.
5. In native, add an operation, cancel the argument editor, then inspect the list. The empty stage remains. Save a text output and resume it. The manifest drops lines. Move only the cursor after a save and quit. The old position returns.
6. Native f at a CSV reader creates an empty stage list. Add sort and export. The reader is absent. On a populated pipeline r invalidates only the cursor, leaving old descendants selectable.

I could not reproduce a general inability to insert or edit in TS. Adding sort between fromcsv and totable and editing to -k name reordered the rendered output correctly. No specific historical bug IDs or predecessor transcript were supplied. Native-only findings include code inspection.
