use super::*;
use screen::{clean, pad, slice, width, wrap};

fn bar(left: &str, right: &str, w: usize) -> String {
    format!("{}{}", pad(left, w.saturating_sub(width(right))), right)
}
fn pointer(active: bool) -> &'static str {
    if active {
        "›"
    } else {
        " "
    }
}
fn window(i: usize, n: usize, h: usize) -> usize {
    i.saturating_sub(h / 2).min(n.saturating_sub(h))
}
// Show actual delimiters in commands without changing the editable argv.
fn command_text(value: &str) -> String {
    clean(
        &value
            .replace('\t', "⇥")
            .replace('\r', "␍")
            .replace('\n', "↵"),
    )
}

// Leave room for counts and state in the side-by-side panels. Keep the
// original external path in the selected command and exported argv.
fn stage_label(cfg: &V) -> String {
    if cfg["external"] == true {
        let name = text(&cfg["operationName"]);
        return format!("!{}", name.rsplit(['/', '\\']).next().unwrap_or(name));
    }
    command::name(cfg)
}
fn join(row: &V) -> String {
    if let Some(obj) = row.as_object() {
        obj.iter()
            .map(|(k, v)| format!("{k}={}", inspect::display(v)))
            .collect::<Vec<_>>()
            .join("  ")
    } else {
        inspect::display(row)
    }
}
fn count(meta: &V) -> String {
    let n = data::len(meta);
    let noun = if data::is_text(meta) {
        "line"
    } else {
        "record"
    };
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

fn warning_lines(message: &str, w: usize) -> Vec<String> {
    let mut lines = wrap(&format!("Warning · {message}"), w.saturating_sub(1));
    if lines.len() > 2 {
        lines.truncate(2);
        lines[1] = format!("{}…", slice(&lines[1], 0, w.saturating_sub(2)));
    }
    lines.into_iter().map(|s| format!(" {s}")).collect()
}

impl View {
    fn left_width(&self) -> usize {
        (self.width * 35 / 100).clamp(23, 51).min(self.width / 2)
    }
    pub(super) fn warning_lines(&self) -> Vec<String> {
        self.meta()["warning"].as_str().map_or_else(Vec::new, |s| {
            warning_lines(s, self.width.saturating_sub(self.left_width() + 1))
        })
    }
    pub(super) fn error_lines(&self) -> Option<(Vec<String>, usize)> {
        let error = &self.s["lastError"];
        if !error.is_object()
            || (error["stageId"] != self.current() && self.status(self.current()) != "blocked")
        {
            return None;
        }
        let w = self.width.saturating_sub(self.left_width() + 3);
        let tab = usize::from(self.s["forks"].as_object().is_some_and(|f| f.len() > 1));
        let available = self.height.saturating_sub(7 + tab).max(1);
        Some((wrap(text(&error["message"]), w), available))
    }
    fn title(&self, w: usize) -> String {
        let name = text(&self.s["sessionName"]);
        let input = if self.input().is_null() {
            "no file"
        } else {
            text(&self.input()["label"])
        };
        let session = if name.is_empty() {
            String::new()
        } else {
            format!("  ·  {name}")
        };
        let title = format!(" recs explorer  /  {input}{session}");
        let suffix = format!(
            "  undo {}  redo {}  ",
            list(&self.s["undoStack"]).len(),
            list(&self.s["redoStack"]).len()
        );
        if width(&title) + width(&suffix) <= w {
            return bar(&title, &suffix, w);
        }
        // Preserve both identifiers. A long filename must not hide which
        // saved session an edit is going to change.
        let prefix = if w >= 78 {
            " recs explorer "
        } else if w >= 56 {
            " recs "
        } else {
            " "
        };
        if name.is_empty() {
            return bar(&format!("{prefix}{input}"), &suffix, w);
        }
        let room = w.saturating_sub(width(&suffix) + width(prefix) + 3);
        let input_room = (room / 2).max(room.saturating_sub(width(name)));
        let filename = pad(input, input_room.min(width(input)));
        bar(&format!("{prefix}{filename} · {name}"), &suffix, w)
    }
    fn branches(&self, w: usize) -> String {
        let mut names = String::new();
        let mut end = 0;
        for (id, fork) in self.s["forks"].as_object().unwrap() {
            let name = text(&fork["name"]);
            if self.s["activeForkId"] == *id {
                let name = pad(name, width(name).min(w.saturating_sub(5)));
                names += &format!(" [{}] ", name.trim_end());
                end = width(&names);
            } else {
                names += &format!("  {name}  ");
            }
        }
        let room = w.saturating_sub(1);
        let view = slice(&names, end.saturating_sub(room), room);
        format!(" {view}")
    }
    fn status(&self, id: &str) -> String {
        let cfg = &self.s["stages"][id]["config"];
        let error = &self.s["lastError"];
        let meta = output(&self.s, id);
        if error["stageId"] == id {
            return if error["cancelled"] == true {
                "stale"
            } else {
                "ERROR"
            }
            .into();
        }
        if self.running_stage() == Some(id) {
            return "running".into();
        }
        if meta["legacy"] == true {
            return "indexing".into();
        }
        if !meta.is_null() {
            let n = data::len(meta);
            let units = if data::is_text(meta) { "L" } else { "" };
            let label = if cfg["enabled"] == false {
                "disabled"
            } else if cache::retain(&self.s["cacheConfig"], &json!(id)) {
                "cached"
            } else {
                "ready"
            };
            let warning = if meta["warning"].is_string() {
                " !"
            } else {
                ""
            };
            return format!("{n}{units} {label}{warning}");
        }
        if error.is_object() {
            let ids = path(&self.s);
            if let Some(i) = ids.iter().position(|k| k == &error["stageId"]) {
                if ids[i + 1..].iter().any(|k| k == id) {
                    return "blocked".into();
                }
            }
        }
        "stale".into()
    }
    fn pipeline(&self, w: usize, h: usize) -> Vec<String> {
        let ids = path(&self.s);
        let i = self.position();
        let mut lines = vec![bar(
            if self.inspecting() {
                " Pipeline"
            } else {
                " ▸ Pipeline"
            },
            &format!(" {}/{} ", (i + 1).min(ids.len()), ids.len()),
            w,
        )];
        lines.push("─".repeat(w));
        if ids.is_empty() {
            lines.push(" (empty pipeline)".into());
            lines.push(" a  Add a stage".into());
            lines.push(" i  Choose input".into());
            return lines;
        }
        let available = (h.saturating_sub(2) / 2).max(1);
        let start = window(i, ids.len(), available);
        for (pos, key) in ids.iter().enumerate().skip(start).take(available) {
            let id = text(key);
            let config = &self.s["stages"][id]["config"];
            let pin = if list(&self.s["cacheConfig"]["pinnedStageIds"]).contains(key) {
                "*"
            } else {
                ""
            };
            let label = format!(
                " {}{} {}{pin}",
                pointer(pos == i),
                pos + 1,
                stage_label(config)
            );
            lines.push(bar(&label, &format!(" {} ", self.status(id)), w));
            let args = command_text(&command::arguments(config));
            lines.push(if args.is_empty() {
                String::new()
            } else {
                format!("    {args}")
            });
        }
        lines
    }

    fn inspector(&self, w: usize, h: usize) -> Vec<String> {
        let meta = self.meta();
        let id = self.current();
        let op = if id.is_empty() {
            "input".into()
        } else {
            stage_label(&self.s["stages"][id]["config"])
        };
        let status = self.status(id);
        let badge = if self.inspecting() { "▸ " } else { "" };
        let heading = format!(" {badge}Inspector · ");
        let description = if meta.is_null() || meta["legacy"] == true {
            status.clone()
        } else {
            format!(
                "{} · {}",
                if self.partial["stageId"] == id {
                    format!("first {}", count(meta))
                } else {
                    count(meta)
                },
                self.mode()
            )
        };
        let available = w.saturating_sub(width(&heading) + width(&description) + 3);
        let title = if available >= 3 {
            format!(
                "{heading}{} · {description}",
                pad(&op, available.min(width(&op)))
            )
        } else {
            format!("{heading}{description}")
        };
        let mut lines = vec![title, "─".repeat(w)];
        lines.extend(self.warning_lines());
        let error = &self.s["lastError"];
        if !self.page_error.is_empty() {
            lines.extend(wrap(&self.page_error, w));
        } else if let Some((diagnostic, available)) = self.error_lines() {
            let error_id = text(&error["stageId"]);
            let name = text(&self.s["stages"][error_id]["config"]["operationName"]);
            let number = path(&self.s)
                .iter()
                .position(|s| s == error_id)
                .map(|n| n + 1);
            let stage =
                number.map_or_else(|| "input".to_owned(), |n| format!("stage {n} · {name}"));
            let heading = if error["cancelled"] == true {
                "Cancelled"
            } else {
                "ERROR"
            };
            lines.push(format!(" {heading} at {stage}"));
            let last = diagnostic.len().saturating_sub(available);
            let start = self.line().min(last);
            lines.extend(
                diagnostic
                    .iter()
                    .skip(start)
                    .take(available)
                    .map(|s| format!(" {s}")),
            );
            let help = match number {
                _ if error["cancelled"] == true => "r  Retry   u  Undo".into(),
                None => "i  Choose input   r  Retry".into(),
                Some(n) if status == "blocked" => format!("Select stage {n} to edit the error"),
                _ => "e  Edit stage   r  Retry   u  Undo".into(),
            };
            lines.push(if last > 0 {
                format!(" ↑↓ {}/{} · {help}", start + available, diagnostic.len())
            } else {
                format!(" {help}")
            });
        } else if meta.is_null() || meta["legacy"] == true {
            lines.push(if self.worker.is_some() {
                " Running…   Esc cancels".into()
            } else if self.input().is_null() && id.is_empty() {
                " Open a file with i or add a reader with a.".into()
            } else {
                " No result · press r to run".into()
            });
        } else if self.count() == 0 {
            lines.push(if data::is_text(meta) {
                " No text output".into()
            } else {
                " No records".into()
            });
        } else {
            lines.extend(self.body(w, h.saturating_sub(lines.len())));
        }
        lines
    }

    fn table(&self, w: usize, h: usize) -> Vec<String> {
        let fields = list(&self.meta()["fieldNames"]);
        let start = self.viewport_start().max(self.page.start);
        if fields.is_empty() {
            return (start..start + h)
                .take_while(|i| self.page.get(*i).is_some())
                .map(|i| format!(" {}{:>3}  {{}}", pointer(i == self.row()), i + 1))
                .collect();
        }
        let sample = &self.page.rows[..self.page.rows.len().min(64)];
        let widths = inspect::widths(fields, sample);
        let digits = self.count().to_string().len().max(2);
        let area = w.saturating_sub(digits + 4);
        let highlight = self.field();
        let mut first = 0;
        if let Some(col) = self.s["inspector"]["highlightedColumn"]
            .as_u64()
            .filter(|_| highlight.is_some())
        {
            let mut used = 0;
            for i in (0..=col as usize).rev() {
                used += widths[i] + 3;
                if used > area && i != col as usize {
                    break;
                }
                first = i;
            }
        }
        let cells = |row: Option<&V>| {
            let mut value = String::new();
            for (i, k) in fields.iter().enumerate().skip(first) {
                let key = text(k);
                let marker = if highlight == Some(key) { "▸" } else { " " };
                let cell = if let Some(row) = row {
                    inspect::display(&row[key])
                } else {
                    key.into()
                };
                value += marker;
                value += &pad(&cell, widths[i]);
                value += "  ";
                if width(&value) > area + self.pan() {
                    break;
                }
            }
            slice(&value, self.pan(), area)
        };
        let mut lines = vec![format!("  {:>digits$} {}", "#", cells(None))];
        for i in start..start + h.saturating_sub(1) {
            let Some(row) = self.page.get(i) else {
                break;
            };
            lines.push(format!(
                " {}{:>digits$} {}",
                pointer(i == self.row()),
                i + 1,
                cells(Some(row))
            ));
        }
        lines
    }
    fn text_lines(&self, h: usize) -> Vec<String> {
        let mut result = Vec::new();
        if self.mode() == "schema" {
            let schema = list(&self.meta()["schema"]);
            let visible = schema
                .iter()
                .skip(self.viewport_start())
                .take(h.saturating_sub(1));
            let max = self.width.saturating_sub(self.left_width() + 25).max(17);
            let column = visible
                .clone()
                .map(|field| width(text(&field["name"])))
                .max()
                .unwrap_or_default()
                .clamp(17, max);
            result.push(format!("{} Filled  Types · Sample", pad("Field", column)));
            for field in visible {
                let name = text(&field["name"]);
                let types = list(&field["types"])
                    .iter()
                    .map(text)
                    .collect::<Vec<_>>()
                    .join("/");
                let samples = list(&field["sampleValues"])
                    .iter()
                    .map(text)
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut line = format!(
                    "{} {:>3}%    {types} · {samples}",
                    pad(name, column),
                    num(&field["populatedPct"])
                );
                // A long name must not displace the percentages. Leave its
                // full spelling available by panning the schema or pressing Enter.
                if width(name) > column {
                    line.push_str(" · ");
                    line.push_str(name);
                }
                result.push(line);
            }
            return result;
        }
        let bars = display::Bars::cached(self.meta()).or_else(|| {
            // A session created before width metadata can still display its
            // original chart without executing any commands on resume.
            (self.mode() == "text"
                && command::bar_chart(&self.s["stages"][self.current()]["config"]))
            .then(|| display::Bars::from_rows(self.page.start, &self.page.rows))
        });
        let start = self.viewport_start().max(self.page.start);
        for i in start..start.saturating_add(h) {
            let Some(row) = self.page.get(i) else {
                break;
            };
            if self.mode() == "prettyprint" {
                let value = serde_json::to_string_pretty(row).unwrap_or_default();
                let start = if i == self.row() { self.line() } else { 0 };
                result.extend(
                    value
                        .lines()
                        .skip(start)
                        .take(h - result.len())
                        .map(str::to_owned),
                );
            } else if self.mode() == "json" {
                result.push(row.to_string())
            } else if let Some(layout) = bars {
                result.push(layout.line(i, text(row)))
            } else {
                result.push(text(row).to_owned())
            }
            if result.len() >= h {
                break;
            }
        }
        result
    }
    fn body(&self, w: usize, h: usize) -> Vec<String> {
        if self.mode() == "table" {
            return self.table(w, h);
        }
        let start = self.viewport_start().max(self.page.start);
        let cursor = self.row().saturating_sub(start) + usize::from(self.mode() == "schema");
        self.text_lines(h)
            .iter()
            .enumerate()
            .map(|(i, s)| {
                format!(
                    "{}{}",
                    pointer(self.inspecting() && i == cursor),
                    slice(&clean(s), self.pan(), w.saturating_sub(1))
                )
            })
            .collect()
    }
    fn max_pan(&self) -> usize {
        let w = self.width.saturating_sub(self.left_width() + 1);
        if self.mode() == "table" {
            if self.field().is_some() {
                return 0;
            }
            let widest: usize = inspect::widths(
                list(&self.meta()["fieldNames"]),
                &self.page.rows[..self.page.rows.len().min(64)],
            )
            .into_iter()
            .map(|v| v + 3)
            .sum();
            let digits = self.count().to_string().len().max(2);
            return widest.saturating_sub(w.saturating_sub(digits + 4) + 2);
        }
        let tab = usize::from(self.s["forks"].as_object().is_some_and(|f| f.len() > 1));
        self.text_lines(self.height.saturating_sub(5 + tab))
            .iter()
            .map(|line| width(&clean(line)))
            .max()
            .unwrap_or_default()
            .saturating_sub(w.saturating_sub(1))
    }

    fn main_rows(&self, w: usize, h: usize) -> Vec<String> {
        let mut lines = vec![self.title(w)];
        let forks = self.s["forks"].as_object().unwrap().len();
        if forks > 1 {
            lines.push(self.branches(w));
        }
        let height = h.saturating_sub(lines.len() + 2);
        let left = self.left_width();
        let pipeline = self.pipeline(left, height);
        let body = self.inspector(w - left - 1, height);
        for i in 0..height {
            let l = pipeline.get(i).map_or("", String::as_str);
            let r = body.get(i).map_or("", String::as_str);
            lines.push(format!(
                "{}{}{}",
                pad(l, left),
                if i == 1 { "┼" } else { "│" },
                r
            ));
        }
        let status = if let Some(field) = self.field() {
            format!(" Column {field} · g grep  s sort  c collate  F spotlight  Esc clear")
        } else {
            let m = self.meta();
            // Let the live status show progress and completion. A fixed
            // notification would cover it until the next keystroke.
            let details = if let Some(notice) = self.input_notice {
                notice.to_owned()
            } else if self.inspecting() && !m.is_null() {
                let n = self.count();
                format!(
                    "{} {}/{}   x+{}",
                    if self.mode() == "schema" {
                        "field"
                    } else if self.mode() == "text" {
                        "line"
                    } else {
                        "row"
                    },
                    (self.row() + 1).min(n),
                    n,
                    self.pan()
                )
            } else if self.current().is_empty() {
                "input".into()
            } else {
                let cfg = &self.s["stages"][self.current()]["config"];
                format!(
                    "{} {}",
                    command::name(cfg),
                    command_text(&command::arguments(cfg))
                )
            };
            let suffix = if let Some(id) = self.running_stage() {
                let name = text(&self.s["stages"][id]["config"]["operationName"]);
                let progress = if self.progress.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", self.progress)
                };
                let name = if name.is_empty() { "input" } else { name };
                let full = format!("  running {name}{progress}  ");
                if width(&full) <= w {
                    full
                } else if !progress.is_empty() {
                    format!("  running{progress}")
                } else {
                    format!(
                        "  running {}  ",
                        name.rsplit(['/', '\\']).next().unwrap_or(name)
                    )
                }
            } else if self.deferred {
                "  Command paused · press r to run  ".into()
            } else if !m.is_null() {
                let first = num(&output(&self.s, &path_first(&self.s))["recordCount"]);
                let n = num(&m["recordCount"]);
                let ratio = if first > 0 && n != first && !data::is_text(m) {
                    let percent = 100.0 * n as f64 / first as f64;
                    let value = if n > 0 && percent < 1.0 {
                        "<1".into()
                    } else if n < first && percent >= 99.5 {
                        ">99".into()
                    } else {
                        percent.round().to_string()
                    };
                    format!("{n}/{first} ({value}%) · ")
                } else {
                    String::new()
                };
                let status = self.status(self.current());
                let age = if status.ends_with(" cached") {
                    format!(" {}", super::super::elapsed(&m["computedAt"]))
                } else {
                    String::new()
                };
                let ms = m["computeTimeMs"].as_f64().unwrap_or_default();
                let duration = if ms >= 1000. {
                    format!("{:.1} s", ms / 1000.)
                } else {
                    format!("{ms:.0} ms")
                };
                format!("  {ratio}{status}{age} · {duration}  ")
            } else {
                String::new()
            };
            bar(&format!(" {details}"), &suffix, w)
        };
        lines.push(status);
        lines
    }

    pub(super) fn doc_lines(&self) -> Vec<String> {
        let doc = if self.modal == Add {
            self.choices().get(self.selected).copied()
        } else {
            search::catalog().iter().find(|d| d.name == self.form.op)
        };
        let w = self
            .width
            .saturating_sub(if self.modal == Add { 26 } else { 4 });
        match doc {
            Some(d) => d.help.iter().flat_map(|line| wrap(line, w)).collect(),
            None if self.form.op == "explorer" && self.modal == Edit =>
                wrap("--match-json KEY JSON compares a literal field name with a JSON value. Quote arrays, objects and strings as one argument. --match-missing KEY matches records without this field.", w),
            None if self.modal == Edit && !self.form.op.starts_with('!') =>
                wrap("Unknown operation. Ctrl+O chooses an operation. Use !program for an external command.", w),
            None => wrap("External program. Pass arguments as words, with quotes for whitespace. No shell expansion. Ctrl+E explicitly runs a sample.",w),
        }
    }
    pub(super) fn export_notice_rows(&self) -> Vec<String> {
        self.export_notice().map_or_else(Vec::new, |message| {
            wrap(message, self.width.saturating_sub(1))
                .into_iter()
                .map(|s| format!(" {s}"))
                .collect()
        })
    }
    fn field_line(&self, label: &str, w: usize) -> String {
        let form = &self.form;
        let mode = if form.vim["mode"] == "normal" {
            "normal"
        } else {
            "insert"
        };
        let prompt = format!(" {label} [{mode}] ");
        let room = w.saturating_sub(width(&prompt) + 1);
        let cursor = num(&form.vim["cursorOffset"]);
        let before = command_text(&form.query.chars().take(cursor).collect::<String>());
        let after = command_text(&form.query.chars().skip(cursor).collect::<String>());
        let marker = if form.tab == 0 { "▏" } else { "" };
        let contents = format!("{before}{marker}{after}");
        let start = if width(&contents) <= room {
            0
        } else {
            (width(&before) + 3).saturating_sub(room)
        };
        let left = if start > 0 { "…" } else { "" };
        let room = room.saturating_sub(width(left));
        let right = if width(&contents) > start + room {
            "…"
        } else {
            ""
        };
        let visible = slice(&contents, start, room.saturating_sub(width(right)));
        format!("{prompt}{left}{visible}{right}")
    }

    fn samples(&self, w: usize, h: usize) -> Vec<String> {
        let mut lines = vec![];
        let current = &self.form;
        let Some(sample) = &current.sample else {
            return vec![" Sampling input…".into()];
        };
        let rows = |rows: &[V], label: &str, tab: usize, w: usize| {
            let mut heading = format!(" {} {label}", pointer(current.tab == tab));
            let note = tab == 1 && !sample.input_note.is_empty();
            // Only a sample which actually ran can produce zero results.
            if !rows.is_empty() || (!note && sample.message.is_empty()) {
                heading.push_str(&format!(
                    " · {} row{}",
                    rows.len(),
                    if rows.len() == 1 { "" } else { "s" }
                ));
            }
            let mut result = vec![heading];
            if tab == 2 {
                if let Some(warning) = &sample.warning {
                    result.extend(warning_lines(warning, w));
                }
            }
            if note {
                result.push(format!("   {}", sample.input_note));
            }
            let visible = h.saturating_sub(result.len());
            let start = if current.tab == tab {
                window(current.row, rows.len(), visible)
            } else {
                0
            };
            for (i, v) in rows.iter().enumerate().skip(start).take(visible) {
                let value = match (tab, sample.bars) {
                    (2, Some(layout)) => layout.line(i, text(v)),
                    _ => join(v),
                };
                result.push(pad(
                    &format!(
                        " {} {}",
                        pointer(current.tab == tab && i == current.row),
                        value
                    ),
                    w,
                ));
            }
            result
        };
        if self.modal == Add {
            let mut input = rows(&sample.input, "Input sample", 1, w);
            if !sample.message.is_empty() {
                input.extend(wrap(&sample.message, w.saturating_sub(1)));
            }
            return input;
        }
        let left = w / 2;
        let input = rows(&sample.input, "Input", 1, left);
        let mut output = rows(&sample.output, "Output preview", 2, w - left - 1);
        if !sample.message.is_empty() {
            output.extend(
                wrap(&sample.message, w.saturating_sub(left + 3))
                    .iter()
                    .map(|s| format!(" {s}")),
            );
            if current.waiting_for.is_some() && !self.progress.is_empty() {
                output.push(format!(" {}", self.progress));
            }
        }
        for i in 0..h {
            lines.push(format!(
                "{}│{}",
                pad(input.get(i).map_or("", String::as_str), left),
                output.get(i).map_or("", String::as_str)
            ));
        }
        lines
    }
    fn form_lines(&self, w: usize, h: usize) -> Vec<String> {
        let mut lines = vec![self.title(w)];
        let edit = self.modal == Edit;
        let title = match self.modal {
            Add => format!(
                "{} · position {}",
                match self.form.place {
                    Place::Before => "Insert Stage before",
                    Place::Replace => "Change operation",
                    _ => "Add Stage after",
                },
                self.stage_number()
            ),
            Edit => format!(
                "Edit: {} · stage {}    Ctrl+O change operation",
                self.form.op,
                self.stage_number()
            ),
            Name => "Save session · name".into(),
            CopyName => "Save session as a new copy".into(),
            Fork => "Name a new fork at this stage".into(),
            _ => "Open file · path".into(),
        };
        lines.push(format!(" {title}"));
        lines.push("─".repeat(w));
        let label = match self.modal {
            Add => "Search",
            Edit => "Args",
            FilePath => "Path",
            _ => "Name",
        };
        lines.push(self.field_line(label, w));
        if !matches!(self.modal, Add | Edit) {
            return lines;
        }
        let samples = (h / 3).max(3);
        let docs = h.saturating_sub(lines.len() + samples + 3);
        let help = self.doc_lines();
        let choices = self.choices();
        let start = window(self.selected, choices.len(), docs);
        for i in 0..docs {
            let description = help.get(self.form.doc + i).map_or("", String::as_str);
            if edit {
                lines.push(format!("  {description}"));
            } else {
                let label = if let Some(op) = choices.get(i + start) {
                    let kind = match op.group.as_str() {
                        "input" => "in",
                        "output" => "out",
                        _ => "op",
                    };
                    format!(
                        " {} {:<3} {}",
                        pointer(self.selected == i + start),
                        kind,
                        op.name
                    )
                } else if i == 0
                    && self
                        .form
                        .query
                        .strip_prefix("recs ")
                        .is_none_or(|q| q.trim_start().starts_with('!'))
                {
                    " External program".into()
                } else if i == 0 {
                    " No match · !program".into()
                } else {
                    String::new()
                };
                lines.push(format!("{}│ {description}", pad(&label, 23)));
            }
        }
        let label = format!(
            " docs {}–{} / {}  PgUp/PgDn ",
            (self.form.doc + 1).min(help.len()),
            (self.form.doc + docs).min(help.len()),
            help.len()
        );
        lines.push(format!(
            "{}{label}",
            "─".repeat(w.saturating_sub(width(&label)))
        ));
        lines.extend(self.samples(w, samples));
        lines
    }

    fn modal_lines(&mut self, w: usize, h: usize) -> Vec<String> {
        let mut lines = vec![self.title(w)];
        let mut options = vec![];
        let selected = self.selected;
        if self.form.zoom.is_some() || self.modal == Detail {
            let n = if self.form.zoom.is_some() {
                self.form_rows().len()
            } else {
                data::len(self.meta())
            };
            let i = self.form.zoom.unwrap_or(self.row());
            if let Some(line) = self.detail_item().and_then(V::as_str) {
                lines.push(format!(
                    " Line #{} of {n}     ↑/↓ previous/next    y copy",
                    i + 1
                ));
                lines.push("─".repeat(w));
                options.push(clean(line));
            } else {
                lines.push(format!(
                    " Record #{} of {n}     ←/→ previous/next    Space fold   y copy",
                    i + 1
                ));
                lines.push("─".repeat(w));
                for t in self.tree() {
                    let container = t["isContainer"] == true;
                    let fold = if self.collapsed.contains(text(&t["path"])) {
                        "▸"
                    } else {
                        "▾"
                    };
                    let marker = if container { fold } else { " " };
                    let value = if container {
                        format!("({})", t["childCount"])
                    } else {
                        t["value"].to_string()
                    };
                    options.push(format!(
                        "{}{marker} {}  {value}",
                        "  ".repeat(num(&t["depth"])),
                        text(&t["label"])
                    ));
                }
            }
        } else if self.text_form() {
            return self.form_lines(w, h);
        } else {
            match self.modal {
                Welcome | Resume => {
                    if self.modal == Welcome {
                        lines.push(" Welcome to recs explorer".into());
                        lines.push(" [o] Open file    [n] New empty pipeline    [q] Quit".into());
                        lines.push(String::new());
                        lines.push(if self.sessions.is_empty() {
                            " No recent sessions".into()
                        } else {
                            " Recent sessions".into()
                        });
                    } else {
                        lines.push(" Resume a saved session for this file or start fresh".into());
                    }
                    for m in &self.sessions {
                        let path = Path::new(text(&m["inputPaths"][0]))
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("no file");
                        let label = m["name"].as_str().unwrap_or(text(&m["sessionId"]));
                        options.push(format!(
                            "{}  {}  {}  {}",
                            pad(label, width(label).max(17)),
                            pad(path, width(path).max(16)),
                            pad(&age(m), 10),
                            text(&m["pipelineSummary"])
                        ));
                    }
                    if self.modal == Resume {
                        options.push("Start fresh (new pipeline)".into());
                    }
                }
                Help => {
                    lines.push(
                        " Keyboard Help                       j/k scroll    Esc, ? or q close"
                            .into(),
                    );
                    lines.push("─".repeat(w));
                    lines.extend(
                        HELP.iter()
                            .skip(selected)
                            .take(h.saturating_sub(5))
                            .map(|(k, v)| format!("  {}  {v}", pad(k, 17))),
                    );
                }
                Forks | Inputs => {
                    let forks = self.modal == Forks;
                    let (map, key, title) = if forks {
                        ("forks", "activeForkId", "Forks · n new  d delete")
                    } else {
                        ("inputs", "activeInputId", "Inputs · a add file  d remove")
                    };
                    lines.push(format!(" {title}"));
                    for (id, v) in self.s[map].as_object().unwrap() {
                        let mark = if self.s[key] == *id { "*" } else { " " };
                        let label = if forks {
                            let count = list(&v["stageIds"]).len();
                            format!(
                                "{}   {count} stage{}",
                                text(&v["name"]),
                                if count == 1 { "" } else { "s" }
                            )
                        } else {
                            format!("{}   {}", text(&v["label"]), text(&v["source"]["path"]))
                        };
                        options.push(format!("{mark} {label}"));
                    }
                    if options.is_empty() {
                        lines.push(" No input. Press a to open a file.".into());
                    }
                }
                Large => {
                    let path = self.large_path();
                    let size = fs::metadata(path).map(|m| m.len()).unwrap_or_default();
                    let path = clean(path);
                    let limit = width(&path).saturating_sub(w - 4);
                    self.modal_pan = self.modal_pan.min(limit);
                    let tier = if size >= 1024 * 1024 * 1024 {
                        "warning"
                    } else {
                        "notice"
                    };
                    lines.push(format!(
                        " Large file {tier} · {:.1} MiB",
                        size as f64 / 1048576.0
                    ));
                    lines.push(format!(
                        " {}{}{}",
                        if self.modal_pan > 0 { "…" } else { "" },
                        slice(&path, self.modal_pan, w - 4),
                        if self.modal_pan < limit { "…" } else { "" },
                    ));
                    if h >= 12 {
                        lines.push(self.estimated_rows.map_or_else(
                            || " Could not estimate rows from the first 128 KiB.".into(),
                            |rows| {
                                format!(" About {rows} rows from a sample of the first 128 KiB.")
                            },
                        ));
                        lines.push(" Each stage may need this much disk space.".into());
                        lines.push(
                            " Results are paged. Working files are used even with caching off."
                                .into(),
                        );
                    }
                    lines.push("─".repeat(w));
                    options.extend(
                        [
                            "Cache all · keep all stage output",
                            "Cache selectively · p pins a stage",
                            "No caching · discard working files on exit",
                        ]
                        .map(String::from),
                    );
                }
                Save => {
                    lines.push(format!(" Save session · {}", text(&self.s["sessionName"])));
                    options.extend(["Rename session", "Save as new session"].map(String::from));
                }
                Delete => {
                    let op = command::name(&self.s["stages"][self.current()]["config"]);
                    lines.push(format!(" Delete stage {} ({op})?", self.position() + 1));
                }
                DeleteFork => {
                    let id = self.item("forks").unwrap_or_default();
                    lines.push(format!(
                        " Delete fork {}?",
                        text(&self.s["forks"][id]["name"])
                    ));
                }
                Export => {
                    lines.push(" Export pipeline".into());
                    lines.extend(self.export_notice_rows());
                    for (i, choice) in [
                        "Copy pipe script",
                        "Copy chain command",
                        "Save pipe script to file",
                    ]
                    .iter()
                    .enumerate()
                    {
                        lines.push(format!(" {} {choice}", pointer(selected == i)));
                    }
                    lines.push("─".repeat(w));
                    match command::export(&self.s, if selected == 1 { "chain" } else { "script" }) {
                        Ok(script) => {
                            let widest = script
                                .lines()
                                .map(|s| width(&clean(s)))
                                .max()
                                .unwrap_or_default();
                            self.modal_pan = self.modal_pan.min(widest.saturating_sub(w - 1));
                            let available = h.saturating_sub(lines.len() + 2).max(1);
                            let start = self
                                .export_top
                                .min(script.lines().count().saturating_sub(available));
                            for line in script.lines().skip(start).take(available) {
                                let line = clean(line);
                                let clipped = slice(&line, self.modal_pan, w);
                                lines.push(format!(" {}", pad(&clipped, w - 1)));
                            }
                        }
                        Err(e) => lines.push(format!(" {e}")),
                    }
                }
                Spotlight => {
                    let stats = &self.spotlight;
                    let heading = format!(
                        " Field Spotlight · {}",
                        self.spotlight_field().unwrap_or_default()
                    );
                    if !stats["items"].is_array() {
                        lines.push(heading);
                        let progress = stats["scanned"]
                            .as_u64()
                            .map(|n| format!(" {n} records scanned"))
                            .unwrap_or_default();
                        lines.push(format!(" Computing frequencies…{progress}"));
                        return lines;
                    }
                    let items = list(&stats["items"]);
                    let total = num(&stats["total"]);
                    let counts = format!(
                        "{total} record{} · {} unique",
                        if total == 1 { "" } else { "s" },
                        items.len()
                    );
                    if width(&heading) + 3 + width(&counts) <= w {
                        lines.push(format!("{heading}   {counts}"));
                    } else {
                        let mut title = screen::notice(&heading, w);
                        let allowed = h.saturating_sub(9).clamp(1, 4);
                        if title.len() > allowed {
                            title.truncate(allowed);
                            title[allowed - 1] =
                                format!("{}…", slice(&title[allowed - 1], 0, w - 1));
                        }
                        lines.extend(title);
                        lines.push(format!(" {counts}"));
                    }
                    if num(&stats["nulls"]) + num(&stats["missing"]) > 0 {
                        lines.push(format!(
                            " {} null · {} missing",
                            stats["nulls"], stats["missing"]
                        ));
                    }
                    let numbers = &stats["numeric"];
                    if !numbers.is_null() {
                        let mut row = String::new();
                        for item in [
                            format!("Min {}", numbers["min"]),
                            format!("Mean {}", text(&numbers["mean"])),
                            format!("Median {}", text(&numbers["median"])),
                            format!("Max {}", numbers["max"]),
                        ] {
                            if !row.is_empty() && width(&row) + width(&item) + 4 > w {
                                lines.push(std::mem::take(&mut row));
                            }
                            row.push_str(if row.is_empty() { " " } else { "    " });
                            row.push_str(&item);
                        }
                        lines.push(row);
                    }
                    let label = |item: &V| {
                        if item[2] == true {
                            "<missing>".to_owned()
                        } else {
                            item[0].to_string()
                        }
                    };
                    let available = h.saturating_sub(lines.len() + 3);
                    let start = window(selected, items.len(), available);
                    let val_width = (w / 2).max(12);
                    if self.modal_pan > 0 {
                        let widest = items
                            .iter()
                            .skip(start)
                            .take(available)
                            .map(|p| width(&label(p)))
                            .max()
                            .unwrap_or_default();
                        self.modal_pan = self.modal_pan.min(widest.saturating_sub(val_width));
                    }
                    lines.push(format!("    {}  Count        %", pad("Value", val_width)));
                    for (i, pair) in items.iter().enumerate().skip(start).take(available) {
                        let value = label(pair);
                        let n = num(&pair[1]);
                        let pct = 100.0 * n as f64 / total.max(1) as f64;
                        let bar = "█".repeat(
                            (pct * w.saturating_sub(val_width + 24) as f64 / 100.).round() as usize,
                        );
                        lines.push(format!(
                            " {}  {}  {n:>5}   {pct:>5.1}%  {bar}",
                            pointer(selected == i),
                            pad(&slice(&value, self.modal_pan, val_width), val_width)
                        ));
                    }
                }
                _ => {}
            }
        }
        let available = h.saturating_sub(lines.len() + 2);
        let start = window(selected, options.len(), available);
        if self.modal != Large && self.modal_pan > 0 && !options.is_empty() {
            let widest = options
                .iter()
                .skip(start)
                .take(available)
                .map(|o| width(&clean(o)))
                .max()
                .unwrap_or_default();
            self.modal_pan = self.modal_pan.min(widest.saturating_sub(w - 4));
        }
        let pan = if self.modal == Large {
            0
        } else {
            self.modal_pan
        };
        for (i, item) in options.iter().enumerate().skip(start).take(available) {
            lines.push(format!(
                " {} {}",
                pointer(i == selected),
                slice(&clean(item), pan, w - 4)
            ));
        }
        lines
    }

    fn footer(&self) -> &'static str {
        if self.form.zoom.is_some() || self.modal == Detail {
            if self.detail_item().is_some_and(V::is_string) {
                return " j/k or h/l line   [ ] pan   y copy   q/Esc back";
            }
            return " j/k field   h/l record   [ ] pan   Space fold   y copy   q/Esc back";
        }
        match self.modal {
            Main if self.inspecting() && self.mode() == "schema" => {
                " j/k field   [ ] pan   Enter or F spotlight   t table   Esc back   ? help"
            }
            Main if self.inspecting() => {
                " j/k scroll  h/l column or pan  [ ] pan  t view  Enter detail  Esc back  ? help"
            }
            Main => {
                " a add  A before  e edit  d del  Tab inspect  u undo  X export  ? help  q quit"
            }
            Welcome => " ↑/↓ choose   Enter resume   o open file   n new   q quit",
            Resume => " ↑/↓ choose   Enter resume   n or Esc start fresh",
            Add | Edit if self.form.tab > 0 => {
                " j/k row   Enter detail   Ctrl+D/U docs   Tab switch   Esc edit"
            }
            Add => " ↑/↓ select   Enter edit   Tab input sample   Esc twice cancel",
            Edit => " Enter apply   | next stage   Tab preview   Esc normal   Esc twice cancel",
            Delete | DeleteFork => " y or Enter confirm   n or Esc cancel",
            Spotlight => " j/k value   Enter filter   s sort   c collate   Esc back",
            Help => " j/k scroll   PgUp/PgDn page   Esc, ? or q close",
            Name | CopyName | Fork | FilePath => " Enter confirm   Esc normal   Esc twice cancel",
            Export => " j/k choose   [ ] pan   PgUp/PgDn scroll   Enter export   Esc cancel",
            Large => " ↑/↓ cache policy   [ ] pan path   Enter confirm   Esc cancel",
            _ => " ↑/↓ choose   Enter confirm   Esc back",
        }
    }
    pub(super) fn rows(&mut self, w: usize, h: usize) -> Vec<String> {
        if self.modal == Main && self.pan() > 0 {
            let limit = self.max_pan();
            if self.pan() > limit {
                self.s["inspector"]["horizontalOffset"] = limit.into();
                self.dirty = true;
            }
        }
        let mut lines = if self.modal == Main {
            self.main_rows(w, h)
        } else {
            self.modal_lines(w, h)
        };
        lines.resize(h - 1, String::new());
        if self.modal == Main && !self.navigation.is_empty() && !self.progress.is_empty() {
            lines[h - 2] = format!(
                " Waiting for output · {} · Esc cancels navigation",
                self.progress
            );
        } else if !self.message.is_empty() {
            let mut message = screen::notice(&self.message, w - 1);
            // Leave the heading and first rows visible even for an
            // exceptionally long diagnostic. Preserve both ends.
            let available = h.saturating_sub(6).max(3);
            if message.len() > available {
                message.splice(1..message.len() - available + 2, ["…".into()]);
            }
            let start = lines.len() - message.len();
            for (line, text) in lines[start..].iter_mut().zip(message) {
                *line = format!(" {text}");
            }
        }
        lines.push(self.footer().into());
        lines
    }
}
