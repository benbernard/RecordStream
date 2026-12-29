//! Jobs own their subprocesses, temporary files and result channel. Replacing
//! a job drops the entire channel, so a late result cannot enter a newer plan.
use super::{command, data, display, model::*, session};
use serde_json::{json, Value as V};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};
use tempfile::{NamedTempFile, TempPath};

// Report a missing interpreter only after the CLI has failed. An ordinary
// collate needs no interpreter even when argv includes its default language.
// Check paths without running another program or printing local path values.
fn available(program: &Path) -> bool {
    let exists = |p: &Path| {
        p.is_file()
            || (cfg!(windows) && p.extension().is_none() && p.with_extension("exe").is_file())
    };
    if program.components().count() > 1 {
        return exists(program);
    }
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| exists(&dir.join(program))))
}

fn missing_runtime(args: &[String]) -> Option<&'static str> {
    let mut it = args.iter().map(String::as_str);
    while let Some(arg) = it.next() {
        let lang = match arg {
            "--lang" | "-l" => it.next()?,
            _ => {
                let Some(lang) = arg.strip_prefix("--lang=") else {
                    continue;
                };
                lang
            }
        };
        let (key, default, hint) = match lang.to_ascii_lowercase().as_str() {
            "javascript" | "js" | "typescript" | "ts" => (
                "RECS_SNIPPET_NODE",
                "node",
                "JavaScript snippets need Node. Add node to PATH or set RECS_SNIPPET_NODE.",
            ),
            "python" | "py" => (
                "RECS_SNIPPET_PYTHON3",
                "python3",
                "Python snippets need python3. Add python3 to PATH or set RECS_SNIPPET_PYTHON3.",
            ),
            _ => continue,
        };
        let program = std::env::var_os(key).unwrap_or_else(|| default.into());
        if !available(Path::new(&program)) {
            return Some(hint);
        }
    }
    None
}

pub struct Artifact {
    pub meta: V,
    pub temp: Option<TempPath>,
}

impl Artifact {
    pub fn commit(self) -> io::Result<V> {
        if let Some(file) = self.temp {
            file.keep().map_err(|e| e.error)?;
        }
        Ok(self.meta)
    }
}

#[derive(Default)]
pub struct Preview {
    pub input: Vec<V>,
    pub input_note: String,
    pub output: Vec<V>,
    pub bars: Option<display::Bars>,
    pub warning: Option<String>,
    pub message: String,
}

pub enum Event {
    Sample(V),
    Progress(String),
    Ready(Artifact),
    Error(String, String),
    Preview(Preview),
    Spotlight(V),
}

pub struct Job {
    cancel: Arc<AtomicBool>,
    pub rx: mpsc::Receiver<Event>,
    thread: Option<thread::JoinHandle<()>>,
}
struct Worker {
    cancel: Arc<AtomicBool>,
    tx: mpsc::Sender<Event>,
}

#[derive(PartialEq, Eq)]
enum RunMode {
    File,
    Pipe,
    Preview,
    PreviewFile,
    #[cfg(test)]
    Replay(PathBuf),
}

#[derive(Default)]
struct Execution {
    warning: Option<String>,
    inputs: Vec<(String, V)>,
}

/// Exercise the same batched snippet runner in the upstream model tests.
/// Their current executable is the Rust test harness, so pass the CLI path.
#[cfg(test)]
pub(super) fn replay_snippet(exe: PathBuf, cfg: &V, input: &[u8]) -> io::Result<Vec<u8>> {
    let mut source = NamedTempFile::new()?;
    source.write_all(input)?;
    let output = NamedTempFile::new()?;
    let (tx, _rx) = mpsc::channel();
    let worker = Worker {
        tx,
        cancel: Arc::default(),
    };
    worker.run(cfg, Some(source.path()), &output, RunMode::Replay(exe))?;
    std::fs::read(output.path())
}

