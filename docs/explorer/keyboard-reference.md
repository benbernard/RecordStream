# Explorer keyboard reference

The `▸` in a panel heading shows focus. `›` marks a selected item. Press `?` in either main panel for scrollable help. These tables also cover dialogs and the Vim editor.

## Pipeline and inspector

| Key | Action |
|---|---|
| `Tab` or `Shift+Tab` | Switch panels and clear any column selection when leaving the inspector |
| `a` / `A` | Insert after / before the selected stage |
| `e` | Edit a stage in place. Use `Ctrl+O` inside the form to replace the operation |
| `d` | Ask to delete. `y` or `Enter` confirms, `n` or `Esc` cancels |
| `Space` | Disable or enable the stage. A disabled stage passes its input through |
| `J` / `K` | Move the stage down / up |
| `r` | Recompute from here through the end. Also starts a paused saved command |
| `p` | Pin or unpin the stage for selective caching |
| `u` / `Ctrl+R` | Undo / redo a pipeline change |
| `f` | Create and switch to a fork through this stage |
| `b` / `i` | Manage forks / inputs |
| `S` | Name the session, or choose Rename or Save as new session |
| `x` | Send a multiline Bash script to the clipboard |
| `c` | Send a one-line pipeline to the clipboard unless a column is selected |
| `X` | Open the export picker |
| `v` | Open a disposable copy of the selected output in `$EDITOR` |
| `Ctrl+L` | Redraw the screen |
| `?` | Open Help. `j`, `k`, arrows, `Home`, `End` and page keys scroll. `?`, `Esc` or `q` closes it |
| `q` / `Ctrl+C` | Save and quit from a main panel. `Ctrl+C` cancels an open dialog |

With **pipeline focus**, press `k`, `h`, `↑` or `←` for the previous stage and `j`, `l`, `↓` or `→` for the next one. `Home` and `End` select the first or last stage. `PgUp` and `PgDn` jump through long pipelines. `Enter` focuses the inspector. `Esc` cancels a running job from the pipeline panel.

### Inspector

| Key | Action |
|---|---|
| `j` / `k`, `↓` / `↑` | Move down / up by a record, prettyprint line, schema field or text line |
| `PgDn` / `PgUp`, `Home` / `End` | Scroll a page or go to the beginning / end |
| `t` | Cycle table → prettyprint → JSON → schema. Rendered text stays in text mode |
| `h` / `l`, `←` / `→` | Highlight table columns or pan other views. From no highlight, `h` chooses the last column and `l` the first |
| `[` / `]` | Pan left / right. With a table column highlighted, use `h` / `l` or clear the selection first |
| `Enter` | Inspect the current record or text line in detail. In schema view, `Enter` or `F` opens Field Spotlight on the selected field |
| `Esc` | Clear the column selection, then return to the pipeline |

For a **highlighted column**, `g` drafts a filter matching the current record’s value, `s` drafts a sort, and `c` drafts a group with a count. `F` opens Field Spotlight. Use `j`/`k` or `↓`/`↑` to select a value. `Enter` drafts a filter on that value. `s` and `c` sort or group by the field. `q` or `Esc` goes back.

In **record detail**, use `j`/`k` or `↓`/`↑` for fields and `h`/`l` or `←`/`→` for records. `Space` or `Enter` folds and unfolds objects and arrays. `y` copies the selected value. `[` and `]` pan. Page keys, `Home` and `End` move within long records. `q` or `Esc` returns to the previous panel. The same controls work in a zoomed preview.

In **line detail** for text output, `j` / `l` or `↓` / `→` go to the next line. `k` / `h` or `↑` / `←` go back. Use `[` and `]` to pan and `y` to copy the line without terminal colors. Press `q` or `Esc` to close.

## Adding and editing

