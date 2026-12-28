//! A terminal owns its input only for the lifetime of this guard. Restore
//! raw mode, cursor and the original screen on every exit path.
use super::{executor, inspect, model::*, search, session};
use base64::Engine;
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{self, KeyCode as K, KeyEvent, KeyEventKind, KeyModifiers},
    execute, queue,
    style::{Color, Print, ResetColor, SetForegroundColor},
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use serde_json::{json, Value as V};
use std::{
    collections::HashSet,
    io::{self, IsTerminal, Write},
    path::Path,
    time::{Duration, Instant},
};
use unicode_width::UnicodeWidthChar;

struct Screen;
impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), ResetColor, Show, LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}
const HELP: &[(&str, &str)] = &[
    ("j k ↑ ↓", "Move between stages or records"),
    ("a A", "Add a stage after or before the cursor"),
    ("d e Space", "Delete, edit or toggle a stage"),
    ("J K", "Move a stage down or up"),
    ("r p", "Run from the cursor or pin the result"),
    ("Enter Tab Esc", "Inspect a record, switch focus or go back"),
    ("t", "Cycle table, pretty, JSON and schema views"),
    ("h l ← →", "Highlight a column"),
    (
        "g s c F",
        "Filter, sort, group or inspect the highlighted field",
    ),
    ("u Ctrl+R", "Undo or redo a change"),
    ("x c X", "Copy a script, copy a command or choose an export"),
    ("y", "Copy the selected value in record detail"),
    ("v", "Open inspector records in $EDITOR and quit"),
    ("S", "Save or rename the session"),
    ("f b", "Create or switch fork"),
    ("i", "Open a file or switch input"),
    ("?", "Toggle help"),
    ("q Ctrl+C", "Quit"),
];