impl Job {
    fn start(run: impl FnOnce(&Worker) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            cancel: cancel.clone(),
            tx,
        };
        let thread = thread::spawn(move || run(&worker));
        Self {
            rx,
            cancel,
            thread: Some(thread),
        }
    }
    pub fn finish(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        // Reap a cancelled command even on Esc followed immediately by quit.
        // Workers never wait for a response from the UI thread.
        self.finish();
    }
}

impl Worker {
    fn check(&self) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "Cancelled"));
        }
        Ok(())
    }
    fn send(&self, event: Event) -> io::Result<()> {
        self.check()?;
        self.tx
            .send(event)
            .map_err(|_| io::Error::new(io::ErrorKind::Interrupted, "Cancelled"))
    }

    // Both streams go to private files. An operation which writes a lot to
    // stderr cannot deadlock on a pipe, corrupt the screen or eat UI input.
    fn run(
        &self,
        cfg: &V,
        source: Option<&Path>,
        file: &NamedTempFile,
        mode: RunMode,
    ) -> io::Result<Execution> {
        command::valid(cfg)?;
        self.check()?;
        let files = command::file_operands(cfg)?;
        if source.is_none()
            && !command::independent(cfg)
            && !command::is_reader(cfg)
            && cfg["external"] != true
            && files.reads_stream()
        {
            return Err(io::Error::other(
                "No input. Press i to open a file or add an input stage.",
            ));
        }
        let mut execution = Execution::default();
        // A missing file must not turn a partial stream into a cached total.
        // Check here, not on session load, so offline results remain usable.
        for path in files.paths() {
            match std::fs::metadata(path) {
                Ok(meta) if meta.is_file() => {
                    execution
                        .inputs
                        .push((path.clone(), data::stamp(Path::new(path))?));
                }
                Ok(meta) if !meta.is_dir() => {}
                Ok(_) => return Err(command::invalid(format!("Cannot open {path}: directory"))),
                Err(e) => return Err(command::invalid(format!("Cannot open {path}: {e}"))),
            }
        }
        let args = command::render::invocation(cfg, false);
        let mut cmd = if cfg["external"] == true {
            let mut cmd = Command::new(&args[0]);
            cmd.args(&args[1..]);
            cmd
        } else {
            // A package upgrade can unlink the running executable. Linux
            // still provides the exact image via procfs for a child exec.
            let exe = match &mode {
                #[cfg(test)]
                RunMode::Replay(exe) => exe.clone(),
                _ if cfg!(target_os = "linux") && Path::new("/proc/self/exe").is_file() => {
                    PathBuf::from("/proc/self/exe")
                }
                _ => std::env::current_exe()?,
            };
            let mut cmd = Command::new(exe);
            cmd.args(&args);
            cmd
        };
        let err = tempfile::tempfile()?;
        let mut reading = None;
        if let Some(path) = source.filter(|_| !command::independent(cfg)) {
            // A cached stage represents a pipe. Exposing its temporary
            // path to --filename-key would change the records on export.
            if matches!(mode, RunMode::File | RunMode::PreviewFile) && command::file_argument(cfg) {
                if cfg["operationName"] == "fromxml" {
                    cmd.arg(format!("file:{}", path.display()));
                } else {
                    cmd.arg(path);
                }
                cmd.stdin(Stdio::null());
            } else {
                let input = File::open(path)?;
                // A duplicate file handle shares the child's read offset.
                // Observe it without reading data or sitting in the pipe.
                if matches!(mode, RunMode::File | RunMode::Pipe) {
                    if let Ok(meta) = input.metadata() {
                        if meta.is_file() && meta.len() > PREVIEW_BYTES {
                            reading = input.try_clone().ok().map(|file| (file, meta.len()));
                        }
                    }
                }
                cmd.stdin(input);
            }
        } else {
            cmd.stdin(Stdio::null());
        }
        cmd.stdout(file.reopen()?).stderr(err.try_clone()?);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            // A hard kill bypasses Job::drop. Ask Linux to terminate the
            // child if its spawning thread disappears, including the race
            // between fork and installing the parent-death signal.
            let parent = std::process::id() as libc::pid_t;
            // SAFETY: only raw Linux syscalls and allocation-free errno
            // handling are used between fork and exec.
            unsafe {
                cmd.pre_exec(move || {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    if libc::getppid() != parent {
                        return Err(io::Error::from_raw_os_error(libc::EINTR));
                    }
                    Ok(())
                });
            }
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| io::Error::other(format!("{}: {e}", command::name(cfg))))?;
        let started = Instant::now();
        let mut reported = started;
        let mut last_percent = 0;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            let timed_out = matches!(mode, RunMode::Preview | RunMode::PreviewFile)
                && started.elapsed() > Duration::from_secs(3);
            if timed_out || self.check().is_err() {
                #[cfg(unix)]
                // SAFETY: this unreaped child was put in its own process group
                // at spawn, so the negative PID addresses only that group.
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::Error::other(if timed_out {
                    "Preview timed out"
                } else {
                    "Cancelled"
                }));
            }
            if let Some((input, size)) = &mut reading {
                if reported.elapsed() >= Duration::from_millis(250) {
                    reported = Instant::now();
                    if let Ok(at) = input.stream_position() {
                        let percent = (at.saturating_mul(100) / *size).min(100);
                        if percent != last_percent {
                            last_percent = percent;
                            // Never return early while responsible for a live child.
                            let _ = self.send(Event::Progress(format!("read {percent}%")));
                        }
                    }
                }
            }
            thread::sleep(Duration::from_millis(8));
        };
        let mut err = err;
        err.rewind()?;
        let mut bytes = Vec::new();
        err.take(8192).read_to_end(&mut bytes)?;
        // Some native readers only know the line within a chunk. A JSON
        // array can even be counted as an object with a warning. Check the
        // actual records only after a diagnostic, before committing output.
        let diagnostic = String::from_utf8_lossy(&bytes);
        if cfg["external"] != true
            && !command::is_reader(cfg)
            && ["JSON", "UTF-8", "invalid record", "Odd number of elements"]
                .iter()
                .any(|msg| diagnostic.contains(msg))
        {
            let reads_source = files.reads_stream()
                || (matches!(mode, RunMode::File | RunMode::PreviewFile)
                    && command::file_argument(cfg));
            if let Some(path) = source.filter(|_| reads_source) {
                data::check_records(path, || self.check())?;
            }
            for file in files.records() {
                data::check_records(Path::new(file), || self.check())
                    .map_err(|e| io::Error::other(format!("{e}\nInput file {file}")))?;
            }
        }
        if !status.success() {
            // The standalone grep uses status 1 for a successful search
            // with no matches. Do not collapse real diagnostics or a failed
            // external command with a similar name into an empty result.
            if cfg["operationName"] == "grep"
                && cfg["external"] != true
                && status.code() == Some(1)
                && bytes.is_empty()
                && file.as_file().metadata()?.len() == 0
            {
                return self.check().map(|()| execution);
            }
            if bytes.is_empty() {
                file.reopen()?.take(2048).read_to_end(&mut bytes)?;
            }
            let message = String::from_utf8_lossy(&bytes);
            let message = message.trim();
            let detail = if message.is_empty() {
                format!("{} exited with {status}", command::name(cfg))
            } else if message.contains("invalid arguments") && !list(&cfg["args"]).is_empty() {
                format!(
                    "{message}\n{} {}",
                    command::name(cfg),
                    command::arguments(cfg)
                )
            } else {
                message.to_owned()
            };
            if cfg["external"] != true && !command::previewable(cfg) {
                if let Some(hint) = missing_runtime(&args) {
                    return Err(io::Error::other(format!("{hint}\n{detail}")));
                }
            }
            return Err(io::Error::other(detail));
        }
        self.check()?;
        let diagnostics = String::from_utf8_lossy(&bytes);
        // Catch read failures after the preflight too. Some native commands
        // continue past an unreadable path and return success.
        if files.paths().next().is_some() {
            if let Some(error) = diagnostics
                .lines()
                .find(|line| line.starts_with("Can't open "))
            {
                return Err(io::Error::other(error.to_owned()));
            }
        }
        execution.warning = diagnostics
            .trim()
            .lines()
            .next()
            .map(|s| s.chars().take(1024).collect());
        Ok(execution)
    }
}

