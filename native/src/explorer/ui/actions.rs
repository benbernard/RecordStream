use super::*;
use base64::Engine;

impl View {
    pub(super) fn cancel(&mut self) -> io::Result<()> {
        match self.modal {
            Resume => {
                self.open(Main);
                self.refresh(false)?;
            }
            Fork | DeleteFork => self.manager(Forks),
            FilePath if !self.from_welcome => self.manager(Inputs),
            FilePath => self.open(Welcome),
            Large => match self.pending.take() {
                Some(Pending::Add(_)) => self.manager(Inputs),
                Some(Pending::Draft { form, .. }) => {
                    self.open(Edit);
                    self.form = *form;
                    self.schedule_preview();
                }
                Some(Pending::Edit(action))
                    if matches!(text(&action["type"]), "SWITCH_INPUT" | "REMOVE_INPUT") =>
                {
                    self.manager(Inputs)
                }
                Some(_) => self.open(Main),
                None => {
                    *self = Self::new(&self.base, initial())?;
                    self.open(Welcome);
                }
            },
            _ => self.open(Main),
        }
        Ok(())
    }

    fn manager(&mut self, modal: Modal) {
        self.open(modal);
        let (map, key) = if modal == Forks {
            ("forks", "activeForkId")
        } else {
            ("inputs", "activeInputId")
        };
        self.selected = self.s[map]
            .as_object()
            .unwrap()
            .keys()
            .position(|k| k == &self.s[key])
            .unwrap_or_default();
    }
    pub(super) fn item(&self, map: &str) -> Option<String> {
        self.s[map].as_object()?.keys().nth(self.selected).cloned()
    }

    pub(super) fn open_file(&mut self, name: &str) -> io::Result<()> {
        if name.is_empty() {
            return Err(command::invalid("Enter a file path"));
        }
        let file = session::absolute(name);
        let meta = fs::metadata(&file).map_err(|e| io::Error::other(format!("{name}: {e}")))?;
        if !meta.is_file() {
            return Err(command::invalid("Choose a regular file"));
        }
        if self.from_welcome {
            let mut s = initial();
            reduce(&mut s, &input_action(name));
            let cfg = search::detect(name);
            if cfg.is_object() {
                reduce(&mut s, &json!({"type":"ADD_STAGE","config":cfg}));
            }
            s["undoStack"] = json!([]);
            let mut view = Self::new(&self.base, s)?;
            view.sessions = session::matches(&self.base, name);
            if !view.sessions.is_empty() {
                view.open(Resume);
            } else {
                view.refresh(false)?;
            }
            *self = view;
        } else if meta.len() > 100 * 1024 * 1024 {
            self.pending = Some(Pending::Add(name.to_owned()));
            self.open(Large);
        } else {
            self.add_input(name)?;
            self.open(Main);
            self.refresh(false)?;
        }
        Ok(())
    }
    fn add_input(&mut self, name: &str) -> io::Result<()> {
        let action = input_action(name);
        if let Some((_, input)) = self.s["inputs"]
            .as_object()
            .unwrap()
            .iter()
            .find(|(_, v)| v["source"] == action["source"])
        {
            let switch = json!({"type":"SWITCH_INPUT","inputId":input["id"]});
            self.action(switch);
        } else {
            self.action(action);
            let cfg = search::detect(name);
            if cfg.is_object() && path(&self.s).is_empty() {
                self.action(json!({"type":"ADD_STAGE","config":cfg}));
                // Opening a detected input is a single undoable gesture.
                self.s["undoStack"].as_array_mut().unwrap().pop();
            }
        }
        self.reset_scroll();
        Ok(())
    }
    pub(super) fn approve_size(&mut self, stamp: V) {
        let id = text(&self.s["activeInputId"]).to_owned();
        self.s["inputs"][&id]["approved"] = stamp;
    }
    fn large(&mut self) -> io::Result<()> {
        // The file may have been moved while the dialog was open. Check it
        // before consuming the request, applying a policy or adding an input.
        let stamp = data::stamp(Path::new(self.large_path()))?;
        let pending = self.pending.take();
        self.action(
            json!({"type":"SET_CACHE_POLICY","policy":(["all","selective","none"][self.selected])}),
        );
        self.open(Main);
        match pending {
            Some(Pending::Draft { form, pipe }) => {
                self.approve_size(stamp);
                self.open(Edit);
                self.form = *form;
                return self.commit(pipe);
            }
            Some(Pending::Edit(action)) => return self.apply_edit(action, Some(stamp)),
            Some(Pending::Add(name)) => self.add_input(&name)?,
            Some(Pending::Rerun) => {
                self.approve_size(stamp);
                return self.rerun();
            }
            None => {}
        }
        self.approve_size(stamp);
        self.refresh(false)
    }

