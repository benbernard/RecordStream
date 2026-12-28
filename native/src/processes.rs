//! Linux process table projections. Only read fields the caller requested.
#[cfg(target_os = "linux")]
pub fn run(args: &[String], out: &mut impl std::io::Write) -> std::io::Result<Option<i32>> {
    type Row = serde_json::Map<String, serde_json::Value>;
    use std::{collections::HashMap, fs};
    let mut keys = vec![];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if !matches!(a.as_str(), "-k" | "--key" | "-f" | "--field") {
            return Ok(None);
        }
        let Some(s) = it.next() else { return Ok(None) };
        keys.extend(s.split(','));
    }
    if keys.is_empty()
        || keys.iter().any(|k| {
            !matches!(
                *k,
                "pid"
                    | "ppid"
                    | "fname"
                    | "uid"
                    | "gid"
                    | "state"
                    | "pgrp"
                    | "sess"
                    | "priority"
                    | "ttynum"
                    | "exec"
                    | "cwd"
                    | "cmndline"
            )
        })
    {
        return Ok(None);
    }
    let mut users = HashMap::new();
    if keys.contains(&"uid") {
        for line in fs::read_to_string("/etc/passwd")
            .unwrap_or_default()
            .lines()
        {
            let parts = line.split(':').collect::<Vec<_>>();
            if parts.len() > 2 {
                users.insert(parts[2].to_string(), parts[0].to_string());
            }
        }
    }
    for dir in fs::read_dir("/proc")?.flatten() {
        let Ok(pid) = dir.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let path = dir.path();
        let Ok(stat) = fs::read_to_string(path.join("stat")) else {
            continue;
        };
        let Some((left, right)) = stat.rsplit_once(") ") else {
            continue;
        };
        let Some((_, fname)) = left.split_once('(') else {
            continue;
        };
        let values: Vec<_> = right.split_whitespace().collect();
        if values.len() < 17 {
            continue;
        }
        let status = if keys.contains(&"uid") || keys.contains(&"gid") {
            fs::read_to_string(path.join("status")).unwrap_or_default()
        } else {
            String::new()
        };
        let mut row = Row::new();
        for &k in &keys {
            let v = match k {
                "pid" => pid.into(),
                // Proc::ProcessTable copies TASK_COMM_LEN - 1 bytes.
                "fname" => {
                    let end = (0..=fname.len().min(15))
                        .rev()
                        .find(|i| fname.is_char_boundary(*i))
                        .unwrap();
                    fname[..end].into()
                }
                "uid" | "gid" => {
                    let prefix = if k == "uid" { "Uid:" } else { "Gid:" };
                    let Some(id) = status
                        .lines()
                        .find_map(|s| s.strip_prefix(prefix))
                        .and_then(|s| s.split_whitespace().next())
                    else {
                        continue;
                    };
                    if k == "uid" {
                        let Some(user) = users.get(id) else { continue };
                        user.clone().into()
                    } else {
                        id.parse::<u32>().unwrap_or_default().into()
                    }
                }
                "cwd" | "exec" => {
                    match fs::read_link(path.join(if k == "exec" { "exe" } else { "cwd" })) {
                        Ok(p) => p.to_string_lossy().as_ref().into(),
                        Err(_) => continue,
                    }
                }
                "cmndline" => match fs::read_to_string(path.join("cmdline")) {
                    Ok(s) => s.trim_end_matches('\0').replace('\0', " ").into(),
                    Err(_) => continue,
                },
                "state" => match values[0] {
                    "I" => "idle",
                    "S" => "sleep",
                    "R" => "run",
                    "Z" => "defunct",
                    "D" => "wait",
                    "T" => "stop",
                    _ => "other",
                }
                .into(),
                _ => values[match k {
                    "ppid" => 1,
                    "pgrp" => 2,
                    "sess" => 3,
                    "ttynum" => 4,
                    _ => 15,
                }]
                .parse::<i64>()
                .unwrap_or_default()
                .into(),
            };
            row.insert(k.to_string(), v);
        }
        let mut value = serde_json::Value::Object(row);
        value.sort_all_objects();
        serde_json::to_writer(&mut *out, &value)?;
        out.write_all(b"\n")?;
    }
    Ok(Some(0))
}

#[cfg(not(target_os = "linux"))]
pub fn run(_: &[String], _: &mut impl std::io::Write) -> std::io::Result<Option<i32>> {
    Ok(None)
}
