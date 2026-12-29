# Explorer baseline inventory

This records the behavior **before** the builder changes. The comparison is between the TypeScript tree and native PR 111 at `ddb3cdb`. It includes the four Explorer guides, CLI, React handlers (including keys absent from Help), hooks, engine and persistence. **Present** means wired in the implementation. **Broken** includes partial implementations. **Missing** means no such control or facility. A row can list working and broken parts separately. The cases below distinguish terminal observations from code findings.

See the [verification guide](testing.md) for a regression test index and deliberate changes in the new native version.

## Launch and sessions

| Feature and keys | TypeScript | Native baseline |
|---|---|---|
| `explorer [file]`, `-h` / `--help`, `--clean` after 7 days | Present | Present |
| `-p` / `--pipeline` with or without file | Broken T1 | Present for simple commands, broken for literal pipes and pasted `recs` prefixes N1 |
| `-s` / `--session` ID | Broken T2 | Present for valid IDs, broken for text and missing caches N2 |
| `--list` with ages and stage counts, naming via `S` | Broken T2, T3 | Broken N2, names hide IDs |
| Welcome `o` path, text, Backspace/Delete, Enter, Esc, `n` new, `q` / Ctrl+C quit | Present | Present, `o` opens combined input form, Esc bypasses Welcome |
| Welcome recent sessions, ↑/↓ or `k j`, Enter to resume | Broken T2 | Present |
| Same file picker, ↑/↓ or `k j`, Enter resume or start fresh, Esc fresh | Broken T2 | Missing |
| `S` name, then ↑/↓ or `k j`, Enter rename or save as new, Esc cancel | Broken T3 | Present for naming only, missing copy and chooser |
| Autosave structural changes, 30 s backup, saved history and cache | Broken T2, T3, T4 | Broken N2, N3 |
| CSV header, TSV tab, XML auto-reader by extension | Present | Present |
| JSON, JSONL, NDJSON directly visible without a reader | Broken T5 | Present |
| `i` inputs, ↑/↓ or `k j`, Enter/Space switch, `a` add path, `d` remove except last, Esc back | Present | Broken N4, mixed path/list focus, missing Space and removal |
| Large file notice (>100 MiB), danger (>1 GiB), size, row and storage estimates | Broken T6 | Broken N5, prompt without estimates |
| ↑/↓ or `k j`, Enter all/selective/none, Esc cancel large file, `p` toggle pin | Present via input switcher, broken for launch T6 | Broken N5 |

## Pipeline and forms

| Feature and keys | TypeScript | Native baseline |
|---|---|---|
| Stage list, args, selected stage, counts and status | Broken T4, T7 | Broken N6 |
| Selected output relative to first-stage count, cache age | Present for record outputs | Missing |
| Stage ↑/← or `k h`, ↓/→ or `j l` | Present | Present vertically, missing horizontal equivalents |
| `a` insert after, `A` before, fuzzy name/description picker, ↑/↓ and Enter | Broken T8, T9 | Broken N7, name only |
| Groups, operation synopsis, flags, examples, input sample | Present | Missing |
| Space after command to edit inline, type an unquoted pipe to add next | Broken T10 | Missing |
| Delete `recs ` prefix to enter an external program, Ctrl+E preview opt-in | Present | Missing from picker, arbitrary names executed via CLI or saved config |
| `e` edit arguments, Enter apply, Esc twice cancel | Present for existing args, broken T8, T10 | Present for existing args, broken N7 |
| Change operation in place, keep downstream | Missing | Missing |
| Debounced preview, error, Tab through form/input/output (add has input only), Ctrl+D/Ctrl+U doc paging | Present, Ctrl+D conflicts with forward delete in text, Ctrl+U clears text there | Missing |
| Preview ↑/↓ or `k j`, Enter zoom, `h l` or ←/→ previous/next, `k j` or ↑/↓ field, Space fold, Esc back | Present | Missing |
| `d` confirm with `y`/Enter or `n`/Esc, Space toggle, `J K` down/up | Present | Broken N8, `n` ignored |
| `r` rerun from cursor, reuse prefix, invalidate suffix, errors stop descendants | Broken T11 | Broken N6, N8 |
| `u` undo, Ctrl+R redo, 200 structural changes including inputs/forks, depth | Present, persistence broken T2 | Present, depth missing, cache lost on undo |
| `f` immediate fork at cursor, tabs, common cached prefix | Broken T11 | Broken N9, asks for a name |
| `b` manager, ↑/↓ or `k j`, Enter/Space switch, `n` name new, `d` delete with `y`/Enter or `n`/Esc, Esc close | Broken T11 | Broken N9, switch only |
| `?` help, `?`/Esc/`q` close | Broken T7 | Broken N10, `q` ignored |
| `q`/Ctrl+C save and quit, Ctrl+C inside modal cancels | Present | Broken N3, Ctrl+C in modal exits |

