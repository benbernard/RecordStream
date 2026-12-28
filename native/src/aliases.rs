//! TypeScript configuration. The Perl-compatible default dispatch does not
//! read the user's alias file.
use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
pub type Map = BTreeMap<String, Vec<String>>;
pub fn directory() -> io::Result<PathBuf> {
    let root = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("HOME")
                .or_else(|| env::var_os("USERPROFILE"))
                .map(|h| PathBuf::from(h).join(".config"))
        });
    Ok(root
        .ok_or_else(|| io::Error::other("no configuration directory"))?
        .join("recs"))
}
fn path(dir: &Path) -> PathBuf {
    dir.join("aliases.json")
}
fn load(dir: &Path) -> Map {
    let Some(data) = fs::read(path(dir))
        .ok()
        .and_then(|s| serde_json::from_slice::<BTreeMap<String, serde_json::Value>>(&s).ok())
    else {
        return Map::new();
    };
    data.into_iter()
        .filter_map(|(name, value)| {
            let args = serde_json::from_value::<Vec<String>>(value).ok()?;
            (!args.is_empty()).then_some((name, args))
        })
        .collect()
}
fn save(dir: &Path, aliases: &Map) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut f, aliases)?;
    writeln!(f)?;
    f.persist(path(dir))?;
    Ok(())
}
fn remove(dir: &Path, key: &str) -> io::Result<bool> {
    let mut aliases = load(dir);
    if aliases.remove(key).is_none() {
        return Ok(false);
    }
    save(dir, &aliases)?;
    Ok(true)
}
fn set(dir: &Path, key: &str, args: &[String]) -> io::Result<()> {
    let mut aliases = load(dir);
    aliases.insert(key.into(), args.to_vec());
    save(dir, &aliases)
}
fn resolve(map: &Map, args: &[String]) -> Option<Vec<String>> {
    let (first, rest) = args.split_first()?;
    let mut current = first;
    let mut seen = HashSet::new();
    let mut parts = vec![rest];
    while let Some(expansion) = map.get(current) {
        if !seen.insert(current) {
            eprintln!("Alias loop detected: {current}");
            return None;
        }
        let (command, opts) = expansion.split_first()?;
        current = command;
        parts.push(opts);
    }
    if current == first {
        return None;
    }
    let mut result = vec![current.clone()];
    result.extend(parts.into_iter().rev().flatten().cloned());
    Some(result)
}
pub fn expand(args: &mut Vec<String>) {
    let Ok(dir) = directory() else { return };
    let map = load(&dir);
    if let Some(new) = resolve(&map, args) {
        *args = new
    }
    if map.is_empty() {
        return;
    }
    // Only a stage's command position is eligible for substitution.
    let start = if args.first().is_some_and(|s| s == "chain") {
        1
    } else if let Some(i) = args.iter().position(|a| a == "|") {
        i + 1
    } else {
        return;
    };
    let mut result = args[..start].to_vec();
    for (i, part) in args[start..].split(|s| s == "|").enumerate() {
        if i > 0 {
            result.push("|".into())
        }
        if let Some(new) = resolve(&map, part) {
            result.extend(new)
        } else {
            result.extend_from_slice(part)
        }
    }
    *args = result;
}
pub fn run(args: &[String]) -> io::Result<i32> {
    let dir = directory()?;
    if args.first().is_some_and(|s| s == "-r" || s == "--remove") {
        let Some(name) = args.get(1).filter(|s| !s.is_empty()) else {
            eprintln!("Usage: recs alias --remove <name>");
            return Ok(1);
        };
        if !remove(&dir, name)? {
            eprintln!("Alias not found: {name}");
            return Ok(1);
        }
        writeln!(io::stdout(), "Removed alias: {name}")?;
    } else if let Some((name, opts)) = args.split_first() {
        let values = if opts.is_empty() {
            let Some(v) = load(&dir).remove(name) else {
                eprintln!("Alias not found: {name}");
                return Ok(1);
            };
            v
        } else {
            set(&dir, name, opts)?;
            opts.to_vec()
        };
        writeln!(io::stdout(), "{name} = {}", values.join(" "))?;
    } else {
        let aliases = load(&dir);
        if aliases.is_empty() {
            writeln!(
                io::stdout(),
                "No aliases defined.\nUse 'recs alias <name> <command> [args...]' to create one."
            )?
        }
        for (key, values) in aliases {
            writeln!(io::stdout(), "{key} = {}", values.join(" "))?
        }
    }
    Ok(0)
}

// Unit adapter for the upstream Bun tests. Test-only, never linked into recs.
#[cfg(test)]
pub fn api(method: &str, params: &serde_json::Value) -> serde_json::Value {
    use serde_json::json;
    let a = params.as_array().unwrap();
    let dir = Path::new(a.last().unwrap().as_str().unwrap());
    let name = || params[0].as_str().unwrap();
    let args = || serde_json::from_value::<Vec<String>>(params[1].clone()).unwrap();
    match method {
        "getAliasesPath" => json!(path(dir)),
        "loadAliases" => json!(load(dir)),
        "saveAliases" => {
            json!(save(dir, &serde_json::from_value(params[0].clone()).unwrap()).unwrap())
        }
        "getAlias" => json!(load(dir).get(name())),
        "setAlias" => json!(set(dir, name(), &args()).unwrap()),
        "removeAlias" => json!(remove(dir, name()).unwrap()),
        "resolveAlias" => {
            let mut cmd = vec![name().to_string()];
            cmd.extend(args());
            json!(resolve(&load(dir), &cmd)
                .map(|parts| json!({"command":parts[0],"args":parts[1..]})))
        }
        _ => panic!("unexpected alias method"),
    }
}
