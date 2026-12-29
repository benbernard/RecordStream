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
            Some(query) => search::matches(query.split_whitespace().next().unwrap_or_default()),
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
    fn schedule_preview(&mut self) {
        self.auxiliary = None;
        self.form.waiting_for = None;
        self.form.sample = None;
        self.form.row = 0;
        self.form.due = Some(Instant::now() + Duration::from_millis(160));
    }
    pub(super) fn start_preview(&mut self) {
        self.form.due = None;
        self.form.waiting_for = None;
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
                    input: vec![],
                    output: vec![],
                    message: if waiting {
                        format!("Waiting for stage {i}…")
                    } else {
                        "Upstream output unavailable".into()
                    },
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
        let cfg = if self.modal == Edit {
            match self.draft_config() {
                Ok(cfg) => Some(cfg),
                Err(e) => {
                    self.form.sample = Some(Preview {
                        input: vec![],
                        output: vec![],
                        message: e.to_string(),
                    });
                    return;
                }
            }
        } else {
            None
        };
        self.auxiliary = Some(jobs::preview(source, text, cfg, self.form.opt_in));
    }
    fn draft_config(&self) -> io::Result<V> {
        if self.form.query.starts_with("recs ") {
            let mut cfgs = command::parse(&self.form.query)?;
            if cfgs.len() != 1 {
                return Err(command::invalid("Enter one stage at a time"));
            }
            return Ok(cfgs.remove(0));
        }
        let args = command::words(&self.form.query)?;
        Ok(command::config(&self.form.op, &args))
    }
    fn commit(&mut self, pipe: bool) -> io::Result<()> {
        let cfg = self
            .draft_config()
            .and_then(|v| {
                command::valid(&v)?;
                Ok(v)
            })
            .map_err(|e| command::invalid(format!("Stage {} · {e}", self.stage_number())))?;
        let cursor = self.s["cursorStageId"].clone();
        let action = match self.form.place {
            Place::Before if !cursor.is_null() => {
                json!({"type":"INSERT_STAGE_BEFORE","config":cfg,"beforeStageId":cursor})
            }
            Place::Replace => json!({"type":"UPDATE_STAGE_ARGS","stageId":cursor,"config":cfg}),
            _ => json!({"type":"ADD_STAGE","config":cfg,"afterStageId":cursor}),
        };
        self.open(Main);
        self.edit(action)?;
        if pipe && self.modal == Main {
            self.add(Place::After);
        }
        Ok(())
    }
    fn choose_operation(&mut self) -> io::Result<()> {
        let (name, args) = if let Some(query) = self.form.query.strip_prefix("recs ") {
            let query = query.trim_start();
            let first = query.split_whitespace().next().unwrap_or_default();
            let name = if first.starts_with('!') {
                first.to_owned()
            } else {
                let Some(op) = self.choices().get(self.selected).copied() else {
                    return Err(command::invalid(
                        "No matching operation. Type !program for an external command.",
                    ));
                };
                op.name.clone()
            };
            (name, query[first.len()..].trim_start().to_owned())
        } else {
            let words = command::words(&self.form.query)?;
            let Some((name, args)) = words.split_first() else {
                return Err(command::invalid("Type a command"));
            };
            let name = if known(name) || name.starts_with('!') {
                name.clone()
            } else {
                format!("!{name}")
            };
            (
                name,
                shlex::try_join(args.iter().map(String::as_str)).unwrap_or_default(),
            )
        };
        let value = if args.is_empty() {
            self.form.args.clone()
        } else {
            args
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
            .replace(['\r', '\n'], " ");
        self.input_text(&new, json!({}))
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
            self.selected = 0;
            self.form.doc = 0;
            let query = self
                .form
                .query
                .strip_prefix("recs ")
                .unwrap_or(&self.form.query);
            if let Some((first, _)) = query.split_once(' ') {
                if !first.is_empty()
                    && (known(first)
                        || first.starts_with('!')
                        || !self.form.query.starts_with("recs "))
                {
                    self.choose_operation()?;
                }
            }
        }
        if self.modal == Edit {
            if command::ends_pipe(&self.form.query) {
                self.form.query.pop();
                self.form.query = self.form.query.trim_end().to_owned();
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

    pub(super) fn quick(&mut self, key: char, value: V) -> io::Result<()> {
        let field = self
            .field()
            .ok_or_else(|| command::invalid("Highlight a column with h or l first"))?
            .to_owned();
        let (name, args) = match key {
            's' => ("sort", vec!["-k".to_owned(), field]),
            'c' => (
                "collate",
                vec!["-k".to_owned(), field, "-a".into(), "count".into()],
            ),
            _ => {
                // Spotlight counts JSON types separately. A string comparison
                // alone would merge true with "true", or 42 with "42".
                let types = list(&self.meta()["schema"])
                    .iter()
                    .find(|v| v["name"] == field)
                    .map(|v| list(&v["types"]))
                    .unwrap_or_default();
                let ambiguous = types.len() > 1 && types.iter().any(|t| t == "string");
                let expr = if value.is_null() {
                    format!("!defined({{{{{field}}}}})")
                } else {
                    format!("{{{{{field}}}}} eq {}", json!(inspect::display(&value)))
                };
                if !field.contains(['/', '{', '}'])
                    && !ambiguous
                    && !value.is_object()
                    && !value.is_array()
                    && crate::expr::Expr::parse(&expr, true).is_some()
                {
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