struct Step {
    id: String,
    cfg: V,
    cached: V,
}

struct Plan {
    dir: PathBuf,
    input: V,
    input_id: String,
    stamp: V,
    index: usize,
    step: Step,
    upstream: V,
}

impl Plan {
    fn tag(&self, step: &Step, mut meta: V, token: Option<&str>) -> V {
        meta["key"] = json!(format!("{}:{}", self.input_id, step.id));
        meta["stageId"] = json!(step.id);
        meta["inputId"] = json!(self.input_id);
        meta["sourceStamp"] = self.stamp.clone();
        // An older, unverified prefix may be used while a file is offline.
        // Extending it must not certify the missing lookup as up to date.
        if step.cached["legacy"] != true
            && (self.upstream.is_null() || self.upstream["checkedFiles"] == true)
        {
            meta["checkedFiles"] = true.into();
        }
        if let Some(token) = token {
            meta["token"] = json!(token);
            meta["file"] = json!(format!("cache/{token}"));
        } else {
            meta["direct"] = true.into();
        }
        meta
    }

    fn run(&self, worker: &Worker) -> io::Result<()> {
        worker.check()?;
        let step = &self.step;
        let cfg = &step.cfg;
        let legacy = step.cached["legacy"] == true;
        let source = &self.input["source"];
        let mut capture = None;
        let path = if !self.upstream.is_null() {
            Some(data::file(&self.dir, &self.input, &self.upstream)?)
        } else if source["kind"] == "file" {
            Some(PathBuf::from(text(&source["path"])))
        } else if source["records"].is_array() {
            let mut file = new_cache(&self.dir)?;
            for r in list(&source["records"]) {
                worker.check()?;
                writeln!(file, "{r}")?;
            }
            let path = file.path().to_owned();
            capture = Some(file.into_temp_path());
            Some(path)
        } else {
            None
        };
        let previous = path.as_deref();
        if cfg["enabled"] == false && self.upstream["paged"] == true && !legacy {
            // A disabled stage points to the same immutable bytes and index.
            let mut meta = self.tag(step, self.upstream.clone(), self.upstream["token"].as_str());
            meta["warning"] = V::Null;
            return worker.send(Event::Ready(Artifact { meta, temp: None }));
        }
        let start = Instant::now();
        let mut execution = Execution::default();
        let input_path =
            || previous.ok_or_else(|| io::Error::other("No input. Press i to open a file."));
        let (path, temp, rendered) = if legacy {
            let file = new_cache(&self.dir)?;
            let original = session::legacy_file(&self.dir, &step.cached)?;
            let mut reader = File::open(original)?;
            let mut writer = file.reopen()?;
            loop {
                worker.check()?;
                if io::copy(&mut (&mut reader).take(256 * 1024), &mut writer)? == 0 {
                    break;
                }
            }
            (file.path().to_owned(), Some(file.into_temp_path()), false)
        } else if step.id.is_empty() || cfg["enabled"] == false {
            let path = input_path()?.to_owned();
            let rendered = raw_input(&path);
            (path, capture, rendered)
        } else {
            let file = new_cache(&self.dir)?;
            let mode = if previous.is_some() && source["path"].as_str().map(Path::new) == previous {
                RunMode::File
            } else {
                RunMode::Pipe
            };
            execution = worker.run(cfg, previous, &file, mode)?;
            let rendered = if cfg["external"] == true {
                seems_text(file.path())?
            } else {
                command::text_output(cfg)
            };
            (
                file.path().to_owned(),
                Some(file.into_temp_path()),
                rendered,
            )
        };
        let direct = temp.is_none()
            && self.input["source"]["path"]
                .as_str()
                .is_some_and(|p| Path::new(p) == path);
        let token = if direct {
            None
        } else {
            path.file_name().and_then(|n| n.to_str())
        };
        let mut bar = (rendered && command::bar_chart(cfg)).then(display::Bars::default);
        let scanned = data::scan(&path, rendered, start, |sample| match sample {
            data::Scan::Check(i, bytes) => {
                worker.check()?;
                if let Some(layout) = &mut bar {
                    let line = String::from_utf8_lossy(bytes);
                    layout.measure(i, line.trim_end_matches(['\r', '\n']));
                }
                Ok(())
            }
            data::Scan::Sample(mut meta) => {
                if let Some(layout) = bar {
                    layout.save(&mut meta);
                }
                worker.send(Event::Sample(self.tag(step, meta, token)))
            }
            data::Scan::Progress { percent, rows } => {
                let unit = if rendered { "lines" } else { "records" };
                worker.send(Event::Progress(format!(
                    "indexing {percent}% · {rows} {unit}"
                )))
            }
        })?;
        if legacy && scanned["recordCount"] != step.cached["recordCount"] {
            return Err(io::Error::other(
                "Incomplete saved result. Press r to recompute.",
            ));
        }
        if let Some(path) = self.input["source"]["path"].as_str() {
            if !self.stamp.is_null() && data::stamp(Path::new(path))? != self.stamp {
                return Err(io::Error::other(
                    "Input changed during execution. Press r to reload.",
                ));
            }
        }
        let mut meta = self.tag(step, scanned, token);
        // A pinned result may outlive unpinned steps above it. Carry their
        // file dependencies with it, using positions shared by cloned forks.
        let mut inputs = self.upstream["stageInputs"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        for (file, stamp) in execution.inputs {
            let input = inputs
                .entry(file.clone())
                .or_insert_with(|| json!({"index":self.index, "stamp":stamp}));
            if data::stamp(Path::new(&file))? != stamp || input["stamp"] != stamp {
                return Err(io::Error::other(
                    "Stage input changed during execution. Press r to reload.",
                ));
            }
            // Rebuild from the first read on change. If a file goes
            // offline, preserve a result that includes its last read.
            input["lastIndex"] = self.index.into();
        }
        if !inputs.is_empty() {
            meta["stageInputs"] = V::Object(inputs);
        }
        if let Some(layout) = bar {
            layout.save(&mut meta);
        }
        if let Some(message) = execution.warning {
            meta["warning"] = message.into();
        }
        worker.send(Event::Ready(Artifact { meta, temp }))
    }
}

fn new_cache(dir: &Path) -> io::Result<NamedTempFile> {
    tempfile::Builder::new()
        .prefix(&format!("data-worker-{}-", std::process::id()))
        .suffix(".jsonl")
        .tempfile_in(session::cache_dir(dir)?)
}

fn raw_input(path: &Path) -> bool {
    match path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "json" | "jsonl" | "ndjson" => false,
        "log" | "csv" | "tsv" | "xml" => true,
        _ => seems_text(path).unwrap_or(false),
    }
}