| Key | Action |
|---|---|
| Text in the picker | Search operation names and descriptions. Keep the `recs ` prefix for native operations |
| `↑` / `↓` | Change the highlighted operation |
| `Enter` or `Space` after a complete operation | Open the argument field. You may continue typing immediately after Space |
| `Ctrl+O` | From arguments, select another operation and carry over the existing arguments |
| `Enter` in arguments | Apply the draft. A bracketed paste can contain multiple stages separated by `\|`. One undo removes the entire edit |
| Unquoted `\|` at the end of arguments | Apply the stage and start another. Quote or backslash-escape a literal pipe |
| `Tab` / `Shift+Tab` | Cycle through form, input sample and output preview. The picker has only an input sample |
| `PgUp` / `PgDn` | Page through operation documentation |
| `Ctrl+D` / `Ctrl+U` | Scroll documentation down / up while focused on a sample. In insert mode `Ctrl+D` also scrolls at the end of the line |
| `Ctrl+E` when preview is off for this command | Explicitly request a sample execution. Check the arguments before running external commands or snippets |
| `Esc` in a sample | Return to the form |
| `Esc` in insert mode, then `Esc` again | Switch to normal mode, then discard the draft |
| `Ctrl+C` | Cancel the form directly |

In a sample, move with `j`/`k`, `↓`/`↑`, `Home` or `End`. `Enter` zooms into the selected record.

## Welcome, lists and confirmations

- On Welcome, `o` or `i` opens a file by path and `n` starts an empty pipeline. `q` or `Ctrl+C` quits.
- In a list, use `j`/`k` or `↓`/`↑` to choose, `Enter` to confirm and `Esc` to go back. `Home`, `End` and the page keys move through long lists. `[` and `]` pan long items.
- When opening a known file, choose a session or select **Start fresh**. `n` and `Esc` also start fresh.
- In the input list, `a` adds a path, `d` removes an input and `Enter` or `Space` switches. You must keep at least one input.
- In the fork list, `n` creates a named fork and `Enter` or `Space` switches. `d` asks to remove a fork. Confirm with `y` or `Enter`, cancel with `n` or `Esc`. The main fork stays available.
- In the large-file prompt, choose all, selective or no caching. `[` and `]` pan the path. `Esc` declines the file or cancels the pending change.
- In Export, select the pipe script, chain command or save-to-file option with `j`/`k`, arrows or repeated `x`/`X`. `[` and `]` pan the preview. `PgUp` and `PgDn` scroll it. `Enter` exports and `Esc` cancels.

## Vim text fields

Commands, arguments, paths, fork names and session names start in insert mode. In either mode, `Enter` submits. In normal mode, `Esc` clears a pending operator before it cancels the field.

| Insert mode | Action |
|---|---|
| Type or paste, `←` / `→` | Insert text or move the caret |
| `Backspace` / `Delete` / `Ctrl+H` | Delete the character behind the caret, following the original Explorer |
| `Ctrl+D` | Delete the character ahead |
| `Ctrl+A` / `Ctrl+E` | Go to start / end. In a guarded preview `Ctrl+E` controls execution |
| `Ctrl+U` / `Ctrl+K` | Clear the field / remove the suffix |
| `Ctrl+W` / `Ctrl+T` | Delete the preceding word / transpose the previous two characters |
| `Alt+B` / `Alt+F` | Previous / next word |

| Normal mode | Action |
|---|---|
| `h`, `l`, `←`, `→`, `0`, `$` | Move by character, to the start or to the end |
| `w`, `b`, `W`, `B`, `e`, `ge` | Next / previous word, whitespace-delimited word, end of this / previous word |
| `i`, `I`, `a`, `A`, `gi` | Insert here, at the start, after the cursor, at the end or at the last insertion point |
| `x`, `s`, `S`, `C`, `D` | Delete a character, substitute a character, replace the line, change or delete to the end |
| `d` or `c` then a motion, `dd`, `cc` | Delete or change a span or the whole line |
| `f`, `F`, `t`, `T` then a character | Find forward / backward or stop just short. Also works after `d` and `c` |
| `;` / `,` | Repeat / reverse the last find |
| `r` then a character, `~` | Replace the current character or toggle its case |