fn clip(s: &str, w: usize) -> String {
    let mut width = 0;
    let mut value = String::new();
    for c in s.chars() {
        let c = if c.is_control() { ' ' } else { c };
        let n = c.width().unwrap_or(0);
        if width + n > w {
            break;
        }
        width += n;
        value.push(c);
    }
    value.push_str(&" ".repeat(w - width));
    value
}
struct View<'a> {
    base: &'a Path,
    s: V,
    data: V,
    modal: &'static str,
    query: String,
    vim: V,
    message: String,
    scroll: usize,
    selected: usize,
    dirty: Option<Instant>,
    approved: HashSet<String>,
    collapsed: HashSet<String>,
}
impl View<'_> {
    fn action(&mut self, a: V) {
        if reduce(&mut self.s, &a)
            && (EDITS.contains(&text(&a["type"]))
                || matches!(text(&a["type"]), "UNDO" | "REDO" | "SET_SESSION_NAME"))
        {
            self.dirty = Some(Instant::now());
        }
    }
    fn refresh(&mut self, execute: bool) {
        self.scroll = 0;
        self.message.clear();
        self.data = V::Null;
        let input_id = text(&self.s["activeInputId"]);
        let source = &self.s["inputs"][input_id]["source"];
        if source["kind"] == "file"
            && !self.approved.contains(input_id)
            && std::fs::metadata(text(&source["path"])).is_ok_and(|m| m.len() > 100 * 1024 * 1024)
        {
            self.open("Large file");
            self.message="Explorer loads records into memory. Choose a cache policy, or press Esc to cancel.".into();
            return;
        }
        let k = text(&self.s["cursorStageId"]).to_owned();
        let records = if k.is_empty() {
            let id = text(&self.s["activeInputId"]);
            let input = &self.s["inputs"][id];
            if input.is_null() {
                return;
            }
            executor::load(input).map(|v| executor::result(v, vec![], id, "", Instant::now()))
        } else if execute {
            executor::execute(&mut self.s, &k)
        } else {
            Ok(output(&self.s, &k).clone())
        };
        match records {
            Ok(v) => self.data = v,
            Err(e) => self.message = e.to_string(),
        }
    }
    fn choices(&self) -> Vec<(String, String)> {
        match self.modal {
            "Add Stage" | "Insert Stage" => {
                let mut scored: Vec<_> = include_str!("../../options.tsv")
                    .lines()
                    .filter_map(|l| l.split('\t').next())
                    .filter(|s| !s.contains('/'))
                    .chain(["parsedate", "expandjson", "fromxls", "tochart"])
                    .map(|n| (search::rank(&self.query, n, n), n))
                    .filter(|(score, _)| *score > 0)
                    .collect();
                scored.sort_by_key(|(score, n)| (std::cmp::Reverse(*score), *n));
                scored
                    .into_iter()
                    .map(|(_, n)| (n.into(), n.into()))
                    .collect()
            }
            "Export" => [
                ("script", "Copy pipe script"),
                ("chain", "Copy chain command"),
                ("file", "Save pipe script to a temporary file"),
            ]
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect(),
            "Large file" => ["all", "selective", "none"]
                .into_iter()
                .map(|n| (n.into(), format!("Cache {n}")))
                .collect(),
            "Welcome" => session::sessions(self.base)
                .iter()
                .map(|m| {
                    (
                        text(&m["sessionId"]).into(),
                        format!(
                            "{}    {}",
                            m["name"].as_str().unwrap_or(text(&m["sessionId"])),
                            text(&m["pipelineSummary"])
                        ),
                    )
                })
                .collect(),
            "Forks" | "Inputs" => {
                let (map, key) = if self.modal == "Forks" {
                    ("forks", "name")
                } else {
                    ("inputs", "label")
                };
                self.s[map]
                    .as_object()
                    .into_iter()
                    .flat_map(|m| m.iter())
                    .map(|(k, v)| (k.clone(), text(&v[key]).into()))
                    .collect()
            }
            _ => vec![],
        }
    }
    fn rows(&self, w: usize, h: usize) -> Vec<String> {
        let ids = path(&self.s);
        let panel = text(&self.s["focusedPanel"]);
        let mut rows = vec![format!(
            " recs explorer    {}     {}     {}",
            "Pipeline",
            text(&self.s["forks"][text(&self.s["activeForkId"])]["name"]),
            text(&self.s["sessionName"])
        )];
        if !self.modal.is_empty() {
            let label = match self.modal {
                "Welcome" => {
                    "Welcome to recs explorer    [o] Open file    [n] New empty pipeline    [q] Quit    Enter  Resume"
                }
                "Add Stage" | "Insert Stage" => "Add Stage     Search",
                "Edit" => "Edit: stage arguments",
                "Inputs" => "Inputs     Enter a file path or choose an input",
                _ => self.modal,
            };
            let mut rendered = self.query.clone();
            let mut mode = "";
            if matches!(
                self.modal,
                "Edit" | "Inputs" | "Add Stage" | "Insert Stage" | "Save" | "Fork"
            ) {
                let col = self.vim["cursorOffset"].as_u64().unwrap_or_default() as usize;
                let byte = rendered
                    .char_indices()
                    .nth(col)
                    .map_or(rendered.len(), |(i, _)| i);
                rendered.insert(byte, '▏');
                if self.vim["mode"] == "normal" {
                    mode = " [normal]";
                }
            }
            rows.push(format!(" {label}{mode}   {rendered}"));
            if self.modal == "Help" {
                rows.extend(HELP.iter().map(|(k, d)| format!("  {k:<22}{d}")));
            }
            let offset = self.selected.saturating_sub(h.saturating_sub(7));
            rows.extend(
                self.choices()
                    .into_iter()
                    .enumerate()
                    .skip(offset)
                    .take(h.saturating_sub(5))
                    .map(|(i, (_, s))| {
                        format!(" {} {s}", if i == self.selected { "›" } else { " " })
                    }),
            );
            if self.modal == "Export" {
                let cmd = export(
                    &self.s,
                    &V::Null,
                    if self.selected == 1 {
                        "chain"
                    } else {
                        "script"
                    },
                );
                rows.extend(cmd.lines().map(str::to_owned));
                rows.push(" Enter  Export    Esc  Back".into());
            }
            if self.modal == "Detail" {
                let record = &self.data["records"][self.scroll];
                rows.extend(
                    inspect::tree(record, &self.collapsed)
                        .iter()
                        .enumerate()
                        .skip(offset)
                        .map(|(i, t)| {
                            format!(
                                " {} {}{}  {}",
                                if i == self.selected { "›" } else { " " },
                                "  ".repeat(t["depth"].as_u64().unwrap_or(0) as usize),
                                text(&t["label"]),
                                if t["isContainer"] == true {
                                    format!("({})", t["childCount"])
                                } else {
                                    inspect::display(&t["value"])
                                }
                            )
                        }),
                );
            }
            if self.modal == "Field" {
                let field = self.field();
                rows.extend(
                    list(&self.data["records"])
                        .iter()
                        .skip(self.scroll)
                        .take(h)
                        .map(|r| inspect::display(&r[field])),
                );
            }
            if !matches!(self.modal, "Add Stage" | "Insert Stage" | "Edit") {
                return rows;
            }
        }
        if ids.is_empty() {
            rows.push(" (empty pipeline)    press a to add a stage".into());
        }
        let max = (h / 3).max(1);
        let pos = ids
            .iter()
            .position(|k| *k == self.s["cursorStageId"])
            .unwrap_or_default();
        for (i, id) in ids
            .iter()
            .enumerate()
            .skip(pos.saturating_sub(max - 1))
            .take(max)
        {
            let cfg = &self.s["stages"][text(id)]["config"];
            let args = list(&cfg["args"])
                .iter()
                .map(text)
                .collect::<Vec<_>>()
                .join(" ");
            let flag = if cfg["enabled"] != true {
                " (disabled)"
            } else {
                ""
            };
            let pinned = if list(&self.s["cacheConfig"]["pinnedStageIds"]).contains(id) {
                " *"
            } else {
                ""
            };
            let d = delta(&self.s, text(id));
            let count = if d.is_null() {
                String::new()
            } else {
                format!("   {} records", d["outputCount"])
            };
            rows.push(format!(
                " {} {} {} {args}{flag}{pinned}{count}",
                if i == pos { "›" } else { " " },
                i + 1,
                text(&cfg["operationName"])
            ));
        }
        let records = list(&self.data["records"]);
        let lines = list(&self.data["lines"]);
        let fields = list(&self.data["fieldNames"]);
        let mode = text(&self.s["inspector"]["viewMode"]);
        rows.push(format!(
            " Inspector     {} records     {mode}    focus {panel}",
            records.len().max(lines.len())
        ));
        if !lines.is_empty() {
            rows.extend(
                lines
                    .iter()
                    .skip(self.scroll)
                    .take(h)
                    .map(|l| text(l).to_owned()),
            );
        } else if mode == "schema" {
            rows.extend(
                inspect::schema(&self.data)
                    .iter()
                    .skip(self.scroll)
                    .take(h)
                    .map(|f| {
                        format!(
                            " {:<25} {:>3}%  {}   {}",
                            text(&f["name"]),
                            f["populatedPct"],
                            f["types"],
                            f["sampleValues"]
                        )
                    }),
            );
        } else if mode == "json" || mode == "pp" {
            for r in records.iter().skip(self.scroll).take(h) {
                if mode == "pp" {
                    rows.extend(
                        serde_json::to_string_pretty(r)
                            .unwrap()
                            .lines()
                            .map(str::to_owned),
                    );
                } else {
                    rows.push(r.to_string());
                }
                if rows.len() > h {
                    break;
                }
            }
        } else {
            let widths = inspect::widths(fields, &records[..records.len().min(64)]);
            let col = self.s["inspector"]["highlightedColumn"]
                .as_u64()
                .map(|n| n as usize);
            let mut first = 0;
            let mut used = 0;
            for i in (0..=col.unwrap_or_default().min(widths.len().saturating_sub(1))).rev() {
                used += widths.get(i).copied().unwrap_or_default() + 3;
                if used > w {
                    break;
                }
                first = i;
            }
            let table = |row: Option<&V>| {
                let mut line = String::new();
                for (i, f) in fields.iter().enumerate().skip(first) {
                    let value =
                        row.map_or_else(|| text(f).into(), |r| inspect::display(&r[text(f)]));
                    line.push_str(if col == Some(i) { " ▸" } else { "  " });
                    line.push_str(&clip(&value, widths[i]));
                    if line.len() > w * 4 {
                        break;
                    }
                }
                line
            };
            rows.push(table(None));
            rows.extend(
                records
                    .iter()
                    .skip(self.scroll)
                    .take(h)
                    .map(|r| table(Some(r))),
            );
        }
        rows
    }
    fn draw(&self) -> io::Result<()> {
        let (w, h) = terminal::size()?;
        let mut out = io::stdout().lock();
        let height = h.saturating_sub(1) as usize;
        let rows = self.rows(w as usize, height);
        let footer = if !self.message.is_empty() {
            &self.message
        } else if self.modal.is_empty() {
            " a:add   e:edit   d:delete   Tab:focus   t:view   u:undo    ?:help   q:quit"
        } else {
            " ↑ ↓  Select     Enter  Confirm     Esc  Back     Ctrl+C  Quit"
        };
        queue!(out, MoveTo(0, 0), Clear(ClearType::All))?;
        for (i, s) in rows
            .iter()
            .take(height)
            .enumerate()
            .chain(std::iter::once((height, &footer.to_owned())))
        {
            let color = if i == 0 || s.starts_with(" Inspector") {
                Color::Cyan
            } else if i == height || s.starts_with(" ›") {
                Color::Yellow
            } else {
                Color::Reset
            };
            queue!(
                out,
                MoveTo(0, i as u16),
                SetForegroundColor(color),
                Print(clip(s, w.saturating_sub(1) as usize).trim_end())
            )?;
        }
        queue!(out, ResetColor)?;
        out.flush()
    }
    fn field(&self) -> &str {
        self.s["inspector"]["highlightedColumn"]
            .as_u64()
            .and_then(|n| self.data["fieldNames"][n as usize].as_str())
            .unwrap_or_default()
    }
    fn open(&mut self, modal: &'static str) {
        self.modal = modal;
        self.vim = super::vim::initial(0);
        self.query.clear();
        self.selected = 0;
        self.collapsed.clear();
    }
    fn save(&mut self) -> io::Result<()> {
        session::save(self.base, &self.s)?;
        self.dirty = None;
        Ok(())
    }
    // Send only base64 data to the terminal, and only on a copy key.
    // OSC 52 does not report whether the terminal allows clipboard writes.
    fn copy(&mut self, value: &str) -> io::Result<()> {
        let encoded = base64::engine::general_purpose::STANDARD.encode(value);
        let mut out = io::stdout().lock();
        write!(out, "\x1b]52;c;{encoded}\x07")?;
        out.flush()?;
        self.message = "Sent copy request to terminal (OSC 52)".into();
        Ok(())
    }
    fn confirm(&mut self) -> io::Result<()> {
        let choice = self
            .choices()
            .get(self.selected)
            .map(|(id, _)| id.to_owned());
        let current = self.s["cursorStageId"].clone();
        let mut rerun = true;
        match self.modal {
            "Export" => {
                let mode = choice.as_deref().unwrap_or("script");
                let script = export(
                    &self.s,
                    &V::Null,
                    if mode == "file" { "script" } else { mode },
                );
                if mode == "file" {
                    let mut file = tempfile::Builder::new()
                        .prefix("recs-pipeline-")
                        .suffix(".sh")
                        .tempfile()?;
                    file.write_all(script.as_bytes())?;
                    let (_, path) = file.keep().map_err(|e| e.error)?;
                    self.message = format!("Saved to {}", path.display());
                } else {
                    self.copy(&script)?;
                }
                self.open("");
                return Ok(());
            }
            "Large file" => {
                if let Some(policy) = choice {
                    self.action(json!({"type":"SET_CACHE_POLICY","policy":policy}));
                    self.approved
                        .insert(text(&self.s["activeInputId"]).to_owned());
                }
            }
            "Welcome" => {
                let Some(key) = choice else { return Ok(()) };
                let data = session::load(self.base, &key)?;
                self.s = session::hydrate(self.base, &data)?;
                let dir = Path::new(text(&self.s["sessionDir"])).to_owned();
                for entry in list(&data["cacheManifest"]) {
                    if let Ok(item) = session::cache_read(&dir, entry) {
                        self.s["cache"][text(&entry["key"])] = item;
                    }
                }
                rerun = false;
            }
            "Add Stage" | "Insert Stage" => {
                let Some(name) = choice else { return Ok(()) };
                let op = if self.modal == "Insert Stage" && !current.is_null() {
                    "INSERT_STAGE_BEFORE"
                } else {
                    "ADD_STAGE"
                };
                self.action(json!({"type":op,"config":{"operationName":name,"args":[],"enabled":true},"afterStageId":current,"beforeStageId":current}));
                self.open("Edit");
                return Ok(());
            }
            "Edit" => {
                let args =
                    shlex::split(&self.query).ok_or_else(|| io::Error::other("unclosed quote"))?;
                self.action(json!({"type":"UPDATE_STAGE_ARGS","stageId":current,"args":args}));
            }
            "Delete stage?" => self.action(json!({"type":"DELETE_STAGE","stageId":current})),
            "Save" => {
                self.action(json!({"type":"SET_SESSION_NAME","name":self.query}));
                self.save()?;
                rerun = false;
            }
            "Fork" => {
                self.action(json!({"type":"CREATE_FORK","name":self.query,"atStageId":current}))
            }
            "Forks" => {
                if let Some(key) = choice {
                    self.action(json!({"type":"SWITCH_FORK","forkId":key}))
                }
            }
            "Inputs" if self.query.is_empty() => {
                if let Some(key) = choice {
                    self.action(json!({"type":"SWITCH_INPUT","inputId":key}))
                }
            }
            "Inputs" => {
                if !Path::new(&self.query).is_file() {
                    return Err(io::Error::other("No such input file"));
                }
                self.action(json!({"type":"ADD_INPUT","source":{"kind":"file","path":self.query},"label":self.query}));
                let cfg = search::detect(&self.query);
                if cfg.is_object() && path(&self.s).is_empty() {
                    self.action(json!({"type":"ADD_STAGE","config":cfg}));
                }
            }
            "Detail" => {
                let rows = inspect::tree(&self.data["records"][self.scroll], &self.collapsed);
                if let Some(row) = rows.get(self.selected) {
                    let key = text(&row["path"]);
                    if !self.collapsed.remove(key) {
                        self.collapsed.insert(key.into());
                    }
                }
                return Ok(());
            }
            _ => {
                self.open("");
                return Ok(());
            }
        }
        self.open("");
        self.refresh(rerun);
        Ok(())
    }
    fn key(&mut self, key: KeyEvent) -> io::Result<bool> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == K::Char('c') {
            return Ok(false);
        }
        self.message.clear();
        if !self.modal.is_empty() {
            let editable = matches!(
                self.modal,
                "Edit" | "Inputs" | "Add Stage" | "Insert Stage" | "Save" | "Fork"
            );
            if editable {
                let flags = json!({"ctrl":ctrl,"meta":key.modifiers.contains(KeyModifiers::ALT),
                    "leftArrow":key.code==K::Left,"rightArrow":key.code==K::Right,
                    "upArrow":key.code==K::Up,"downArrow":key.code==K::Down,
                    "escape":key.code==K::Esc,"backspace":key.code==K::Backspace,"delete":key.code==K::Delete,
                    "tab":key.code==K::Tab,"return":key.code==K::Enter});
                let input = if let K::Char(c) = key.code {
                    c.to_string()
                } else {
                    String::new()
                };
                let answer = super::vim::process(&input, &flags, self.vim.take(), &self.query);
                self.vim = answer["state"].clone();
                if answer["passThrough"] != true {
                    if answer["submitted"] == true {
                        self.confirm()?
                    } else if answer["escaped"] == true {
                        self.open("")
                    } else if answer["value"] != self.query {
                        self.query = text(&answer["value"]).to_owned();
                        self.selected = 0;
                    }
                    return Ok(true);
                }
            }
            match key.code {
                K::Char('q') if self.modal == "Welcome" => return Ok(false),
                K::Char('n') if self.modal == "Welcome" => self.open(""),
                K::Char('i' | 'o') if self.modal == "Welcome" => self.open("Inputs"),
                K::Char('?') if self.modal == "Help" => self.open(""),
                K::Char('X' | 'x') if self.modal == "Export" => {
                    self.selected = (self.selected + 1) % 3
                }
                K::Char('y') if self.modal == "Detail" => {
                    let rows = inspect::tree(&self.data["records"][self.scroll], &self.collapsed);
                    if let Some(row) = rows.get(self.selected) {
                        let value = &row["value"];
                        let formatted = match value {
                            V::String(s) => s.clone(),
                            _ => serde_json::to_string_pretty(value)?,
                        };
                        self.copy(&formatted)?;
                    }
                }
                K::Char('y') if self.modal == "Delete stage?" => self.confirm()?,
                K::Enter => self.confirm()?,
                K::Esc if self.modal == "Large file" => {
                    self.s = initial();
                    self.dirty = None;
                    self.open("Welcome");
                }
                K::Esc => self.open(""),
                K::Up | K::Char('k') => self.selected = self.selected.saturating_sub(1),
                K::Down | K::Char('j') => {
                    let n = if self.modal == "Detail" {
                        inspect::tree(&self.data["records"][self.scroll], &self.collapsed).len()
                    } else {
                        self.choices().len()
                    };
                    self.selected = (self.selected + 1).min(n.saturating_sub(1));
                }
                _ => {}
            }
            return Ok(true);
        }
        let cursor = self.s["cursorStageId"].clone();
        let inspector = self.s["focusedPanel"] == "inspector";
        let mut refresh = false;
        match key.code {
            K::Char('q') => return Ok(false),
            K::Char('?') => self.open("Help"),
            K::Char('a') => self.open("Add Stage"),
            K::Char('A') => self.open("Insert Stage"),
            K::Char('S') => self.open("Save"),
            K::Char('f') => self.open("Fork"),
            K::Char('b') => self.open("Forks"),
            K::Char('i') => self.open("Inputs"),
            K::Char('X') => self.open("Export"),
            K::Char('x') => self.copy(&export(&self.s, &V::Null, "script"))?,
            K::Char('c') if !inspector || self.field().is_empty() => {
                self.copy(&export(&self.s, &V::Null, "one"))?
            }
            K::Char('v') => self.message = "No records to export".into(),
            K::Char('d') if !cursor.is_null() => self.open("Delete stage?"),
            K::Char('e') if !cursor.is_null() => {
                self.open("Edit");
                let args = &self.s["stages"][text(&cursor)]["config"]["args"];
                self.query = shlex::try_join(list(args).iter().map(text)).unwrap_or_default();
                self.vim = super::vim::initial(self.query.chars().count());
            }
            K::Char('u') => {
                self.action(json!({"type":"UNDO"}));
                refresh = true
            }
            K::Char('r') if ctrl => {
                self.action(json!({"type":"REDO"}));
                refresh = true
            }
            K::Char('r') => {
                self.action(json!({"type":"INVALIDATE_STAGE","stageId":cursor}));
                refresh = true
            }
            K::Char('p') if !cursor.is_null() => {
                self.action(json!({"type":"PIN_STAGE","stageId":cursor}))
            }
            K::Char(' ') => {
                self.action(json!({"type":"TOGGLE_STAGE","stageId":cursor}));
                refresh = true
            }
            K::Char(c @ ('J' | 'K')) => {
                self.action(json!({"type":"REORDER_STAGE","stageId":cursor,"direction":if c=='K'{"up"}else{"down"}}));
                refresh = true
            }
            K::Char('j' | 'k') | K::Up | K::Down => {
                let up = matches!(key.code, K::Char('k') | K::Up);
                if inspector {
                    let n = list(&self.data["records"])
                        .len()
                        .max(list(&self.data["lines"]).len());
                    self.scroll = if up {
                        self.scroll.saturating_sub(1)
                    } else {
                        (self.scroll + 1).min(n.saturating_sub(1))
                    };
                } else {
                    self.action(json!({"type":"MOVE_CURSOR","direction":if up{"up"}else{"down"}}));
                    refresh = true;
                }
            }
            K::Left | K::Right | K::Char('h' | 'l') if inspector => {
                let left = matches!(key.code, K::Left | K::Char('h'));
                self.action(json!({"type":"MOVE_COLUMN_HIGHLIGHT","fieldCount":list(&self.data["fieldNames"]).len(),"direction":if left{"left"}else{"right"}}));
            }
            K::Char('F') if inspector && !self.field().is_empty() => self.open("Field"),
            K::Char(c @ ('s' | 'c' | 'g')) if inspector && !self.field().is_empty() => {
                let field = self.field().to_owned();
                let (name, args) = match c {
                    's' => ("sort", vec!["-k".into(), field]),
                    'c' => (
                        "collate",
                        vec!["-k".into(), field, "-a".into(), "count".into()],
                    ),
                    _ => ("grep", vec![format!("r.get({}) != null", json!(field))]),
                };
                self.action(json!({"type":"ADD_STAGE","afterStageId":cursor,"config":{"operationName":name,"args":args,"enabled":true}}));
                refresh = true;
            }
            K::Char('t') => {
                let next = match text(&self.s["inspector"]["viewMode"]) {
                    "table" => "pp",
                    "pp" => "json",
                    "json" => "schema",
                    _ => "table",
                };
                self.action(json!({"type":"SET_VIEW_MODE","viewMode":next}));
                self.scroll = 0;
            }
            K::Enter if inspector && !list(&self.data["records"]).is_empty() => self.open("Detail"),
            K::Tab | K::Enter => self.action(json!({"type":"TOGGLE_FOCUS"})),
            K::Esc if !self.field().is_empty() => {
                self.action(json!({"type":"CLEAR_COLUMN_HIGHLIGHT"}))
            }
            K::Esc if inspector => self.action(json!({"type":"TOGGLE_FOCUS"})),
            _ => {}
        }
        if refresh {
            self.refresh(true)
        }
        Ok(true)
    }
}