fn seems_text(file: &Path) -> io::Result<bool> {
    let mut buf = [0; 4096];
    let n = File::open(file)?.read(&mut buf)?;
    let raw = buf[..n].strip_prefix(b"\xef\xbb\xbf").unwrap_or(&buf[..n]);
    Ok(raw
        .iter()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|b| *b != b'{'))
}

// Each handoff returns to the UI before the next stage is selected.
// A downstream edit cannot launch an obsolete command or disturb the input
// of a running, unchanged stage.
pub fn pipeline(s: &V, dir: PathBuf, index: usize, source_available: bool) -> Job {
    let input_id = text(&s["activeInputId"]).to_owned();
    let input = s["inputs"][&input_id].clone();
    let stamp = if source_available {
        input["stamp"].clone()
    } else {
        V::Null
    };
    let ids = path(s);
    let id = ids.get(index).map(text).unwrap_or_default();
    let upstream = if index > 0 {
        output(s, text(&ids[index - 1])).clone()
    } else {
        V::Null
    };
    let step = Step {
        id: id.into(),
        cfg: s["stages"][id]["config"].clone(),
        cached: output(s, id).clone(),
    };
    let plan = Plan {
        index,
        dir,
        input,
        input_id,
        stamp,
        step,
        upstream,
    };
    Job::start(move |w| {
        if let Err(e) = plan.run(w) {
            let _ = w.send(Event::Error(plan.step.id, e.to_string()));
        }
    })
}