## Inspector and exports

| Feature and keys | TypeScript | Native baseline |
|---|---|---|
| Enter/Tab from pipeline, Tab toggles focus, Esc clears highlight then returns | Present | Present |
| `j k` or ↓/↑ scroll, `t` table → prettyprint → JSON → schema | Broken T7, T12 | Broken N10, schema bound to row count, pretty rows clipped |
| Schema names, types, % populated, samples | Present | Present |
| Text output lines for formatters | Broken T4 | Broken N2, N6, N10 |
| Table `h l` or ←/→ highlight, Esc clear | Present, clipping T7 | Present |
| `g s c` quick grep current value, sort, group with count, editable defaults | Broken T8, T13 | Broken N11 |
| `F` Field Spotlight, frequencies, percentages, minimum, mean, median, maximum, null count, ↑/↓ or `k j`, Enter filter, `s c` sort/group, Esc | Broken T13, first 20 only | Broken N11, list of raw values |
| Enter opens tree, ↑/↓ or `k j` fields, ←/→ or `h l` records, Space expand, `y` copy, `q`/Esc close | Present | Broken N10, Enter folds, missing record keys, Space and `q` |
| `x` multi-line script, `c` one-liner unless grouping, `X` picker, ↑/↓ or `k j`, Enter copy script/chain or save file, Esc | Broken T14 | Broken N9, N12, also supports cycling `x X` in picker |
| Clipboard request and fallback | Present for platform helper, missing the commented fallback | Present OSC 52, missing helper fallback, has save-to-file |
| `v` open JSONL in `$EDITOR`, return and clean up | Broken T15 | Broken N13 |

## Line editing

| Keys | TypeScript | Native baseline |
|---|---|---|
| Vim text input in add, edit, input path, fork name and save name. Enter submit, Esc normal, Esc again cancel, Esc clears pending action | Present (Welcome path is plain text) | Present |
| Insert text and paste, ←/→, Backspace/Delete erase behind, Ctrl+H erase behind, Ctrl+D forward, Ctrl+A/E home/end, Ctrl+K kill suffix, Ctrl+U clear, Ctrl+W word back, Ctrl+T transpose, Alt+B/F word motion | Present, paste into commands broken T9, T10 | Present |
| Ctrl+L pass-through, Tab/↑/↓/Ctrl+C routed to parent | Present, Ctrl+L has no redraw handler | Present, Ctrl+L has no redraw handler |
| Normal `h l` or arrows, `0 $ w b W B e ge`, `gi`, `i I a A`, `x s S C D` | Present | Present |
| `d`/`c` + motion, `dd cc`, `f F t T` + char (alone or with operator), `; ,` repeat/reverse, `r` replace, `~` case | Present | Present |


## Reproduce the TypeScript findings

Build with `bun install --frozen-lockfile --ignore-scripts && bun run build`. Run `bin/recs explorer` in tmux with a disposable HOME and `EDITOR=/bin/true`. For `orders.csv` use the header `name,price` followed by `東京,10` and `Paris,3`. For `events.jsonl` write one JSON object per line. Unless testing lost input, wait until the record count appears before sending keys. The [initial captures](captures/typescript.md) and [additional runs](captures/typescript-audit.md) are actual `tmux capture-pane -p` output. The latter labels input batches, with `@` indicating literal text.