pub fn run(s: V, base: &Path, welcome: bool, execute: bool) -> io::Result<i32> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other(
            "Explorer requires an interactive terminal",
        ));
    }
    terminal::enable_raw_mode()?;
    let _screen = Screen;
    execute!(io::stdout(), EnterAlternateScreen, Hide)?;
    let mut view = View {
        base,
        s,
        data: V::Null,
        modal: if welcome { "Welcome" } else { "" },
        query: String::new(),
        vim: super::vim::initial(0),
        message: String::new(),
        scroll: 0,
        selected: 0,
        dirty: None,
        approved: HashSet::new(),
        collapsed: HashSet::new(),
    };
    view.refresh(execute);
    loop {
        view.draw()?;
        if view.dirty.is_some() {
            let timeout = Duration::from_secs(2).saturating_sub(view.dirty.unwrap().elapsed());
            if !event::poll(timeout)? {
                if let Err(e) = view.save() {
                    view.message = e.to_string();
                    view.dirty = None;
                }
                continue;
            }
        }
        if let event::Event::Key(k) = event::read()? {
            if k.kind == KeyEventKind::Release {
                continue;
            }
            if view.modal.is_empty()
                && k.code == K::Char('v')
                && !list(&view.data["records"]).is_empty()
            {
                let mut file = tempfile::Builder::new()
                    .prefix("recs-explorer-")
                    .suffix(".jsonl")
                    .tempfile()?;
                for record in list(&view.data["records"]) {
                    writeln!(file, "{record}")?;
                }
                let path = file.into_temp_path();
                if view.dirty.is_some() {
                    view.save()?;
                }
                // The editor is an explicit user action. Hand it a private copy
                // after restoring the terminal. Never interpolate a shell command.
                drop(_screen);
                let editor = std::env::var_os("EDITOR").unwrap_or_else(|| "vim".into());
                let status = std::process::Command::new(editor).arg(&path).status()?;
                return Ok(status.code().unwrap_or(1));
            }
            match view.key(k) {
                Ok(false) => break,
                Err(e) => view.message = e.to_string(),
                _ => {}
            }
        }
    }
    if view.dirty.is_some() {
        view.save()?;
    }
    Ok(0)
}
