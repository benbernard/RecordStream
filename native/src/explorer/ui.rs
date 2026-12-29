//! Terminal lifecycle, focus and state transitions. Execution and preview
//! each have their own cancellable worker. Only this thread owns the TTY.
mod actions;
mod edit;
mod input;
mod render;
mod screen;

use super::{
    age, cache, command,
    data::{self, num, Page},
    display, input_action, inspect,
    jobs::{self, Event as ResultEvent, Job, Preview},
    model::*,
    search, session, vim,
};
use crossterm::event::{self, KeyCode as K, KeyEvent, KeyEventKind, KeyModifiers};
use serde_json::{json, Value as V};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};

pub enum Launch {
    Welcome,
    File(Vec<V>),
    Resume(fs::File),
    Fresh,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Modal {
    Main,
    Welcome,
    Resume,
    Help,
    Add,
    Edit,
    Delete,
    Save,
    Name,
    CopyName,
    Fork,
    Forks,
    DeleteFork,
    Inputs,
    FilePath,
    Large,
    Export,
    Detail,
    Spotlight,
}
use Modal::*;

const HELP: &[(&str, &str)] = &[
    ("j k h l  ↓ ↑ ← →", "Move between stages"),
    ("a A", "Add after or before the selected stage"),
    ("e", "Edit arguments · Ctrl+O changes operation"),
    ("d Space J K", "Delete, disable/enable, move down/up"),
    ("r p", "Rerun from here, pin/unpin for selective cache"),
    ("Tab Enter Esc", "Switch focus, open details, go back"),
    ("t", "Table / prettyprint / JSON / schema"),
    ("Enter F", "In schema, explore values for this field"),
    ("j k  ↓ ↑", "Scroll records, fields or rendered lines"),
    ("h l  ← →", "Highlight a column or scroll text sideways"),
    ("[ ]", "Pan horizontally · PgUp/PgDn, Home/End scroll"),
    (
        "g s c F",
        "Filter, sort, group or explore highlighted field",
    ),
    ("u Ctrl+R", "Undo / redo"),
    ("f b i", "Fork at cursor, manage forks, switch inputs"),
    ("S", "Name session, rename or save a copy"),
    ("x c X", "Copy script, copy command, export options"),
    ("v", "Open a private copy in $EDITOR, then return"),
    ("y", "Copy a value in record detail · Space folds"),
    ("?", "Help · j/k scroll · Esc, ? or q close"),
    ("q Ctrl+C", "Save and quit · Ctrl+C cancels an open dialog"),
    ("Enter", "Apply command · | starts the next stage"),
    ("Tab", "In a form, switch to sample input or output"),
    ("Esc", "Normal mode in a field, again to cancel"),
    ("Ctrl+D Ctrl+U", "Scroll docs in a preview panel"),
    ("Ctrl+E", "Opt into a sample run where preview is off"),
    ("Ctrl+L", "Refresh the terminal"),
];

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Place {
    #[default]
    After,
    Before,
    Replace,
}

#[derive(Default)]
struct Form {
    place: Place,
    op: String,
    args: String,
    query: String,
    vim: V,
    tab: usize,
    doc: usize,
    row: usize,
    zoom: Option<usize>,
    choice: usize,
    opt_in: bool,
    due: Option<Instant>,
    sample: Option<Preview>,
    waiting_for: Option<String>,
}

// Identity of the computation in progress. A change below this stage
// leaves the identity unchanged, even when its cursor or focus moves.
#[derive(PartialEq)]
struct Running {
    input: String,
    fork: String,
    stamp: V,
    source_available: bool,
    stage: String,
    config: V,
    previous: Option<String>,
    token: Option<V>,
    legacy: V,
}

struct Approval {
    config: V,
    // A failure can be retried by a direct edit to its input pipeline.
    // Neither restoring history nor revisiting a modified file is an edit.
    retry_only: bool,
}

impl Approval {
    fn confirmed(config: &V) -> Self {
        Self {
            config: config.clone(),
            retry_only: false,
        }
    }
}

// Defer mutations until the cache choice is confirmed. An input may
// cross the size threshold long after it was first opened.
enum Pending {
    Add(String),
    Edit(V),
    Draft { form: Box<Form>, pipe: bool },
    Rerun,
}

enum StageInputChange {
    Changed(usize),
    Unavailable(usize),
}

struct View {
    base: PathBuf,
    dir: PathBuf,
    s: V,
    modal: Modal,
    form: Form,
    selected: usize,
    modal_pan: usize,
    export_top: usize,
    guard_saved: bool,
    paused: HashSet<String>,
    // Deliberately local to one visit. Neither a branch switch nor a
    // different command restored by undo inherits consent.
    consent: HashMap<String, Approval>,
    source_available: bool,
    deferred: bool,
    sessions: Vec<V>,
    from_welcome: bool,
    pending: Option<Pending>,
    estimated_rows: Option<u64>,
    input_notice: Option<&'static str>,
    message: String,
    dirty: bool,
    owned: HashSet<String>,
    worker: Option<Job>,
    auxiliary: Option<Job>,
    running: Option<Running>,
    progress: String,
    navigation: Vec<K>,
    partial: V,
    page: Page,
    page_error: String,
    collapsed: HashSet<String>,
    spotlight: V,
    width: usize,
    height: usize,
    redraw: bool,
    writer: Option<fs::File>,
}

impl View {
    fn new(base: &Path, s: V) -> io::Result<Self> {
        let dir = session::directory(base, &s)?;
        let owned = tokens(&s);
        #[cfg(target_os = "linux")]
        session::clean_interrupted(&dir, &owned);
        Ok(Self {
            base: base.into(),
            dir,
            s,
            modal: Main,
            form: Form::default(),
            selected: 0,
            modal_pan: 0,
            export_top: 0,
            guard_saved: false,
            paused: HashSet::new(),
            consent: HashMap::new(),
            source_available: true,
            deferred: false,
            sessions: vec![],
            from_welcome: false,
            pending: None,
            estimated_rows: None,
            input_notice: None,
            message: String::new(),
            dirty: false,
            owned,
            worker: None,
            auxiliary: None,
            running: None,
            progress: String::new(),
            navigation: vec![],
            partial: V::Null,
            page: Page::default(),
            page_error: String::new(),
            collapsed: HashSet::new(),
            spotlight: V::Null,
            width: 80,
            height: 24,
            redraw: true,
            writer: None,
        })
    }

