//! Common process fields on platforms without a Linux /proc filesystem.
//! Skip values the operating system does not expose to this user.
use super::{projection, Projection};
use serde_json::{json, Map, Value};
use std::io::{self, Write};
use sysinfo::{MemoryRefreshKind, ProcessRefreshKind, RefreshKind, System, Users};

const FIELDS: &str =
    "pid ppid uid gid euid egid size rss sess time start pctcpu pctmem state cmndline fname";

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
    let Some(Projection {
        keys,
        convert,
        filename,
    }) = projection(args, FIELDS)
    else {
        return Ok(None);
    };
    let need_user = keys
        .iter()
        .any(|k| k.ends_with("uid") || k.ends_with("gid"));
    let mut kind = ProcessRefreshKind::everything().without_environ();
    if !need_user {
        kind = kind.without_user();
    }
    if !keys.iter().any(|k| matches!(*k, "cmndline" | "cmdline")) {
        kind = kind.without_cmd()
    }
    let system = System::new_with_specifics(
        RefreshKind::nothing()
            .with_processes(kind)
            .with_memory(MemoryRefreshKind::everything()),
    )
    .map_err(io::Error::other)?;
    let users = if need_user && convert {
        Users::new_with_refreshed_list().ok()
    } else {
        None
    };
    let total = system.total_memory().max(1);
    for (&pid, process) in system.processes() {
        let mut row = Map::new();
        for &key in &keys {
            let value = match key {
                "pid" => pid.as_u32().into(),
                "ppid" => process.parent().map_or(0, |id| id.as_u32()).into(),
                "sess" => {
                    if let Some(id) = process.session_id() {
                        id.as_u32().into()
                    } else {
                        continue;
                    }
                }
                "fname" => process.name().to_string_lossy().into_owned().into(),
                "cmdline" => json!(process
                    .cmd()
                    .iter()
                    .map(|s| s.to_string_lossy())
                    .collect::<Vec<_>>()),
                "cmndline" => process
                    .cmd()
                    .iter()
                    .map(|s| s.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(" ")
                    .into(),
                "cwd" | "exec" => {
                    let Some(path) = (if key == "cwd" {
                        process.cwd()
                    } else {
                        process.exe()
                    }) else {
                        continue;
                    };
                    path.to_string_lossy().into_owned().into()
                }
                "uid" | "euid" => {
                    let Some(id) = (if key == "uid" {
                        process.user_id()
                    } else {
                        process.effective_user_id()
                    }) else {
                        continue;
                    };
                    if let Some(user) = users
                        .as_ref()
                        .filter(|_| ts || key == "uid")
                        .and_then(|u| u.get_user_by_id(id))
                    {
                        user.name().into()
                    } else {
                        let raw = id.to_string();
                        if key == "uid" || ts {
                            raw.into()
                        } else {
                            raw.parse::<u64>()
                                .map_or_else(|_| Value::String(raw), Value::from)
                        }
                    }
                }
                "gid" | "egid" => {
                    let Some(id) = (if key == "gid" {
                        process.group_id()
                    } else {
                        process.effective_group_id()
                    }) else {
                        continue;
                    };
                    (*id).into()
                }
                "rss" => process.memory().into(),
                "size" => process.virtual_memory().into(),
                "time" => process.accumulated_cpu_time().saturating_mul(1000).into(),
                "start" => process.start_time().into(),
                "state" => process.status().to_string().to_lowercase().into(),
                "pctcpu" => format!("{:.2}", process.cpu_usage()).into(),
                "pctmem" => format!("{:.2}", 100.0 * process.memory() as f64 / total as f64).into(),
                _ => continue,
            };
            row.insert(key.into(), value);
        }
        if let Some(k) = filename {
            row.insert(k.clone(), "NONE".into());
        }
        row.sort_keys();
        send(Value::Object(row))?;
    }
    Ok(Some(0))
}

#[test]
fn live_projection() {
    let args = ["--key", "pid,ppid", "--fk", "source"].map(str::to_owned);
    let mut output = vec![];
    assert_eq!(run(&args, &mut output, false).unwrap(), Some(0));
    let row = output
        .split(|c| *c == 10)
        .filter(|b| !b.is_empty())
        .map(|b| serde_json::from_slice::<Value>(b).unwrap())
        .find(|r| r["pid"] == std::process::id())
        .expect("missing current process");
    assert!(row["ppid"].is_number());
    assert_eq!(row["source"], "NONE");
    assert_eq!(row.as_object().unwrap().len(), 3);
}
