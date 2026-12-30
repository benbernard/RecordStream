//! Read existing TS notification metadata in explicit TS mode only. A
//! standalone binary never starts a background network request or replaces
//! itself with the JavaScript distribution.
use serde_json::Value;
use std::{env, fs, path::Path};

fn version() -> String {
    let metadata: Value = serde_json::from_str(include_str!("../../package.json")).unwrap();
    metadata["version"].as_str().unwrap().to_owned()
}
fn available(dir: &Path) -> Value {
    fs::read(dir.join("update-available"))
        .ok()
        .and_then(|s| serde_json::from_slice(&s).ok())
        .unwrap_or_default()
}
fn notice() -> Value {
    let Ok(dir) = crate::aliases::directory() else {
        return Value::Null;
    };
    let update = available(&dir);
    if let Some(next) = update["version"].as_str().filter(|s| {
        s.chars()
            .all(|c| c.is_ascii_alphanumeric() || ".+-".contains(c))
    }) {
        // A notice an older TypeScript installation left behind names a
        // version this one already includes.
        let parts = |v: &str| {
            v.split(['.', '-', '+'])
                .map(|part| part.parse::<u64>().unwrap_or(0))
                .collect::<Vec<_>>()
        };
        if parts(next) <= parts(&version()) {
            return update;
        }
        eprintln!(
            "TypeScript recs v{next} available (current: v{}). Only the TypeScript installation supports recs --update.",
            version()
        );
    }
    update
}
pub fn compatibility(args: &mut Vec<String>) -> Option<i32> {
    if args.first().is_some_and(|s| s == "--update") {
        eprintln!("This binary uses the native installer. Automatic replacement with the TypeScript distribution is disabled.");
        return Some(1);
    }
    if args.first().is_some_and(|s| s == "--check-update-internal") {
        return Some(0);
    }
    if args.first().is_some_and(|s| s == "--no-update-check") {
        args.remove(0);
    } else if env::var_os("RECS_RUNTIME").is_none()
        && !args.iter().any(|a| a == "--no-update-check")
    {
        notice();
    }
    None
}

#[cfg(test)]
pub fn api(method: &str, q: &Value) -> Value {
    use serde_json::json;
    let path = || Path::new(q[0].as_str().unwrap());
    let timestamp = || {
        fs::read_to_string(path().join("last-update-check"))
            .ok()
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or_default()
    };
    match method {
        "compareVersions" => {
            let parts = |s: &str| {
                s.trim_start_matches('v')
                    .split('.')
                    .map(|n| n.parse::<u64>().unwrap_or_default())
                    .collect::<Vec<_>>()
            };
            let mut a = parts(q[0].as_str().unwrap());
            let mut b = parts(q[1].as_str().unwrap());
            let n = a.len().max(b.len());
            a.resize(n, 0);
            b.resize(n, 0);
            json!(a.cmp(&b) as i8)
        }
        "getConfigDir" => json!(crate::aliases::directory().unwrap()),
        "getCurrentVersion" => json!(version()),
        "getLastCheckTime" => json!(timestamp()),
        "setLastCheckTime" => {
            json!(fs::write(path().join("last-update-check"), q[1].to_string()).unwrap())
        }
        "getAvailableUpdate" => available(path()),
        "clearAvailableUpdate" | "setAvailableUpdate" => {
            let file = path().join("update-available");
            if q[1].is_null() {
                let _ = fs::remove_file(file);
            } else {
                fs::write(file, q[1].to_string()).unwrap()
            }
            Value::Null
        }
        "shouldCheck" => json!(
            chrono::Utc::now()
                .timestamp_millis()
                .saturating_sub(timestamp())
                > 86400000
        ),
        "printUpdateNotice" => notice(),
        _ => panic!("unmapped configuration helper"),
    }
}