    fn open(&mut self, modal: Modal) {
        self.navigation.clear();
        self.auxiliary = None;
        self.modal = modal;
        self.selected = 0;
        self.modal_pan = 0;
        self.export_top = 0;
        self.collapsed.clear();
        self.form.tab = 0;
        self.form.zoom = None;
        self.form.due = None;
        self.form.sample = None;
        self.form.waiting_for = None;
        self.form.vim = vim::initial(0);
        self.form.query.clear();
        if modal == Welcome {
            self.sessions = session::sessions(&self.base);
        } else if modal == Large {
            self.estimated_rows = data::estimated_rows(Path::new(self.large_path()));
            // Show the filename on entry. The full path can be panned.
            self.modal_pan = screen::width(&screen::clean(self.large_path()));
        }
    }

    fn input(&self) -> &V {
        &self.s["inputs"][text(&self.s["activeInputId"])]
    }
    fn current(&self) -> &str {
        text(&self.s["cursorStageId"])
    }
    fn inspecting(&self) -> bool {
        self.s["focusedPanel"] == "inspector"
    }
    fn position(&self) -> usize {
        path(&self.s)
            .iter()
            .position(|k| k == &self.s["cursorStageId"])
            .unwrap_or_default()
    }
    fn meta(&self) -> &V {
        if self.partial["stageId"] == self.current() {
            &self.partial
        } else {
            output(&self.s, self.current())
        }
    }
    fn file(&self) -> io::Result<PathBuf> {
        if self.meta().is_null() {
            return Err(io::Error::other("No output available for this stage"));
        }
        data::file(&self.dir, self.input(), self.meta())
    }
    fn row(&self) -> usize {
        num(&self.s["inspector"]["scrollOffset"])
    }
    fn pan(&self) -> usize {
        num(&self.s["inspector"]["horizontalOffset"])
    }
    fn line(&self) -> usize {
        num(&self.s["inspector"]["lineOffset"])
    }
    fn mode(&self) -> &str {
        if data::is_text(self.meta()) {
            "text"
        } else {
            text(&self.s["inspector"]["viewMode"])
        }
    }
    fn count(&self) -> usize {
        if self.mode() == "schema" {
            list(&self.meta()["fieldNames"]).len()
        } else {
            data::len(self.meta())
        }
    }
    // scrollOffset is the selected record. At the bottom of the data keep
    // the preceding rows on screen without changing which one Enter opens.
    fn viewport_start(&self) -> usize {
        if self.mode() == "prettyprint" {
            return self.row();
        }
        let tabs = usize::from(self.s["forks"].as_object().is_some_and(|m| m.len() > 1));
        let labels = usize::from(matches!(self.mode(), "table" | "schema"));
        let visible = self
            .height
            .saturating_sub(5 + tabs + labels + self.warning_lines().len())
            .max(1);
        self.row().min(self.count().saturating_sub(visible))
    }
    fn field(&self) -> Option<&str> {
        if !self.inspecting() || self.mode() != "table" {
            return None;
        }
        let i = self.s["inspector"]["highlightedColumn"].as_u64()? as usize;
        self.meta()["fieldNames"][i].as_str()
    }
    fn spotlight_field(&self) -> Option<&str> {
        if self.inspecting() && self.mode() == "schema" {
            self.meta()["schema"][self.row()]["name"].as_str()
        } else {
            self.field()
        }
    }
    fn record(&self) -> Option<&V> {
        self.page.get(if self.mode() == "schema" {
            0
        } else {
            self.row()
        })
    }

