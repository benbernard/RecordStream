//! Process table projections. Avoid reading cmdline, environ and other
//! potentially large fields unless the selected projection includes them.
struct Projection<'a> {
    keys: Vec<&'a str>,
    convert: bool,
    filename: Option<&'a String>,
}

fn projection<'a>(args: &'a [String], defaults: &'static str) -> Option<Projection<'a>> {
    let mut keys = vec![];
    let mut convert = true;
    let mut filename = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--no-uid-convert" {
            convert = false;
            continue;
        }
        let s = it.next()?;
        match a.as_str() {
            // The help documents --keys, and Getopt takes --fields too.
            "-k" | "--key" | "--keys" | "-f" | "--field" | "--fields" => keys.extend(s.split(',')),
            "--fk" | "--filename-key" => filename = Some(s),
            _ => return None,
        }
    }
    if keys.is_empty() {
        keys.extend(defaults.split_whitespace())
    }
    Some(Projection {
        keys,
        convert,
        filename,
    })
}

#[cfg(target_os = "linux")]
mod linux {
    use serde_json::{Map, Value};
    use std::{
        collections::HashMap,
        fs,
        io::{self, Write},
        path::Path,
    };

    const FIELDS:&str="uid gid pid fname ppid pgrp sess ttynum flags minflt cminflt majflt cmajflt utime stime cutime cstime priority start size rss wchan time ctime state euid suid fuid egid sgid fgid pctcpu pctmem cmndline exec cwd cmdline environ tracer";
    struct Table {
        users: HashMap<String, String>,
        ticks: i64,
        page: i64,
        boot: i64,
        now: i64,
        total: i64,
        ts: bool,
        convert: bool,
    }
    fn field(text: &str, name: &str, index: usize) -> Option<i64> {
        text.lines()
            .find_map(|l| l.strip_prefix(name))?
            .split_whitespace()
            .nth(index)?
            .parse()
            .ok()
    }
    fn list(path: &Path, name: &str) -> Option<Vec<String>> {
        let bytes = fs::read(path.join(name)).ok()?;
        if bytes.is_empty() {
            return Some(Vec::new());
        }
        Some(
            bytes
                .strip_suffix(&[0])
                .unwrap_or(&bytes)
                .split(|b| *b == 0)
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .collect(),
        )
    }
    impl Table {
        fn process(&self, path: &Path, keys: &[&str]) -> Option<Map<String, Value>> {
            let stat = fs::read_to_string(path.join("stat")).ok()?;
            let (left, right) = stat.rsplit_once(") ")?;
            let (pid, fname) = left.split_once(" (")?;
            let pid = pid.parse::<u32>().ok()?;
            let values: Vec<_> = right.split_whitespace().collect();
            if values.len() < 33 {
                return None;
            }
            // Use the 1-based field numbers from proc_pid_stat(5).
            let n = |i: usize| values[i - 3].parse::<i64>().unwrap_or_default();
            let us = |i| n(i) * 1_000_000 / self.ticks;
            let rss = n(24) * self.page;
            let start = self.boot + n(22) / self.ticks;
            let status = if keys
                .iter()
                .any(|k| k.ends_with("uid") || k.ends_with("gid") || *k == "tracer")
            {
                fs::read_to_string(path.join("status")).unwrap_or_default()
            } else {
                String::new()
            };
            let mut argv = None;
            let mut row = Map::new();
            for &k in keys {
                let value = match k {
                    "pid" => pid.into(),
                    "fname" => {
                        let mut end = fname.len().min(15);
                        while !fname.is_char_boundary(end) {
                            end -= 1
                        }
                        fname[..end].into()
                    }
                    "uid" | "gid" | "euid" | "egid" | "suid" | "sgid" | "fuid" | "fgid" => {
                        let index = match k.as_bytes()[0] {
                            b'e' => 1,
                            b's' => 2,
                            b'f' => 3,
                            _ => 0,
                        };
                        let Some(id) = field(
                            &status,
                            if k.ends_with("uid") { "Uid:" } else { "Gid:" },
                            index,
                        ) else {
                            continue;
                        };
                        if k == "uid" || self.ts && k == "euid" {
                            let raw = id.to_string();
                            if self.convert {
                                if let Some(name) = self.users.get(&raw) {
                                    name.as_str().into()
                                } else if self.ts {
                                    raw.into()
                                } else {
                                    continue;
                                }
                            } else {
                                raw.into()
                            }
                        } else {
                            id.into()
                        }
                    }
                    "tracer" => field(&status, "TracerPid:", 0).unwrap_or_default().into(),
                    "cwd" | "exec" => {
                        match fs::read_link(path.join(if k == "exec" { "exe" } else { "cwd" })) {
                            Ok(p) => p.to_string_lossy().as_ref().into(),
                            Err(_) => continue,
                        }
                    }
                    "cmndline" | "cmdline" => {
                        let Some(args) = argv.get_or_insert_with(|| list(path, "cmdline")) else {
                            continue;
                        };
                        if k == "cmndline" {
                            args.join(" ").into()
                        } else {
                            Value::from(args.clone())
                        }
                    }
                    "environ" => match list(path, "environ") {
                        Some(vars) => vars.into(),
                        None => continue,
                    },
                    "state" => match values[0] {
                        "I" => "idle",
                        "S" => "sleep",
                        "R" => "run",
                        "Z" => "defunct",
                        "D" => "wait",
                        "T" | "t" => "stop",
                        _ => "other",
                    }
                    .into(),
                    "pctmem" => {
                        format!("{:.2}", rss as f64 * 100. / self.total.max(1) as f64).into()
                    }
                    "pctcpu" => format!(
                        "{:6.2}",
                        (us(14) + us(15)) as f64 / 10_000. / (self.now - start).max(1) as f64
                    )
                    .into(),
                    "ttydev" => {
                        if n(7) == 0 {
                            "".into()
                        } else {
                            continue;
                        }
                    }
                    _ => match k {
                        "ppid" => n(4),
                        "pgrp" => n(5),
                        "sess" => n(6),
                        "ttynum" => n(7),
                        "flags" => n(9),
                        "minflt" => n(10),
                        "cminflt" => n(11),
                        "majflt" => n(12),
                        "cmajflt" => n(13),
                        "utime" => us(14),
                        "stime" => us(15),
                        "cutime" => us(16),
                        "cstime" => us(17),
                        "priority" => n(18),
                        "start" => start,
                        "size" => n(23),
                        "rss" => rss,
                        "wchan" => n(35),
                        "time" => us(14) + us(15),
                        "ctime" => us(16) + us(17),
                        _ => continue,
                    }
                    .into(),
                };
                row.insert(k.to_owned(), value);
            }
            Some(row)
        }
    }
    pub fn run(args: &[String], out: &mut impl Write, ts: bool) -> io::Result<Option<i32>> {
        records(args, ts, |row| {
            serde_json::to_writer(&mut *out, &row)?;
            out.write_all(b"\n")
        })
    }
    pub(crate) fn records(
        args: &[String],
        ts: bool,
        mut send: impl FnMut(serde_json::Value) -> io::Result<()>,
    ) -> io::Result<Option<i32>> {
        let Some(super::Projection {
            keys,
            convert,
            filename,
        }) = super::projection(args, FIELDS)
        else {
            return Ok(None);
        };
        let users = fs::read_to_string("/etc/passwd")
            .unwrap_or_default()
            .lines()
            .filter_map(|line| {
                let mut vals = line.split(':');
                let name = vals.next()?;
                Some((vals.nth(1)?.into(), name.into()))
            })
            .collect();
        let boot = field(&fs::read_to_string("/proc/stat")?, "btime ", 0).unwrap_or_default();
        let total =
            field(&fs::read_to_string("/proc/meminfo")?, "MemTotal:", 0).unwrap_or_default() * 1024;
        // SAFETY: sysconf only reads the named process-wide constants.
        let (ticks, page) = unsafe {
            (
                libc::sysconf(libc::_SC_CLK_TCK) as i64,
                libc::sysconf(libc::_SC_PAGESIZE) as i64,
            )
        };
        let table = Table {
            users,
            ticks: ticks.max(1),
            page,
            boot,
            now: chrono::Utc::now().timestamp(),
            total,
            ts,
            convert,
        };
        for dir in fs::read_dir("/proc")?.flatten() {
            if dir.file_name().to_string_lossy().parse::<u32>().is_err() {
                continue;
            }
            let Some(mut row) = table.process(&dir.path(), &keys) else {
                continue;
            };
            if let Some(key) = filename {
                row.insert(key.to_string(), "NONE".into());
            }
            let mut value = Value::Object(row);
            value.sort_all_objects();
            send(value)?;
        }
        Ok(Some(0))
    }