    pub(super) fn fork(&mut self, name: &str) -> io::Result<()> {
        if self.current().is_empty() {
            return Err(command::invalid("Select a stage to fork"));
        }
        let mut number = self.s["forks"].as_object().unwrap().len();
        let exists = |n: &str| {
            self.s["forks"]
                .as_object()
                .unwrap()
                .values()
                .any(|v| v["name"] == n)
        };
        let name = if name.is_empty() {
            while exists(&format!("fork-{number}")) {
                number += 1
            }
            format!("fork-{number}")
        } else {
            if exists(name) {
                return Err(command::invalid("A fork with that name already exists"));
            }
            name.into()
        };
        self.open(Main);
        self.edit(json!({"type":"CREATE_FORK","name":name,"atStageId":self.s["cursorStageId"],"inherit":true}))
    }
    pub(super) fn name_session(&mut self, name: &str) -> io::Result<()> {
        if name.is_empty() || name.contains(char::is_control) {
            return Err(command::invalid("Enter a nonempty session name"));
        }
        if session::sessions(&self.base).iter().any(|m| {
            (m["name"] == name || m["sessionId"] == name)
                && (m["sessionId"] != self.s["sessionId"] || self.modal == CopyName)
        }) {
            return Err(command::invalid("Session name is already in use"));
        }
        if self.modal == CopyName {
            self.save()?;
            let mut next = self.s.clone();
            next["sessionId"] = id().into();
            next["createdAt"] = now().into();
            next["sessionName"] = name.into();
            let dir = session::directory(&self.base, &next)?;
            session::cache_dir(&dir)?;
            for token in saved_tokens(&self.s) {
                let source = session::artifact(&self.dir, &token)?;
                let dest = session::artifact(&dir, &token)?;
                if fs::hard_link(&source, &dest).is_err() {
                    fs::copy(source, dest)?;
                }
            }
            next["cache"]
                .as_object_mut()
                .unwrap()
                .retain(|_, v| cache::retain(&self.s["cacheConfig"], &v["stageId"]));
            session::save(&self.base, &next)?;
            self.resume(text(&next["sessionId"]))?;
        } else {
            self.action(json!({"type":"SET_SESSION_NAME","name":name}));
            self.save()?;
            self.open(Main);
        }
        self.message = format!("Saved session {name}");
        Ok(())
    }