    fn reset_scroll(&mut self) {
        self.navigation.clear();
        self.page = Page::default();
        self.page_error.clear();
        self.s["inspector"]["scrollOffset"] = 0.into();
        self.s["inspector"]["lineOffset"] = 0.into();
        self.s["inspector"]["horizontalOffset"] = 0.into();
        self.s["inspector"]["highlightedColumn"] = V::Null;
        self.dirty = true;
    }

    fn sync_page(&mut self) {
        // TS caches do not have a page index until the worker migrates them.
        if self.meta()["paged"] != true || !self.page_error.is_empty() {
            return;
        }
        let row = self.row().min(self.count().saturating_sub(1));
        if row != self.row() {
            self.s["inspector"]["scrollOffset"] = row.into();
        }
        let (start, selected) = if self.mode() == "schema" {
            (0, 0)
        } else {
            (self.viewport_start(), row)
        };
        let remaining = data::len(self.meta()).saturating_sub(start);
        if remaining == 0
            || (self.page.get(start).is_some()
                && self
                    .page
                    .get(start + remaining.min(self.height).saturating_sub(1))
                    .is_some())
        {
            return;
        }
        let limit = self.height.saturating_mul(3).max(128);
        match self.file().and_then(|p| {
            let page = Page::read(&p, self.meta(), start, limit)?;
            // A page of very wide rows may hit the byte cap first.
            if page.get(selected).is_none() && start < selected {
                Page::read(&p, self.meta(), selected, limit)
            } else {
                Ok(page)
            }
        }) {
            Ok(page) => self.page = page,
            Err(e) => {
                self.page = Page::default();
                self.page_error = e.to_string();
            }
        }
    }

    fn action(&mut self, action: V) -> bool {
        if !reduce(&mut self.s, &action) {
            return false;
        }
        self.dirty = true;
        true
    }

    fn approval_key(&self, id: &str) -> String {
        format!("{}:{id}", text(&self.s["activeInputId"]))
    }

    fn gated(&self, id: &str) -> bool {
        self.guard_saved || self.paused.contains(id)
    }

    // Inherited stages have their own IDs. Copy a pause across that
    // boundary, never an execution approval.
    fn inherit_pauses(&mut self) {
        let fork = &self.s["forks"][text(&self.s["activeForkId"])];
        let parent = &self.s["forks"][text(&fork["parentForkId"])];
        for (old, new) in list(&parent["stageIds"]).iter().zip(path(&self.s)) {
            if self.paused.contains(text(old)) || self.running_stage() == Some(text(old)) {
                self.paused.insert(text(new).into());
            }
        }
    }

