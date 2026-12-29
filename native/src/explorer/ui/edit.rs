use super::*;

impl View {
    pub(super) fn set_text(&mut self, text: String) {
        self.form.vim = vim::initial(text.chars().count());
        self.form.query = text;
    }
    pub(super) fn add(&mut self, place: Place) {
        self.form = Form {
            place,
            ..Form::default()
        };
        self.picker();
    }
    fn picker(&mut self) {
        self.open(Add);
        self.set_text("recs ".to_owned());
        self.schedule_preview();
    }
    pub(super) fn draft(&mut self, place: Place, name: String, args: String) {
        self.form = Form {
            place,
            op: name,
            ..Form::default()
        };
        self.open(Edit);
        self.set_text(args);
        self.schedule_preview();
    }
    pub(super) fn choices(&self) -> Vec<&'static search::Operation> {
        match self.form.query.strip_prefix("recs ") {
            Some(query) => search::matches(command::split_operation(query).0),
            None => vec![],
        }
    }
    pub(super) fn stage_number(&self) -> usize {
        let n = path(&self.s).len();
        if n == 0 {
            1
        } else {
            self.position() + 1 + usize::from(self.form.place == Place::After)
        }
    }
    pub(super) fn schedule_preview(&mut self) {
        self.auxiliary = None;
        self.form.waiting_for = None;
        self.form.sample = None;
        self.form.row = 0;
        self.form.due = Some(Instant::now() + Duration::from_millis(160));
    }
    pub(super) fn start_preview(&mut self) {
        self.form.due = None;
        self.form.waiting_for = None;
        // A previous "Waiting for stage" notice has no inspectable rows.
        // Keep queued sample navigation pending until the real result arrives.
        self.form.sample = None;
        let i = self.stage_number().saturating_sub(1);
        let (source, text) = if i > 0 {
            let id = &path(&self.s)[i - 1];
            let meta = output(&self.s, super::text(id));
            if meta.is_null() {
                let waiting = self.worker.is_some() && self.s["lastError"].is_null();
                if waiting {
                    self.form.waiting_for = Some(super::text(id).to_owned());
                }
                self.form.sample = Some(Preview {
                    message: if waiting {
                        format!("Waiting for stage {i}…")
                    } else if self.deferred {
                        "Upstream paused · Ctrl+C to return, then press r in the pipeline".into()
                    } else {
                        "Upstream output unavailable".into()
                    },
                    ..Preview::default()
                });
                return;
            }
            (
                data::file(&self.dir, self.input(), meta).ok(),
                data::is_text(meta),
            )
        } else {
            let path = self.input()["source"]["path"].as_str();
            (
                path.map(PathBuf::from),
                path.is_some_and(|p| search::detect(p) != true),
            )
        };
        // A draft can be incomplete, or contain several pasted operations.
        // The input is still valid and remains inspectable in either case.
        let cfg = (self.modal == Edit)
            .then(|| self.draft_config())
            .transpose();
        let original = source.is_some()
            && source.as_deref() == self.input()["source"]["path"].as_str().map(Path::new);
        self.auxiliary = Some(jobs::preview(source, original, text, cfg, self.form.opt_in));
    }
    fn draft_config(&self) -> io::Result<V> {
        let mut cfgs = self.draft_configs()?;
        if cfgs.len() != 1 {
            return Err(command::invalid(format!(
                "Enter applies {} stages together",
                cfgs.len()
            )));
        }
        Ok(cfgs.remove(0))
    }
    fn draft_configs(&self) -> io::Result<Vec<V>> {
        let position = self.stage_number();
        command::segments(&self.form.query)
            .into_iter()
            .enumerate()
            .map(|(i, segment)| {
                let cfg =
                    if i == 0 && !segment.starts_with("recs ") && !segment.starts_with("recs-") {
                        command::words(segment).map(|args| command::config(&self.form.op, &args))
                    } else {
                        command::parse_stage(segment)
                    };
                cfg.and_then(|v| {
                    command::valid(&v)?;
                    Ok(v)
                })
                .map_err(|e| command::invalid(format!("Stage {} · {e}", position + i)))
            })
            .collect()
    }
    pub(super) fn commit(&mut self, pipe: bool) -> io::Result<()> {
        let mut cfgs = self.draft_configs()?;
        if Self::needs_choice(self.input()) {
            // Keep the exact text and Vim cursor, including quotes. A
            // previous sample approval never transfers to a changed file.
            let mut form = std::mem::take(&mut self.form);
            form.opt_in = false;
            form.sample = None;
            self.pending = Some(Pending::Draft {
                form: Box::new(form),
                pipe,
            });
            self.open(Large);
            return Ok(());
        }
        let cfg = cfgs.remove(0);
        let cursor = self.s["cursorStageId"].clone();
        let mut action = match self.form.place {
            Place::Before if !cursor.is_null() => {
                json!({"type":"INSERT_STAGE_BEFORE","config":cfg,"beforeStageId":cursor})
            }
            Place::Replace => json!({"type":"UPDATE_STAGE_ARGS","stageId":cursor,"config":cfg}),
            _ => json!({"type":"ADD_STAGE","config":cfg,"afterStageId":cursor}),
        };
        action["following"] = V::Array(cfgs);
        self.apply_edit(action, None)?;
        if self.modal == Edit {
            self.open(Main);
        }
        if pipe && self.modal == Main {
            self.add(Place::After);
        }
        Ok(())
    }
    fn choose_operation(&mut self) -> io::Result<()> {
        let query = self.form.query.strip_prefix("recs ");
        let (first, rest) = command::split_operation(query.unwrap_or(&self.form.query));
        let name = if query.is_some() && !first.starts_with('!') {
            let Some(op) = self.choices().get(self.selected).copied() else {
                return Err(command::invalid(
                    "No matching operation. Type !program for an external command.",
                ));
            };
            op.name.clone()
        } else {
            let words = command::words(first)?;
            let Some(name) = words.first().filter(|s| !s.is_empty() && *s != "!") else {
                return Err(command::invalid("Type a program name after !"));
            };
            if known(name) || name.starts_with('!') {
                name.clone()
            } else {
                format!("!{name}")
            }
        };
        let args = rest.trim_start();
        let value = if args.is_empty() {
            self.form.args.clone()
        } else {
            args.to_owned()
        };
        self.draft(self.form.place, name, value);
        Ok(())
    }
    fn submit(&mut self) -> io::Result<()> {
        let value = self.form.query.trim().to_owned();
        match self.modal {
            Add => self.choose_operation(),
            Edit => self.commit(false),
            FilePath => self.open_file(&value),
            Name | CopyName => self.name_session(&value),
            Fork => self.fork(&value),
            _ => Ok(()),
        }
    }
    pub(super) fn form_rows(&self) -> &[V] {
        let Some(sample) = &self.form.sample else {
            return &[];
        };
        if self.form.tab == 2 {
            &sample.output
        } else {
            &sample.input
        }
    }

    pub(super) fn text_form(&self) -> bool {
        matches!(self.modal, Add | Edit | FilePath | Name | CopyName | Fork)
    }

    pub(super) fn paste(&mut self, value: &str) -> io::Result<()> {
        if !self.text_form() || self.form.tab != 0 || self.form.vim["mode"] != "insert" {
            self.message = "Open a text field before pasting".into();
            return Ok(());
        }
        let new = value
            .replace("\\\r\n", " ")
            .replace("\\\n", " ")
            .replace("\\\r", " ")
            .replace(['\r', '\n'], " ");
        let value = if self.modal == Add && self.form.query == "recs " {
            let s = new.trim_start();
            s.strip_prefix("recs ")
                .or_else(|| s.strip_prefix("recs-"))
                .unwrap_or(s)
        } else {
            &new
        };
        self.input_text(value, json!({"paste":true}))
    }

    fn input_text(&mut self, input: &str, flags: V) -> io::Result<()> {
        let result = vim::process(input, &flags, self.form.vim.take(), &self.form.query);
        self.form.vim = result["state"].clone();
        if result["submitted"] == true {
            return self.submit();
        }
        if result["escaped"] == true {
            return self.cancel();
        }
        if result["value"] == self.form.query {
            return Ok(());
        }
        self.form.query = text(&result["value"]).to_owned();
        // Consent to preview a command applies only to those arguments.
        self.form.opt_in = false;
        if self.modal == Add {
            if self.form.query == "recs recs " {
                self.set_text("recs ".to_owned());
            }
            self.selected = 0;
            self.form.doc = 0;
            let query = self
                .form
                .query
                .strip_prefix("recs ")
                .unwrap_or(&self.form.query);
            let (first, rest) = command::split_operation(query);
            if !rest.is_empty()
                && !first.is_empty()
                && (known(first) || first.starts_with('!') || !self.form.query.starts_with("recs "))
            {
                self.choose_operation()?;
            }
        }
        if self.modal == Edit {
            if input == "|" && flags["paste"] != true && command::ends_pipe(&self.form.query) {
                self.form.query.pop();
                self.form.query = self.form.query.trim_end().to_owned();
                self.form.vim["cursorOffset"] = self.form.query.chars().count().into();
                return self.commit(true);
            }
            self.schedule_preview();
        }
        Ok(())
    }

    pub(super) fn form_key(&mut self, key: KeyEvent) -> io::Result<()> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let editor = matches!(self.modal, Add | Edit);
        let code = key.code;
        if self.form.zoom.is_some() {
            return self.detail_key(code);
        }
        if editor && matches!(code, K::Tab | K::BackTab) {
            let n = if self.modal == Add { 2 } else { 3 };
            self.form.tab = (self.form.tab + if code == K::Tab { 1 } else { n - 1 }) % n;
            self.form.row = 0;
            return Ok(());
        }
        if self.modal == Edit && ctrl && code == K::Char('o') {
            self.form.args = self.form.query.clone();
            self.picker();
            return Ok(());
        }
        if self.modal == Edit
            && ctrl
            && code == K::Char('e')
            && self
                .draft_config()
                .is_ok_and(|cfg| !command::previewable(&cfg))
        {
            self.form.opt_in = !self.form.opt_in;
            self.schedule_preview();
            return Ok(());
        }
        if editor
            && (code == K::PageDown
                || code == K::PageUp
                || (ctrl
                    && (code == K::Char('d')
                        && (self.form.tab > 0
                            || self.form.vim["cursorOffset"] == self.form.query.chars().count())
                        || code == K::Char('u') && self.form.tab > 0)))
        {
            let page = (self.height / 6).max(1);
            self.form.doc = if matches!(code, K::PageUp | K::Char('u')) {
                self.form.doc.saturating_sub(page)
            } else {
                (self.form.doc + page).min(self.doc_lines().len().saturating_sub(1))
            };
            return Ok(());
        }
        if self.form.tab != 0 {
            let n = self.form_rows().len();
            match code {
                K::Esc => {
                    self.form.tab = 0;
                }
                K::Down | K::Char('j') => {
                    self.form.row = (self.form.row + 1).min(n.saturating_sub(1))
                }
                K::Up | K::Char('k') => self.form.row = self.form.row.saturating_sub(1),
                K::Home => self.form.row = 0,
                K::End => self.form.row = n.saturating_sub(1),
                K::Enter if n > 0 => {
                    self.form.zoom = Some(self.form.row);
                    self.form.choice = self.selected;
                    self.selected = 0;
                    self.collapsed.clear();
                }
                K::Enter => self.message = "No sample records to inspect".into(),
                _ => {}
            }
            return Ok(());
        }
        if self.modal == Add && matches!(code, K::Up | K::Down) {
            self.selected = if code == K::Up {
                self.selected.saturating_sub(1)
            } else {
                (self.selected + 1).min(self.choices().len().saturating_sub(1))
            };
            self.form.doc = 0;
            return Ok(());
        }
        let flags = json!({"ctrl":ctrl,"meta":key.modifiers.contains(KeyModifiers::ALT),
            "leftArrow":code==K::Left,"rightArrow":code==K::Right,"upArrow":code==K::Up,
            "downArrow":code==K::Down,"escape":code==K::Esc,"backspace":code==K::Backspace,
            "delete":code==K::Delete,"tab":code==K::Tab,"return":code==K::Enter});
        let input = if let K::Char(c) = code {
            c.to_string()
        } else {
            String::new()
        };
        self.input_text(&input, flags)
    }

    pub(super) fn quick(&mut self, key: char, value: Option<V>) -> io::Result<()> {
        let field = self
            .spotlight_field()
            .ok_or_else(|| command::invalid("Highlight a column with h or l first"))?
            .to_owned();
        if matches!(key, 's' | 'c') {
            if field.contains(',') {
                return Err(command::invalid(
                    "Rename this field first · comma separates native keys",
                ));
            }
            if key == 'c'
                && field
                    .strip_prefix('#')
                    .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            {
                return Err(command::invalid(
                    "Rename this field first · collate treats #digits as an array index",
                ));
            }
            if field.is_empty() || field.starts_with(['!', '@']) || field.contains(['=', '\\']) {
                return Err(command::invalid(
                    "Rename this field first · reserved native key syntax",
                ));
            }
        }
        let (name, args) = match (key, value) {
            ('s', _) => ("sort", vec!["-k".to_owned(), field.replace('/', r"\/")]),
            ('c', _) => {
                // Collate resolves key groups before looking up the path.
                // Each pass consumes one escape. Sort only parses the path.
                let grouping = field.replace('/', r"\\/");
                let count = if field == "count" {
                    "group_size=count"
                } else {
                    "count"
                };
                (
                    "collate",
                    vec!["-k".to_owned(), grouping, "-a".into(), count.into()],
                )
            }
            (_, None) => ("explorer", vec!["--match-missing".into(), field]),
            (_, Some(value)) => {
                // Keep simple text filters editable as grep. A saved filter
                // may later run against a different input with mixed types.
                let types = list(&self.meta()["schema"])
                    .iter()
                    .find(|v| v["name"] == field)
                    .map(|v| list(&v["types"]))
                    .unwrap_or_default();
                let expr = value
                    .as_str()
                    .filter(|s| {
                        types.len() <= 1
                            && !field.starts_with('@')
                            && !field.contains(['/', '{', '}'])
                            && !matches!(*s, "" | "true" | "false" | "null")
                            && !s.starts_with(['[', '{'])
                            && s.parse::<f64>().is_err()
                    })
                    .map(|_| format!("{{{{{field}}}}} eq {value}"))
                    .filter(|e| crate::expr::Expr::parse(e, true).is_some());
                if let Some(expr) = expr {
                    ("grep", vec!["--lang".into(), "fast".into(), expr])
                } else {
                    // Arrays, objects and literal keys such as "a/b" are
                    // data, never generated user code or path expressions.
                    (
                        "explorer",
                        vec!["--match-json".into(), field, value.to_string()],
                    )
                }
            }
        };
        let args = shlex::try_join(args.iter().map(String::as_str))
            .map_err(|_| command::invalid("NUL in field"))?;
        self.draft(Place::After, name.into(), args);
        Ok(())
    }
}