    fn copy(&mut self, value: &str) -> io::Result<()> {
        let data = base64::engine::general_purpose::STANDARD.encode(value);
        let mut out = io::stdout().lock();
        write!(out, "\x1b]52;c;{data}\x07")?;
        out.flush()?;
        self.message = "Sent copy request (OSC 52) · use X to save a file".into();
        Ok(())
    }
    pub(super) fn export_notice(&self) -> Option<&'static str> {
        match self.stage_input_change() {
            Some(StageInputChange::Unavailable(_)) => {
                return Some("Stage input unavailable · restore it before running");
            }
            Some(StageInputChange::Changed(_)) => {
                return Some("Stage input changed · press r to refresh results");
            }
            None => {}
        }
        // Export the real source path, never a private, temporary cache.
        // Compare it at export time: it can change while a session is open.
        let input = self.input();
        let source = input["source"]["path"].as_str()?;
        let first = path(&self.s)
            .iter()
            .map(|id| &self.s["stages"][text(id)]["config"])
            .find(|cfg| cfg["enabled"] == true);
        if first.is_some_and(command::independent) {
            return None;
        }
        match data::stamp(Path::new(source)) {
            Err(_) => Some("Input unavailable · restore it before running"),
            Ok(stamp) if !input["stamp"].is_null() && input["stamp"] != stamp => {
                Some("Input changed · press r to refresh results")
            }
            _ => None,
        }
    }

    fn export(&mut self, mode: &str, save: bool) -> io::Result<()> {
        let script = command::export(&self.s, mode)?;
        if save {
            let mut file = tempfile::Builder::new()
                .prefix("recs-pipeline-")
                .suffix(".sh")
                .tempfile()?;
            file.write_all(script.as_bytes())?;
            let (_, file) = file.keep().map_err(|e| e.error)?;
            self.message = format!("Saved to {}", file.display());
        } else {
            self.copy(&script)?;
        }
        if let Some(note) = self.export_notice() {
            self.message = format!("{note} · {}", self.message);
        }
        if self.modal == Export {
            self.open(Main);
        }
        Ok(())
    }
    fn editor(&mut self, screen: &mut screen::Screen) -> io::Result<()> {
        if self.partial["stageId"] == self.current() {
            return Err(command::invalid(
                "Wait for the stage to finish before opening the editor",
            ));
        }
        let path = self.file()?;
        self.save()?;
        let suffix = if data::is_text(self.meta()) {
            ".txt"
        } else {
            ".jsonl"
        };
        let mut file = tempfile::Builder::new()
            .prefix("recs-explorer-")
            .suffix(suffix)
            .tempfile()?;
        io::copy(&mut fs::File::open(path)?, &mut file)?;
        self.message = screen.editor(&file.into_temp_path())?;
        Ok(())
    }
    pub(super) fn detail_item(&self) -> Option<&V> {
        if let Some(i) = self.form.zoom {
            self.form_rows().get(i)
        } else {
            self.record()
        }
    }
    pub(super) fn tree(&self) -> Vec<V> {
        match self.detail_item() {
            Some(v) if v.is_object() => inspect::tree(v, &self.collapsed),
            Some(v) => vec![json!({"label":"value","value":v,"depth":0})],
            _ => vec![],
        }
    }
    pub(super) fn detail_key(&mut self, code: K) -> io::Result<()> {
        let code = if let Some(line) = self.detail_item().and_then(V::as_str) {
            match code {
                K::Char('k') | K::Up => K::Left,
                K::Char('j') | K::Down => K::Right,
                K::Char('y') => return self.copy(&screen::clean(line)),
                _ => code,
            }
        } else {
            code
        };
        match code {
            K::Esc | K::Char('q') => {
                if let Some(i) = self.form.zoom.take() {
                    self.form.row = i;
                    self.selected = self.form.choice;
                    self.modal_pan = 0;
                } else {
                    self.open(Main);
                }
            }
            K::Char('h' | 'l') | K::Left | K::Right => {
                let back = matches!(code, K::Char('h') | K::Left);
                let next = |i: usize, n: usize| {
                    if back {
                        i.saturating_sub(1)
                    } else {
                        (i + 1).min(n.saturating_sub(1))
                    }
                };
                if let Some(i) = self.form.zoom {
                    self.form.zoom = Some(next(i, self.form_rows().len()));
                } else {
                    self.s["inspector"]["scrollOffset"] =
                        next(self.row(), data::len(self.meta())).into();
                    self.s["inspector"]["lineOffset"] = 0.into();
                    self.dirty = true;
                    self.sync_page();
                }
                self.collapsed.clear();
                self.selected = 0;
                self.modal_pan = 0;
            }
            K::Char(' ') | K::Enter | K::Char('y') => {
                if let Some(v) = self.tree().get(self.selected) {
                    if code == K::Char('y') {
                        let value = match &v["value"] {
                            V::String(s) => s.clone(),
                            v => serde_json::to_string_pretty(v)?,
                        };
                        self.copy(&value)?;
                    } else if v["isContainer"] == true {
                        let path = text(&v["path"]);
                        if !self.collapsed.remove(path) {
                            self.collapsed.insert(path.to_owned());
                        }
                    } else {
                        self.message = "Scalar value · y copies this field".into();
                    }
                }
            }
            _ => self.navigate(code, self.tree().len()),
        }
        Ok(())
    }
    fn navigate(&mut self, code: K, n: usize) {
        let page = self.height.saturating_sub(7).max(1);
        let last = n.saturating_sub(1);
        match code {
            K::Char('j') | K::Down => self.selected = (self.selected + 1).min(last),
            K::Char('k') | K::Up => self.selected = self.selected.saturating_sub(1),
            K::Home => self.selected = 0,
            K::End => self.selected = last,
            K::PageDown => self.selected = (self.selected + page).min(last),
            K::PageUp => self.selected = self.selected.saturating_sub(page),
            K::Char('[') => self.modal_pan = self.modal_pan.saturating_sub(12),
            K::Char(']') => self.modal_pan += 12,
            _ => {}
        }
    }
    fn modal_key(&mut self, key: KeyEvent) -> io::Result<bool> {
        let code = key.code;
        if self.text_form() {
            self.form_key(key)?;
            return Ok(true);
        }
        if self.modal == Detail {
            self.detail_key(code)?;
            return Ok(true);
        }
        if code == K::Esc {
            if self.modal != Welcome {
                self.cancel()?;
            }
            return Ok(true);
        }
        let confirm = matches!(code, K::Enter | K::Char('y'));
        let choose = matches!(code, K::Char(' ') | K::Enter);
        match self.modal {
            Help if matches!(code, K::Char('?' | 'q')) => self.open(Main),
            Help => self.navigate(
                code,
                HELP.len().saturating_sub(self.height.saturating_sub(5)) + 1,
            ),
            Welcome if code == K::Char('q') => return Ok(false),
            Welcome if code == K::Char('n') => {
                *self = View::new(&self.base, initial())?;
            }
            Welcome if matches!(code, K::Char('o' | 'i')) => {
                self.from_welcome = true;
                self.open(FilePath);
            }
            Resume if code == K::Char('n') => self.cancel()?,
            Welcome | Resume if code == K::Enter => {
                if let Some(s) = self.sessions.get(self.selected) {
                    let id = text(&s["sessionId"]).to_owned();
                    self.resume(&id)?;
                } else if self.modal == Resume {
                    self.cancel()?;
                } else {
                    self.message = "Use o to open a file or n to start empty".into();
                }
            }
            Welcome | Resume => self.navigate(
                code,
                self.sessions.len() + usize::from(self.modal == Resume),
            ),
            Delete if confirm => {
                self.open(Main);
                self.edit(json!({"type":"DELETE_STAGE","stageId":self.s["cursorStageId"]}))?;
            }
            DeleteFork if confirm => {
                let id = self.item("forks").unwrap_or_default();
                self.open(Main);
                self.edit(json!({"type":"DELETE_FORK","forkId":id,"recall":true}))?;
            }
            Delete | DeleteFork if code == K::Char('n') => self.cancel()?,
            Save if code == K::Enter => {
                let copy = self.selected == 1;
                self.open(if copy { CopyName } else { Name });
                if !copy {
                    self.set_text(text(&self.s["sessionName"]).into());
                }
            }
            Save => self.navigate(code, 2),
            Export if code == K::Enter => self.export(
                if self.selected == 1 {
                    "chain"
                } else {
                    "script"
                },
                self.selected == 2,
            )?,
            Export if matches!(code, K::PageUp | K::PageDown) => {
                let page = self
                    .height
                    .saturating_sub(8 + self.export_notice_rows().len())
                    .max(1);
                let n = command::export(
                    &self.s,
                    if self.selected == 1 {
                        "chain"
                    } else {
                        "script"
                    },
                )
                .map_or(1, |s| s.lines().count());
                self.export_top = if code == K::PageUp {
                    self.export_top.saturating_sub(page)
                } else {
                    (self.export_top + page).min(n.saturating_sub(page))
                };
            }
            Export if matches!(code, K::Char('x' | 'X')) => self.selected = (self.selected + 1) % 3,
            Export => self.navigate(code, 3),
            Large if code == K::Enter => self.large()?,
            Large => self.navigate(code, 3),
            Forks if code == K::Char('n') => self.open(Fork),
            Forks if code == K::Char('d') => {
                let id = self.item("forks").unwrap_or_default();
                if self.s["forks"][&id]["parentForkId"].is_null() {
                    self.message = "Keep the main fork".into();
                } else {
                    self.modal = DeleteFork;
                }
            }
            Forks if choose => {
                if let Some(id) = self.item("forks") {
                    self.open(Main);
                    self.edit(json!({"type":"SWITCH_FORK","forkId":id,"recall":true}))?;
                }
            }
            Forks => self.navigate(code, self.s["forks"].as_object().unwrap().len()),
            Inputs if code == K::Char('a') => {
                self.from_welcome = false;
                self.open(FilePath);
            }
            Inputs if code == K::Char('d') => {
                if self.s["inputs"].as_object().unwrap().len() < 2 {
                    self.message = "Cannot remove the only input".into();
                } else if let Some(id) = self.item("inputs") {
                    self.open(Main);
                    self.edit(json!({"type":"REMOVE_INPUT","inputId":id}))?;
                }
            }
            Inputs if choose => {
                if let Some(id) = self.item("inputs") {
                    self.open(Main);
                    self.edit(json!({"type":"SWITCH_INPUT","inputId":id}))?;
                } else {
                    self.from_welcome = false;
                    self.open(FilePath);
                }
            }
            Inputs => self.navigate(code, self.s["inputs"].as_object().unwrap().len()),
            Spotlight if matches!(code, K::Char('s' | 'c')) => {
                // Sorting and grouping only need the field name.
                self.quick(if code == K::Char('s') { 's' } else { 'c' }, None)?;
            }
            Spotlight if code == K::Enter => {
                let value = &self.spotlight["items"][self.selected];
                if value.is_array() {
                    self.quick('g', (value[2] != true).then(|| value[0].clone()))?;
                } else {
                    self.message = "No values to filter".into();
                }
            }
            Spotlight if code == K::Char('q') => self.open(Main),
            Spotlight => self.navigate(code, list(&self.spotlight["items"]).len()),
            _ => {}
        }
        Ok(true)
    }

    fn scroll(&mut self, code: K) {
        if let Some((lines, page)) = self.error_lines() {
            let last = lines.len().saturating_sub(page);
            let line = self.line().min(last);
            let next = match code {
                K::Home => 0,
                K::End => last,
                K::PageDown => line + page,
                K::PageUp => line.saturating_sub(page),
                K::Down | K::Char('j') => line + 1,
                _ => line.saturating_sub(1),
            };
            self.s["inspector"]["lineOffset"] = next.min(last).into();
            self.dirty = true;
            return;
        }
        let page = self.height.saturating_sub(7).max(1);
        let mut row = self.row();
        let mut line = self.line();
        let last = self.count().saturating_sub(1);
        let pretty = self.mode() == "prettyprint";
        let lines = |v: &Self| {
            v.record()
                .and_then(|r| serde_json::to_string_pretty(r).ok())
                .map(|s| s.lines().count())
                .unwrap_or_default()
                .max(1)
        };
        match code {
            K::Home => {
                row = 0;
                line = 0;
                self.s["inspector"]["horizontalOffset"] = 0.into();
            }
            K::End => {
                row = last;
                self.s["inspector"]["scrollOffset"] = row.into();
                self.sync_page();
                line = if pretty {
                    lines(self).saturating_sub(page)
                } else {
                    0
                };
            }
            _ => {
                let down = matches!(code, K::Down | K::Char('j') | K::PageDown);
                let count = if matches!(code, K::PageDown | K::PageUp) {
                    page
                } else {
                    1
                };
                if pretty {
                    for _ in 0..count {
                        if down && line + 1 < lines(self) {
                            line += 1;
                        } else if !down && line > 0 {
                            line -= 1;
                        } else {
                            if down && row == last || !down && row == 0 {
                                break;
                            }
                            if down {
                                row += 1;
                            } else {
                                row -= 1;
                            }
                            self.s["inspector"]["scrollOffset"] = row.into();
                            self.sync_page();
                            line = if down { 0 } else { lines(self) - 1 };
                        }
                    }
                } else if down {
                    row = (row + count).min(last);
                } else {
                    row = row.saturating_sub(count);
                }
            }
        }
        self.s["inspector"]["scrollOffset"] = row.into();
        self.s["inspector"]["lineOffset"] = line.into();
        self.dirty = true;
    }

    fn move_stage(&mut self, code: K) -> io::Result<()> {
        let ids = path(&self.s);
        if ids.is_empty() {
            return Ok(());
        }
        let i = self.position();
        let last = ids.len() - 1;
        let page = self.height.saturating_sub(6) / 2;
        let next = match code {
            K::Home => 0,
            K::End => last,
            K::PageUp => i.saturating_sub(page),
            K::PageDown => (i + page).min(last),
            K::Char('h' | 'k') | K::Left | K::Up => i.saturating_sub(1),
            _ => (i + 1).min(last),
        };
        if i == next {
            return Ok(());
        }
        self.action(json!({"type":"SET_CURSOR","stageId":ids[next]}));
        self.reset_scroll();
        Ok(())
    }

    fn rerun(&mut self) -> io::Result<()> {
        let usable_before_cursor = |from: usize| {
            path(&self.s)[..self.position()]
                .iter()
                .skip(from)
                .any(|id| {
                    let m = output(&self.s, text(id));
                    (m["paged"] == true && m["direct"] != true) || m["legacy"] == true
                })
        };
        if matches!(self.stage_input_change(), Some(StageInputChange::Unavailable(i)) if !usable_before_cursor(i))
        {
            return Err(command::invalid(
                "Stage input unavailable · keeping saved output",
            ));
        }
        if self.source_missing() && self.saved_boundary().is_some() && !usable_before_cursor(0) {
            return Err(command::invalid(
                "Source unavailable · keeping saved output",
            ));
        }
        if self.running_stage().is_some_and(|running| {
            running == self.current()
                || path(&self.s)[self.position()..]
                    .iter()
                    .any(|id| id == running)
        }) {
            self.stop();
        }
        let error = &self.s["lastError"]["stageId"];
        let cursor = if path(&self.s)[..self.position()].contains(error) {
            error.clone()
        } else {
            self.s["cursorStageId"].clone()
        };
        if cursor.is_null() {
            let key = format!("{}:", text(&self.s["activeInputId"]));
            for section in ["cache", "failures"] {
                if let Some(results) = self.s[section].as_object_mut() {
                    results.shift_remove(&key);
                }
            }
        } else {
            self.action(json!({"type":"INVALIDATE_STAGE","stageId":cursor,"inputId":self.s["activeInputId"]}));
        }
        for id in path(&self.s).iter().map(text) {
            let cfg = &self.s["stages"][id]["config"];
            if self.gated(id) && cfg["enabled"] == true && output(&self.s, id)["paged"] != true {
                self.consent
                    .insert(self.approval_key(id), Approval::confirmed(cfg));
            }
        }
        self.reset_scroll();
        self.refresh(false)
    }
    // A fast Tab, h, c after submitting a stage should group by the last
    // column. Before the first frame there is no column to select, and c
    // on its own means copy. Defer only navigation and quick actions.
    fn awaiting_output(&self, end: bool) -> bool {
        self.worker.is_some()
            && self.s["lastError"].is_null()
            && (self.meta()["paged"] != true || end && self.partial["stageId"] == self.current())
    }

    fn awaiting_list(&self) -> bool {
        match self.modal {
            Spotlight => !self.spotlight["items"].is_array(),
            Add | Edit if self.form.tab > 0 && self.form.zoom.is_none() => {
                self.form.due.is_some()
                    || self.form.waiting_for.is_some()
                    || (self.form.sample.is_none() && self.auxiliary.is_some())
            }
            _ => false,
        }
    }

    fn defer_navigation(&mut self, code: K) -> bool {
        let row = matches!(
            code,
            K::Char('j' | 'k') | K::Down | K::Up | K::Home | K::End | K::Enter
        );
        let page = matches!(code, K::Char('[' | ']') | K::PageDown | K::PageUp);
        let target = if self.modal == Main && self.inspecting() {
            let motion = matches!(code, K::Char('h' | 'l' | 't') | K::Left | K::Right);
            let action =
                !self.navigation.is_empty() && matches!(code, K::Char('c' | 's' | 'g' | 'F'));
            if !(row || page || motion || action)
                || (self.navigation.is_empty() && !self.awaiting_output(code == K::End))
            {
                return false;
            }
            "output"
        } else if self.awaiting_list() && (row || page && self.modal == Spotlight) {
            if self.modal == Spotlight {
                "frequencies"
            } else {
                "sample"
            }
        } else {
            return false;
        };
        if self.navigation.len() < 256 {
            self.navigation.push(code);
            let escape = match self.modal {
                Spotlight => "closes Spotlight",
                Add | Edit => "returns to the form",
                _ => "cancels navigation",
            };
            self.message = format!("Waiting for {target} · Esc {escape}");
        } else {
            self.message = "Navigation buffer full · Esc cancels navigation".into();
        }
        true
    }

    pub(super) fn apply_navigation(&mut self, screen: &mut screen::Screen) -> io::Result<()> {
        if self.navigation.is_empty()
            || self.awaiting_list()
            || (self.modal == Main && self.awaiting_output(self.navigation.contains(&K::End)))
        {
            return Ok(());
        }
        let keys = std::mem::take(&mut self.navigation);
        self.message.clear();
        let target = self.modal;
        for code in keys {
            // A quick action may open a draft. Never type into it or submit
            // it with a key intended for a list that just finished loading.
            match self.modal {
                Main if self.inspecting() && self.meta()["paged"] == true => {
                    if code == K::Char('c') && self.field().is_none() {
                        self.message = "Highlight a table column with h or l first".into();
                        break;
                    }
                }
                Spotlight => {}
                Add | Edit
                    if target == self.modal
                        && self.form.tab > 0
                        && self.form.zoom.is_none()
                        && !self.form_rows().is_empty() => {}
                _ => break,
            }
            self.key(code.into(), screen)?;
        }
        Ok(())
    }

    pub(super) fn key(&mut self, key: KeyEvent, screen: &mut screen::Screen) -> io::Result<bool> {
        let code = key.code;
        if key.modifiers.contains(KeyModifiers::ALT)
            && matches!(code, K::Char('b' | 'f'))
            && !(self.text_form() && self.form.tab == 0 && self.form.vim["mode"] == "insert")
        {
            if !self.key(K::Esc.into(), screen)? {
                return Ok(false);
            }
            return self.key(code.into(), screen);
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        self.input_notice = None;
        self.message.clear();
        if ctrl && code == K::Char('c') {
            if matches!(self.modal, Welcome | Main) {
                return Ok(false);
            }
            self.cancel()?;
            return Ok(true);
        }
        if ctrl && code == K::Char('l') {
            self.redraw = true;
            return Ok(true);
        }
        if !ctrl && self.defer_navigation(code) {
            return Ok(true);
        }
        self.navigation.clear();
        if self.modal != Main {
            return self.modal_key(key);
        }
        let cursor = self.s["cursorStageId"].clone();
        let inspecting = self.inspecting();
        match code {
            K::Char('q') => return Ok(false),
            K::Char('?') => self.open(Help),
            K::Char('S') => self.open(if text(&self.s["sessionName"]).is_empty() {
                Name
            } else {
                Save
            }),
            K::Char('u') | K::Char('r') if ctrl || code == K::Char('u') => {
                let action = if code == K::Char('u') { "UNDO" } else { "REDO" };
                let history = if action == "UNDO" {
                    "undoStack"
                } else {
                    "redoStack"
                };
                if list(&self.s[history]).is_empty() {
                    self.message = format!("Nothing to {}", action.to_lowercase());
                } else {
                    self.edit(json!({"type":action}))?;
                }
            }
            K::Char('f') => self.fork("")?,
            K::Char('b') => self.manager(Forks),
            K::Char('i') => self.manager(Inputs),
            K::Char('p') if !cursor.is_null() => {
                self.action(json!({"type":"PIN_STAGE","stageId":cursor}));
                self.message = if list(&self.s["cacheConfig"]["pinnedStageIds"]).contains(&cursor) {
                    "Pinned stage for selective caching".into()
                } else {
                    "Unpinned stage".into()
                };
            }
            K::Char('X') => self.open(Export),
            K::Char('x') => self.export("script", false)?,
            K::Char('c') if self.field().is_none() => self.export("one", false)?,
            K::Char('v') => self.editor(screen)?,
            K::Char('r') if Self::needs_choice(self.input()) => {
                self.pending = Some(Pending::Rerun);
                self.open(Large);
            }
            K::Char('r') => self.rerun()?,
            K::Tab | K::BackTab | K::Enter if !inspecting || code != K::Enter => {
                self.action(json!({"type":"TOGGLE_FOCUS"}));
                if inspecting {
                    self.action(json!({"type":"CLEAR_COLUMN_HIGHLIGHT"}));
                }
            }
            K::Esc if self.field().is_some() => {
                self.action(json!({"type":"CLEAR_COLUMN_HIGHLIGHT"}));
            }
            K::Esc if inspecting => {
                self.action(json!({"type":"TOGGLE_FOCUS"}));
            }
            K::Esc if self.worker.is_some() => {
                let stage = self.running.take().map(|job| job.stage);
                self.stop();
                self.message = "Cancelled · press r to run again".into();
                if let Some(stage) = stage {
                    self.stopped(&stage, "Cancelled · press r to run again", true);
                }
            }
            K::Enter | K::Char('F')
                if inspecting && (code != K::Enter || self.mode() == "schema") =>
            {
                let field = self
                    .spotlight_field()
                    .ok_or_else(|| {
                        command::invalid(if self.mode() == "schema" {
                            "No fields to inspect"
                        } else {
                            "Highlight a column with h or l first"
                        })
                    })?
                    .to_owned();
                let file = self.file()?;
                self.open(Spotlight);
                self.spotlight = V::Null;
                self.auxiliary = Some(jobs::spotlight(file, field));
            }
            K::Enter if inspecting => {
                self.sync_page();
                if self.record().is_some() {
                    self.open(Detail);
                } else {
                    self.message = "No record to inspect".into();
                }
            }
            K::Char('t') if inspecting => {
                if data::is_text(self.meta()) {
                    self.message =
                        "Rendered text · use arrows to scroll, Enter to inspect a line".into();
                } else {
                    let next = match self.mode() {
                        "table" => "prettyprint",
                        "prettyprint" => "json",
                        "json" => "schema",
                        _ => "table",
                    };
                    self.action(json!({"type":"SET_VIEW_MODE","viewMode":next}));
                    self.reset_scroll();
                }
            }
            K::Char('h' | 'l') | K::Left | K::Right if inspecting && self.mode() == "table" => {
                let dir = if matches!(code, K::Left | K::Char('h')) {
                    "left"
                } else {
                    "right"
                };
                self.action(json!({"type":"MOVE_COLUMN_HIGHLIGHT","direction":dir,"fieldCount":list(&self.meta()["fieldNames"]).len()}));
                self.s["inspector"]["horizontalOffset"] = 0.into();
            }
            K::Char('h' | 'l' | '[' | ']') | K::Left | K::Right if inspecting => {
                let left = matches!(code, K::Left | K::Char('h' | '['));
                let step = if matches!(code, K::Char('[' | ']')) {
                    16
                } else {
                    6
                };
                let new = if left {
                    self.pan().saturating_sub(step)
                } else {
                    self.pan().saturating_add(step)
                };
                self.s["inspector"]["horizontalOffset"] = new.into();
                self.dirty = true;
            }
            K::Char('j' | 'k') | K::Down | K::Up | K::Home | K::End | K::PageDown | K::PageUp
                if inspecting =>
            {
                self.scroll(code)
            }
            K::Char(k @ ('g' | 's' | 'c')) if self.field().is_some() => {
                self.sync_page();
                let field = self.field().unwrap();
                if let Some(record) = self.record() {
                    self.quick(k, record.get(field).cloned())?;
                }
            }
            K::Char('g' | 's' | 'F') if inspecting => {
                self.message = "Highlight a table column with h or l first".into()
            }
            K::Char('j' | 'k' | 'h' | 'l')
            | K::Down
            | K::Up
            | K::Left
            | K::Right
            | K::Home
            | K::End
            | K::PageUp
            | K::PageDown => self.move_stage(code)?,
            K::Char('a' | 'A') => self.add(if code == K::Char('A') {
                Place::Before
            } else {
                Place::After
            }),
            K::Char('e' | 'd' | 'J' | 'K' | ' ' | 'p') if cursor.is_null() => {
                self.message = "No stage selected · a adds one".into()
            }
            K::Char('e') => {
                let cfg = &self.s["stages"][text(&cursor)]["config"];
                self.draft(Place::Replace, command::name(cfg), command::arguments(cfg));
            }
            K::Char('d') => self.open(Delete),
            K::Char(' ') => self.edit(json!({"type":"TOGGLE_STAGE","stageId":cursor}))?,
            K::Char(c @ ('J' | 'K')) => {
                if (c == 'K' && self.position() == 0)
                    || (c == 'J' && self.position() + 1 >= path(&self.s).len())
                {
                    self.message = "Already at the end of the pipeline in this direction".into();
                } else {
                    self.edit(json!({"type":"REORDER_STAGE","stageId":cursor,"direction":if c=='J'{"down"}else{"up"}}))?;
                }
            }
            _ => self.message = "Press ? for keyboard help".into(),
        }
        Ok(true)
    }
}