    // Resolve the destination without changing the active pipeline, cursor,
    // undo history, cache files or currently running job.
    fn edit_input(&self, action: &V) -> &V {
        let inputs = &self.s["inputs"];
        match text(&action["type"]) {
            "SWITCH_INPUT" => &inputs[text(&action["inputId"])],
            "REMOVE_INPUT" if self.s["activeInputId"] == action["inputId"] => inputs
                .as_object()
                .and_then(|m| m.iter().find(|(id, _)| **id != action["inputId"]))
                .map_or(self.input(), |(_, v)| v),
            op @ ("UNDO" | "REDO") => {
                let history = if op == "UNDO" {
                    "undoStack"
                } else {
                    "redoStack"
                };
                list(&self.s[history]).last().map_or(self.input(), |entry| {
                    let state = &entry["snapshot"];
                    &state["inputs"][text(&state["activeInputId"])]
                })
            }
            _ => self.input(),
        }
    }
    fn large_path(&self) -> &str {
        match &self.pending {
            Some(Pending::Add(file)) => file,
            Some(Pending::Edit(action)) => text(&self.edit_input(action)["source"]["path"]),
            _ => text(&self.input()["source"]["path"]),
        }
    }
    fn needs_choice(input: &V) -> bool {
        let Some(file) = input["source"]["path"].as_str() else {
            return false;
        };
        fs::metadata(file).is_ok_and(|m| m.len() > 100 * 1024 * 1024)
            && data::stamp(Path::new(file)).is_ok_and(|stamp| input["approved"] != stamp)
    }
    fn edit(&mut self, action: V) -> io::Result<()> {
        if Self::needs_choice(self.edit_input(&action)) {
            self.pending = Some(Pending::Edit(action));
            self.open(Large);
            return Ok(());
        }
        self.apply_edit(action, None)
    }
    fn apply_edit(&mut self, action: V, approved: Option<V>) -> io::Result<()> {
        let forked = action["type"] == "CREATE_FORK";
        let history = matches!(text(&action["type"]), "UNDO" | "REDO");
        let committed = matches!(
            text(&action["type"]),
            "ADD_STAGE" | "INSERT_STAGE_BEFORE" | "UPDATE_STAGE_ARGS"
        );
        let following = list(&action["following"]).len();
        // A missing source changes the cost of an edit: losing the last
        // usable prefix would discard data that undo cannot recompute.
        // Try the reduction transactionally only in this exceptional case.
        let source_missing = self.source_missing();
        let missing_stage = match self.stage_input_change() {
            Some(StageInputChange::Unavailable(i)) => Some(path(&self.s)[i].clone()),
            _ => None,
        };
        let offline = ((source_missing || missing_stage.is_some())
            && self.saved_boundary().is_some())
        .then(|| self.s.clone());
        if self.action(action) {
            if let Some(previous) = offline {
                // Allow repairing, disabling or deleting the stage that
                // names the file. For other edits keep a usable result at
                // or after that stage, even if an earlier cache still exists.
                let boundary = self.saved_boundary();
                let loses_stage = missing_stage.is_some_and(|id| {
                    let key = text(&id);
                    previous["stages"][key]["config"] == self.s["stages"][key]["config"]
                        && path(&self.s)
                            .iter()
                            .position(|s| *s == id)
                            .is_some_and(|i| boundary.is_none_or(|end| end < i))
                });
                if previous["activeInputId"] == self.s["activeInputId"]
                    && previous["activeForkId"] == self.s["activeForkId"]
                    && (loses_stage || (source_missing && boundary.is_none()))
                {
                    self.s = previous;
                    if loses_stage {
                        return Err(command::invalid(
                            "Stage input unavailable · restore the file or edit its stage first",
                        ));
                    }
                    return Err(command::invalid(
                        "Source unavailable · restore the file before changing the saved input",
                    ));
                }
            }
            if let Some(stamp) = approved {
                self.approve_size(stamp);
            }
            if forked {
                self.inherit_pauses();
            }
            if history {
                // A history step below a failure preserves that failure.
                // Only revoke retries for the prefix that actually changed.
                self.consent.retain(|key, approval| {
                    !approval.retry_only || self.s["failures"].get(key.as_str()).is_some()
                });
            }
            if committed {
                let last = self.position();
                for id in &path(&self.s)[last.saturating_sub(following)..=last] {
                    let id = text(id);
                    if self.gated(id) || self.running_stage() == Some(id) {
                        self.consent.insert(
                            self.approval_key(id),
                            Approval::confirmed(&self.s["stages"][id]["config"]),
                        );
                    }
                }
            }
            self.s["focusedPanel"] = "pipeline".into();
            self.reset_scroll();
            self.refresh(false)?;
        }
        Ok(())
    }