pub fn spotlight(path: PathBuf, field: String) -> Job {
    Job::start(move |w| {
        let mut last_report = Instant::now();
        let event = match data::frequencies(&path, &field, |scanned| {
            w.check()?;
            if last_report.elapsed() >= Duration::from_millis(250) {
                w.send(Event::Spotlight(json!({"scanned":scanned})))?;
                last_report = Instant::now();
            }
            Ok(())
        }) {
            Ok(v) => Event::Spotlight(v),
            Err(e) => Event::Error(String::new(), e.to_string()),
        };
        let _ = w.send(event);
    })
}

const PREVIEW_BYTES: u64 = 512 * 1024;

fn sample(file: &Path, out: &mut NamedTempFile, text: bool) -> io::Result<Vec<V>> {
    let mut reader = BufReader::new(File::open(file)?.take(PREVIEW_BYTES));
    let mut rows = Vec::new();
    for _ in 0..32 {
        let mut bytes = Vec::new();
        if reader.read_until(b'\n', &mut bytes)? == 0 {
            break;
        }
        out.write_all(&bytes)?;
        let line = String::from_utf8_lossy(&bytes);
        let row = if text {
            None
        } else {
            crate::extensions::json_value(line.as_bytes()).ok()
        };
        rows.push(row.unwrap_or_else(|| V::String(line.trim_end().to_owned())));
    }
    Ok(rows)
}