    #[test]
    fn original_mock_table() {
        use serde_json::json;
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        fs::write(
            p.join("status"),
            "Uid:\t1003 1003 1003 1003\nGid:\t2000 2000 2000 2000\n",
        )
        .unwrap();
        fs::write(p.join("cmdline"), b"dummy\0two words\0").unwrap();
        let mut table = Table {
            users: HashMap::from([("1003".into(), "bernard".into())]),
            ticks: 100,
            page: 4096,
            boot: 0,
            now: 1,
            total: 1,
            ts: false,
            convert: true,
        };
        for (pid, ppid) in [(1, 0), (2, 1), (3, 0), (4, 2)] {
            fs::write(
                p.join("stat"),
                format!("{pid} (my (test)) S {ppid} {}", "0 ".repeat(45)),
            )
            .unwrap();
            let check = |t: &Table, keys: &[&str]| Value::Object(t.process(p, keys).unwrap());
            assert_eq!(
                check(&table, &["uid", "pid", "ppid"]),
                json!({"uid":"bernard","pid":pid,"ppid":ppid})
            );
            assert_eq!(
                check(&table, &["fname", "cmndline", "cmdline", "other", "euid"]),
                json!({"fname":"my (test)","cmndline":"dummy two words","cmdline":["dummy","two words"],"euid":1003})
            );
            table.ts = true;
            for convert in [true, false] {
                table.convert = convert;
                let user = if convert { "bernard" } else { "1003" };
                assert_eq!(
                    check(&table, &["uid", "pid", "ppid"]),
                    json!({"uid":user,"pid":pid,"ppid":ppid})
                );
                assert_eq!(
                    check(&table, &["uid", "euid", "pid"]),
                    json!({"uid":user,"euid":user,"pid":pid})
                );
            }
            table.ts = false;
            table.convert = true;
        }
    }
}
#[cfg(target_os = "linux")]
pub(crate) use linux::{records, run};
#[cfg(any(not(target_os = "linux"), test))]
mod portable;
#[cfg(not(target_os = "linux"))]
pub(crate) use portable::{records, run};