    fn stop(&mut self) {
        self.worker = None;
        self.partial = V::Null;
        // A replaced worker may already have changed external data. This
        // covers changes to its input, including undo and redo, as well as
        // switching files or branches. Keep an explicitly edited replacement.
        if let Some(job) = self.running.take() {
            if job.legacy.is_null()
                && job.config["enabled"] == true
                && !command::replayable(&job.config)
            {
                let key = format!("{}:{}", job.input, job.stage);
                self.paused.insert(job.stage);
                if self
                    .consent
                    .get(&key)
                    .is_some_and(|a| a.config == job.config)
                {
                    self.consent.remove(&key);
                }
            }
        }
        self.progress.clear();
    }

    fn running_stage(&self) -> Option<&str> {
        self.running.as_ref().map(|job| job.stage.as_str())
    }

    fn stopped(&mut self, stage: &str, message: &str, cancelled: bool) {
        if !stage.is_empty() && !command::replayable(&self.s["stages"][stage]["config"]) {
            // An explicit change at or above a failed command (including
            // re-enabling it) can retry the original command on this input.
            // The failure blocks ordinary navigation. A cancellation revokes
            // consent, and a different input or fork requires a fresh r.
            let key = self.approval_key(stage);
            if cancelled {
                self.consent.remove(&key);
            } else {
                self.consent.insert(
                    key,
                    Approval {
                        config: self.s["stages"][stage]["config"].clone(),
                        retry_only: true,
                    },
                );
            }
            self.paused.insert(stage.to_owned());
        }
        remember_failure(&mut self.s, stage, message, cancelled);
        self.running = None;
        self.progress.clear();
        self.partial = V::Null;
        self.page = Page::default();
        self.dirty = true;
    }

    fn source_missing(&self) -> bool {
        self.input()["source"]["path"]
            .as_str()
            .is_some_and(|p| data::stamp(Path::new(p)).is_err())
    }

    fn stage_input_change(&self) -> Option<StageInputChange> {
        let ids = path(&self.s);
        let last = self.saved_boundary()?;
        let latest = output(&self.s, text(&ids[last]));
        let inputs = latest["stageInputs"].as_object();
        let mut first_changed = None;
        let mut last_missing = None;
        if latest["checkedFiles"] != true {
            // A result from an older release may never have recorded the
            // lookup table. A timestamp taken now cannot verify that result.
            // Protect the offline copy, otherwise recompute from the first
            // unverified read with the usual saved-command guard.
            for (i, id) in ids[..=last].iter().enumerate() {
                let cfg = &self.s["stages"][text(id)]["config"];
                if cfg["enabled"] != true {
                    continue;
                }
                let Ok(files) = command::file_operands(cfg) else {
                    continue;
                };
                for file in files.paths() {
                    if inputs.is_some_and(|m| {
                        m.get(file)
                            .is_some_and(|d| num(&d["index"]) <= i && num(&d["lastIndex"]) >= i)
                    }) {
                        continue;
                    }
                    if Path::new(file).is_file() {
                        first_changed.get_or_insert(i);
                    } else {
                        last_missing = Some(i);
                    }
                }
            }
        }
        for (file, dependency) in inputs.into_iter().flatten() {
            let index = num(&dependency["index"]);
            if index >= ids.len() {
                continue;
            }
            match data::stamp(Path::new(file)) {
                Err(_) => {
                    let last = num(&dependency["lastIndex"]).clamp(index, ids.len() - 1);
                    last_missing = Some(last.max(last_missing.unwrap_or(last)));
                }
                Ok(stamp) if stamp != dependency["stamp"] => {
                    first_changed = Some(index.min(first_changed.unwrap_or(index)));
                }
                _ => {}
            }
        }
        // Keep offline results intact until the missing input can be restored.
        last_missing
            .map(StageInputChange::Unavailable)
            .or_else(|| first_changed.map(StageInputChange::Changed))
    }