pub fn preview(
    source: Option<PathBuf>,
    original: bool,
    text: bool,
    cfg: io::Result<Option<V>>,
    opt_in: bool,
) -> Job {
    Job::start(move |w| {
        let mut view = Preview::default();
        let result = (|| -> io::Result<()> {
            let mut input = NamedTempFile::new()?;
            let mut path = input.path().to_owned();
            let mut mode = RunMode::Preview;
            if let Some(source) = source {
                let command = cfg.as_ref().ok().and_then(Option::as_ref);
                let binary = command.is_some_and(command::binary_reader)
                    || (command.is_none()
                        && matches!(
                            source.extension().and_then(|s| s.to_str()),
                            Some("pcap" | "xls" | "xlsx")
                        ));
                let size = source.metadata()?.len();
                if binary {
                    view.input_note = format!("Binary input · {size} bytes");
                    if size > PREVIEW_BYTES {
                        view.message =
                            "Binary file exceeds the 512 KiB preview limit. Enter to run.".into();
                        return Ok(());
                    }
                } else {
                    view.input = sample(&source, &mut input, text)?;
                }
                // Pass the same filename as a full run when it fits the
                // preview budget. Never identify a private sample as input.
                if binary || (original && command.is_some_and(command::file_argument)) {
                    if binary || input.as_file().metadata()?.len() == size {
                        path = source;
                        if original {
                            mode = RunMode::PreviewFile;
                        }
                    } else {
                        view.input_note = "Sample uses - instead of filename".into();
                    }
                }
            }
            let Some(cfg) = cfg? else { return Ok(()) };
            command::valid(&cfg)?;
            if !opt_in && !command::previewable(&cfg) {
                view.message = "Ctrl+E to run a sample with this command".into();
                return Ok(());
            }
            let output = NamedTempFile::new()?;
            view.warning = w.run(&cfg, Some(&path), &output, mode)?.warning;
            view.output = sample(
                output.path(),
                &mut NamedTempFile::new()?,
                command::text_output(&cfg),
            )?;
            if command::bar_chart(&cfg) {
                view.bars = Some(display::Bars::from_rows(0, &view.output));
            }
            Ok(())
        })();
        if let Err(e) = result {
            view.message = e.to_string();
        }
        let _ = w.send(Event::Preview(view));
    })
}