| ID | Steps | Observed result |
|---|---|---|
| T1 | `-p 'sort -k name \| totable' orders.csv` | Only the auto-added reader appears. Without a file the app starts at Welcome. |
| T2 | Save, quit, find the ID in the session directory, then try `-s ID`, no args and the same file separately | Blank pipeline, “No recent sessions”, and a fresh pipeline respectively. The picker callback just dismisses. A name in place of the ID also opens blank. |
| T3 | `S`, `nova`, Enter, `q`, then `--list` | Two named entries for one save. Neither displays a usable ID. |
| T4 | Add `totable` with `a`, `totable`, Enter twice. Quit and check that stage's cache file | Four rendered lines but “0 rec” in the title. The JSONL cache writer persists zero rows and discards text. |
| T5 | Open `events.jsonl`, Tab | “Select a stage” even though direct inspection is documented. |
| T6 | `truncate -s 106000000 big.jsonl` then open it directly | No large file choice. Only the add-input dialog checks the threshold. |
| T7 | At 80×24 press `?`. Close and open CSV with 57 rows. Resize to 132×38 and back. Compare the price column of `orders.csv` | First shortcuts and pipeline clip offscreen. Rows end at 50. Wide characters shift the next cell. |
| T8 | `Tab l c` then Esc twice. Also try `A sort Enter Esc Esc` on the reader | A cancelled draft remains. Before the reader it attempts to parse CSV as JSON. |
| T9 | While the first CSV frame is changing, send `a`, `sort`, Enter, `-k name`, Enter with short pauses | Intermittently selects `annotate` or drops input. Reproduced under host load. |
| T10 | Edit a sort, Ctrl+U, paste `-k 'a\|b'` | Opens Add Stage, commits `-k ab` and loses the literal pipe. |
| T11 | Press `f` on the reader, add `sort -k name`, then `b k Enter` | Empty fork with previous output still visible. Sort fails on raw CSV. Returning to main loses the cursor and leaves the other fork's error. |
| T12 | On `orders.csv`, Tab, `j`, Enter | Detail still opens record 1. The inspector does not handle the scroll keys in Help. |
| T13 | Tab, `l g`, Enter. Repeat from reader with `l F` then Enter. Try `l c` and confirm | Grep uses an expression rejected by JS. Collate uses `count,countAll` which takes one argument too many. The Spotlight actions reuse these defaults. |
| T14 | On a file pipeline choose `X` then chain. In a record-only session with no stages export the script | Chain omits the input. The empty pipeline exports only a shebang. Captured both via a temporary `xclip` helper. |
| T15 | With `EDITOR=/bin/true` press `v` on the CSV stage | The process exits instead of returning to the same view. |

**Could not reproduce** a general inability to insert in the middle or to change existing arguments. With the modal settled, inserting `sort -k name` between `fromcsv` and `totable` correctly put Paris first. Tree navigation with Right also worked. No more specific historical failure list was supplied. The audit does not count guesses about those failures as reproductions.

## Native baseline cases

These additional findings follow from the native handlers, executor and serialization at `ddb3cdb`. Run the same recipes with the native executable. The regression suite exercises them with a private home. The [native baseline captures](captures/native-baseline.md) show the input, deletion, replacement and chart failures.

| ID | Reproduction and failure |
|---|---|
| N1 | Pass `-p "recs sort -k '\|' \| recs totable"`. Splitting the already-tokenized array mistakes a quoted pipe for a separator and `recs` for a stage. |
| N2 | Save a named session containing `totable`, then `--list`, `-s NAME`, `-s ID`. Name lookup fails. A resumed renderer has no lines. Remove a cache file and resume to see an empty pane. |
| N3 | Open a file and quit without an edit, or move the cursor only after saving. The session or movement is missing. Kill immediately after an edit to lose the two-second debounce window. |
| N4 | `i`, `a` or `d`. The letter is entered as part of the path, not a list action. |
| N5 | On a ≥1 GiB file choose none. The entire source is read and parsed synchronously. Esc on a second large file discards the current session in memory. |
| N6 | Add `tochart` or a slow or failing stage and look at the stage list. It lacks per-stage running, stale and error state. Execution blocks input. The stage runner does not cover every native CLI operation. |
| N7 | `a sort Enter Esc Esc` commits the empty draft. `e` cannot change the operation. An invalid quote has no stage context. |
| N8 | `d n` leaves the question up. Change the source and `r` on the first of two cached stages. The second keeps old output. |
| N9 | `f` at the reader, name it, add sort and export. The reader is absent. Switch via `b` to lose the cursor. `d` in the manager does nothing. |
| N10 | `? q` does not close Help. On one record with many fields scroll schema and prettyprint or try a wide line. Tree record switching and horizontal scrolling are absent. |
| N11 | Tab, `l F` shows raw values. `g` tests presence only. Quick actions skip editing entirely. |
| N12 | Export a chain or an implicit JS snippet. Chain omits the input and a native shell invocation can select a different language. |
| N13 | `v` launches an editor then exits. |