    fn refresh(&mut self, resume: bool) -> io::Result<()> {
        self.input_notice = None;
        self.source_available = true;
        self.guard_saved |= resume;
        self.deferred = false;
        self.page = Page::default();
        self.page_error.clear();
        self.dirty = true;
        recall_failure(&mut self.s);
        if let Some(source) = self.input()["source"]["path"].as_str().map(PathBuf::from) {
            let input = text(&self.s["activeInputId"]).to_owned();
            let stamp = data::stamp(&source);
            let size = fs::metadata(&source).map(|v| v.len()).unwrap_or_default();
            if size > 100 * 1024 * 1024
                && self.input()["approved"] != *stamp.as_ref().unwrap_or(&V::Null)
            {
                self.stop();
                self.dirty = false;
                self.open(Large);
                return Ok(());
            }
            match stamp {
                Ok(stamp) => {
                    if !self.input()["stamp"].is_null() && self.input()["stamp"] != stamp {
                        self.stop();
                        let prefix = format!("{input}:");
                        self.consent.retain(|key, approval| {
                            !approval.retry_only || !key.starts_with(&prefix)
                        });
                        clear_input_results(&mut self.s, &input);
                        self.s["lastError"] = V::Null;
                        self.input_notice = Some("Input changed");
                    }
                    self.s["inputs"][&input]["stamp"] = stamp;
                }
                Err(e) => {
                    self.source_available = false;
                    if self.saved_boundary().is_some() {
                        self.message = "Source unavailable · using saved output".into();
                    } else {
                        self.stop();
                        let stage = path_first(&self.s);
                        self.s["lastError"] = json!({"stageId":stage,"sourceUnavailable":true,
                            "message":format!("Cannot read {}: {e}", source.display())});
                        return Ok(());
                    }
                }
            }
        }
        match self.stage_input_change() {
            Some(StageInputChange::Changed(index)) if self.source_available => {
                self.action(
                    json!({"type":"INVALIDATE_STAGE", "stageId":path(&self.s)[index],
                    "inputId":self.s["activeInputId"]}),
                );
                self.input_notice = Some("Stage input changed");
            }
            Some(StageInputChange::Unavailable(_)) => {
                // Resume after the last saved stage, just as we do for an
                // offline main input. Earlier unpinned steps cannot be
                // recomputed from a missing file.
                self.source_available = false;
                self.message = "Stage input unavailable · using saved output".into();
            }
            _ => {}
        }
        self.sync_page();
        self.schedule();
        Ok(())
    }

    // When the source is offline we can still run after the last cached
    // stage, including a selective cache with gaps. A direct index points
    // at the original input and cannot serve as a copy.
    fn saved_boundary(&self) -> Option<usize> {
        path(&self.s).iter().rposition(|id| {
            let m = output(&self.s, text(id));
            (m["paged"] == true && m["direct"] != true) || m["legacy"] == true
        })
    }

    // Decide one stage at a time. Discarding a stale *plan* after an edit
    // must not repeat a still-running, unchanged upstream command.
    fn schedule(&mut self) {
        self.deferred = false;
        let ids = path(&self.s);
        let start = if self.source_available {
            0
        } else {
            self.saved_boundary().unwrap_or(0)
        };
        // A failure is a result for this input and stage. Only a change at
        // or above it, a new input or an explicit retry should run it again.
        let end = ids
            .iter()
            .position(|id| *id == self.s["lastError"]["stageId"])
            .unwrap_or(ids.len());
        let next = if ids.is_empty() {
            (self.s["lastError"].is_null()
                && !self.input().is_null()
                && output(&self.s, "")["paged"] != true)
                .then_some(0)
        } else {
            (start..end).find(|&i| output(&self.s, text(&ids[i]))["paged"] != true)
        };
        let Some(index) = next else {
            self.stop();
            return;
        };
        let id = ids.get(index).map(text).unwrap_or_default().to_owned();
        let cfg = &self.s["stages"][&id]["config"];
        let meta = output(&self.s, &id);
        let legacy = meta["legacy"] == true;
        let previous = index.checked_sub(1).map(|i| text(&ids[i]));
        let token = previous.map(|id| &output(&self.s, id)["token"]);
        let job = Running {
            input: text(&self.s["activeInputId"]).into(),
            fork: text(&self.s["activeForkId"]).into(),
            stamp: self.input()["stamp"].clone(),
            source_available: self.source_available,
            stage: id,
            config: cfg.clone(),
            previous: previous.map(String::from),
            token: token.cloned(),
            legacy: meta["legacyStage"].clone(),
        };
        if self.worker.is_some() && self.running.as_ref() == Some(&job) {
            return;
        }
        self.stop();
        if self.gated(&job.stage)
            && job.config["enabled"] == true
            && !legacy
            && !command::replayable(&job.config)
            && self
                .consent
                .get(&self.approval_key(&job.stage))
                .map(|a| &a.config)
                != Some(&job.config)
        {
            self.deferred = true;
            if self.form.waiting_for.is_some() {
                // The awaited stage may be further down the pipeline.
                // Re-evaluate its availability even though it did not run.
                self.form.due = Some(Instant::now());
            } else if self.modal == Main {
                self.message = match self.input_notice {
                    Some(notice) => format!(
                        "{notice} · press r to run saved {}",
                        command::name(&job.config)
                    ),
                    None => "Command paused · press r to run on this input".into(),
                };
            }
            return;
        }
        self.running = Some(job);
        self.worker = Some(jobs::pipeline(
            &self.s,
            self.dir.clone(),
            index,
            self.source_available,
        ));
    }

    fn receive(&mut self, auxiliary: bool, advance_jobs: bool) -> io::Result<bool> {
        let mut completed = false;
        let mut changed = false;
        loop {
            let slot = if auxiliary {
                &mut self.auxiliary
            } else {
                &mut self.worker
            };
            let Some(job) = slot else { break };
            let event = match job.rx.try_recv() {
                Ok(event) => event,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    *slot = None;
                    break;
                }
            };
            changed = true;
            match event {
                ResultEvent::Progress(progress) => self.progress = progress,
                ResultEvent::Sample(meta) => {
                    self.partial = meta;
                    self.page = Page::default();
                    self.page_error.clear();
                }
                ResultEvent::Ready(artifact) => {
                    let meta = artifact.commit()?;
                    completed = true;
                    if self.form.waiting_for.as_deref() == meta["stageId"].as_str() {
                        self.form.due = Some(Instant::now());
                    }
                    if let Some(token) = meta["token"].as_str() {
                        self.owned.insert(token.to_owned());
                    }
                    let key = text(&meta["key"]).to_owned();
                    if let Some(approval) = self.consent.get_mut(&key) {
                        // A disabled stage passed its input through without running.
                        if self
                            .running
                            .as_ref()
                            .is_some_and(|job| job.config == approval.config)
                        {
                            approval.retry_only = false;
                        }
                    }
                    if meta["stageId"] == self.current() {
                        self.page = Page::default();
                        self.page_error.clear();
                    }
                    self.s["cache"][&key] = meta;
                    self.partial = V::Null;
                    self.running = None;
                    self.progress.clear();
                    self.dirty = true;
                }
                ResultEvent::Error(_, message) if auxiliary => {
                    self.message = message;
                    self.open(Main);
                }
                ResultEvent::Error(stage, message) => {
                    if self.form.waiting_for.take().is_some() {
                        if let Some(sample) = self.form.sample.as_mut() {
                            sample.message = format!("Upstream error: {message}");
                        }
                    }
                    self.stopped(&stage, &message, false)
                }
                ResultEvent::Preview(view) => self.form.sample = Some(view),
                ResultEvent::Spotlight(v) => self.spotlight = v,
            }
        }
        if completed && advance_jobs {
            self.schedule();
        }
        Ok(changed)
    }

    fn save(&mut self) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        if self.writer.is_none() {
            // A fresh Welcome screen has no session directory until there
            // is a change worth saving.
            fs::create_dir_all(&self.dir)?;
            self.writer = Some(session::writer(&self.dir)?);
        }
        session::save(&self.base, &self.s)?;
        self.dirty = false;
        // New manifests are published atomically before older files go away.
        // A fork may still refer to a file invalidated on another branch.
        let live = tokens(&self.s);
        for token in self.owned.difference(&live) {
            if let Ok(file) = session::artifact(&self.dir, token) {
                let _ = fs::remove_file(file);
            }
        }
        self.owned = live;
        Ok(())
    }

    fn resume(&mut self, key: &str) -> io::Result<()> {
        let (s, guard) = session::restore(&self.base, key)?;
        let mut next = View::new(&self.base, s)?;
        next.writer = Some(guard);
        next.refresh(true)?;
        *self = next;
        Ok(())
    }

    fn shutdown(&mut self) -> io::Result<()> {
        if let Some(worker) = &mut self.worker {
            worker.finish();
        }
        if let Some(aux) = &mut self.auxiliary {
            aux.finish();
        }
        self.receive(false, false)?;
        self.save()?;
        for token in self.owned.difference(&saved_tokens(&self.s)) {
            if let Ok(path) = session::artifact(&self.dir, token) {
                let _ = fs::remove_file(path);
            }
        }
        Ok(())
    }
}

fn path_first(s: &V) -> String {
    path(s).first().map(text).unwrap_or_default().to_owned()
}
fn tokens(s: &V) -> HashSet<String> {
    s["cache"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter_map(|v| v["token"].as_str().map(str::to_owned))
        .collect()
}
fn saved_tokens(s: &V) -> HashSet<String> {
    s["cache"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter(|v| cache::retain(&s["cacheConfig"], &v["stageId"]))
        .filter_map(|v| v["token"].as_str().map(str::to_owned))
        .collect()
}

pub fn run(s: V, base: &Path, launch: Launch) -> io::Result<i32> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other(
            "Explorer requires an interactive terminal",
        ));
    }
    let mut screen = screen::Screen::enter()?;
    let mut view = View::new(base, s)?;
    match launch {
        Launch::Welcome => view.open(Welcome),
        Launch::File(matches) if !matches.is_empty() => {
            view.sessions = matches;
            view.open(Resume);
        }
        Launch::Resume(guard) => {
            view.writer = Some(guard);
            view.refresh(true)?;
        }
        _ => view.refresh(false)?,
    }
    // Coalesce a burst into one draw and atomic save. A frame acknowledging
    // a structural change is never shown before its recovery point is written.
    let mut changed = true;
    let mut input = input::Input::default();
    loop {
        for auxiliary in [false, true] {
            match view.receive(auxiliary, true) {
                Ok(updated) => changed |= updated,
                Err(e) => {
                    view.message = e.to_string();
                    changed = true;
                }
            }
        }
        if view.form.due.is_some_and(|t| Instant::now() >= t) {
            view.start_preview();
            changed = true;
        }
        if changed {
            if let Err(e) = view.apply_navigation(&mut screen) {
                view.message = e.to_string();
            }
            view.sync_page();
            if let Err(e) = view.save() {
                view.message = format!("Save failed: {e}");
            }
            screen.draw(&mut view)?;
            changed = false;
        }
        let active = view.worker.is_some() || view.auxiliary.is_some() || view.form.due.is_some();
        let delay = Duration::from_millis(if active { 24 } else { 100 });
        for i in 0..128 {
            let wait = if i == 0 { delay } else { Duration::ZERO };
            let Some(event) = input.next(wait, (view.width, view.height))? else {
                break;
            };
            let result = match event {
                event::Event::Key(k) if k.kind != KeyEventKind::Release => view.key(k, &mut screen),
                event::Event::Paste(text) => view.paste(&text).map(|_| true),
                event::Event::Resize(_, _) => {
                    view.redraw = true;
                    Ok(true)
                }
                _ => Ok(true),
            };
            changed = true;
            match result {
                Ok(false) => {
                    view.shutdown()?;
                    return Ok(0);
                }
                Ok(true) => {}
                Err(e) => view.message = e.to_string(),
            }
        }
    }
}
