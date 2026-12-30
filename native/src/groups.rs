//! Expand key groups only when their binding record becomes available.
use crate::expr::fuzzy;
pub use crate::value::TYPESCRIPT;
use crate::value::{Row, Value};
use std::{cell::RefCell, collections::HashMap, io, rc::Rc};

// Perl split drops all trailing empty fields but preserves interior ones.
pub(crate) fn key_list(spec: &str) -> &str {
    if TYPESCRIPT.get().copied().unwrap_or_default() {
        spec
    } else {
        spec.trim_end_matches(',')
    }
}

pub fn check_index(name: &str, row: &Row) -> io::Result<()> {
    if !TYPESCRIPT.get().copied().unwrap_or_default()
        && name
            .split('/')
            .next()
            .and_then(|key| key.strip_prefix('#'))
            .is_some_and(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(crate::key_error("Not an ARRAY reference"));
    }
    if name.split_once("/#index").is_some_and(|(before, after)| {
        (after.is_empty() || after.starts_with('/'))
            && crate::expr::lookup(row, before)
                .and_then(Value::as_array)
                .is_some()
    }) {
        return Err(crate::key_error("Cannot select non-numeric index: #index"));
    }
    Ok(())
}

/// Return the normalized form used by both the CLI and the Perl snippet API.
pub fn parse(spec: &str) -> io::Result<Row> {
    let malformed = || io::Error::other(format!("Malformed group spec: {spec}"));
    let body = spec
        .strip_prefix('!')
        .ok_or_else(malformed)?
        .replace("\\!", "\0");
    let (pattern, flags) = body.split_once('!').ok_or_else(malformed)?;
    let pattern = pattern.replace('\0', "!");
    let mut options = Row::new();
    for flag in flags
        .trim_end_matches('!')
        .split('!')
        .filter(|s| !s.is_empty())
    {
        let (name, value) = flag
            .split_once('=')
            .map(|(k, v)| (k, Some(v)))
            .unwrap_or((flag, None));
        let key = match name {
            "rr" | "returnrefs" => "return_refs",
            "f" | "full" => "full_match",
            "s" | "sort" => "sort",
            "d" | "depth" => "depth",
            _ => {
                return Err(io::Error::other(format!(
                    "Malformed group spec: Unrecognized option: '{name}' in '{spec}'"
                )))
            }
        };
        if options.insert(key.into(), value.into()).is_some() {
            return Err(io::Error::other(format!(
                "Already specified option '{name}'"
            )));
        }
    }
    Ok(Row::from([
        ("REGEX".into(), pattern.into()),
        ("OPTIONS".into(), options.into()),
    ]))
}

/// Perl drops a trailing separator during keyspec parsing, except
/// when it is itself the quoted last character of the field name.
pub fn canonical_key(key: &str) -> &str {
    if TYPESCRIPT.get().copied().unwrap_or_default() || key.ends_with(r"\/") {
        key
    } else {
        key.strip_suffix('/').unwrap_or(key)
    }
}

/// Probing a missing container in has_key_spec leaves an undef entry
/// for the first absent part. It does not construct the rest of the path.
pub fn select(spec: &str, row: &mut Row) -> io::Result<Vec<String>> {
    select_keys(spec, row, true)
}

// Flatten only deletes the selected fields. Its first compiled writer
// belongs to the flattened name, even for overlapping fields like p,p/a.
pub fn select_keys(spec: &str, row: &mut Row, bind: bool) -> io::Result<Vec<String>> {
    let fields = available(spec, row)?;
    if !TYPESCRIPT.get().copied().unwrap_or_default() {
        for key in spec.split(',').filter(|key| !key.starts_with('!')) {
            let key = canonical_key(key);
            if bind && !key.starts_with('@') {
                crate::expr::bind_chain_key(key, key);
            }
            let resolved = key.strip_prefix('@').map(|s| {
                let name = fuzzy(row, s);
                if !s.contains('/') && crate::expr::literal_probed(s) && name != s {
                    crate::expr::path_mut(row, s);
                }
                name
            });
            let name = resolved.as_deref().unwrap_or(key);
            // has_key_spec first probes the escaped literal. The
            // resulting group name is then joined without escaping.
            if name.contains(r"\/") && container_exists(row, name)? {
                crate::expr::path_mut(row, name);
            }
            for (i, _) in name.match_indices('/') {
                let prefix = &name[..i];
                if prefix.ends_with('\\') {
                    continue;
                }
                if crate::expr::lookup(row, prefix).is_none_or(|v| v.is_null()) {
                    crate::expr::path_mut(row, prefix);
                    break;
                }
            }
        }
    }
    Ok(fields)
}

/// Perl expands patterns on each record for annotate and toprettyprint. A
/// literal key spec, however, compiles to a direct lookup as soon as
/// its parent exists. Further calls can create a missing parent.
#[derive(Default)]
pub struct RecordKeys(std::collections::HashMap<String, String>);

impl RecordKeys {
    pub fn select(&mut self, specs: &[String], row: &mut Row) -> io::Result<Vec<String>> {
        let mut keys = vec![];
        for spec in specs.iter().flat_map(|s| s.split(',')) {
            if spec.starts_with('!') || TYPESCRIPT.get().copied().unwrap_or_default() {
                keys.extend(select(spec, row)?);
            } else if let Some(key) = self.0.get(spec) {
                keys.push(key.clone());
            } else if let Some(key) = select(spec, row)?.pop() {
                self.0.insert(spec.to_owned(), key.clone());
                keys.push(key);
            }
        }
        keys.sort();
        Ok(keys)
    }
}

pub fn expand(spec: &str, row: &Row) -> io::Result<Vec<String>> {
    let mut result = vec![];
    let mut probe = std::borrow::Cow::Borrowed(row);
    for key in spec.split(',') {
        if !key.starts_with('!') {
            let key = canonical_key(key);
            let name = key
                .strip_prefix('@')
                .map(|s| crate::expr::group_guess(&probe, s))
                .unwrap_or_else(|| key.to_owned());
            if spec.contains(",@") && !TYPESCRIPT.get().copied().unwrap_or_default() {
                crate::expr::path_mut(probe.to_mut(), &name);
            }
            result.push(name);
            continue;
        }
        let parsed = parse(key)?;
        let pattern = pcre2::bytes::RegexBuilder::new()
            .utf(true)
            .ucp(true)
            .build(parsed["REGEX"].as_str().unwrap())
            .map_err(io::Error::other)?;
        let matches = |name: &str| pattern.is_match(name.as_bytes()).map_err(io::Error::other);
        let ts = TYPESCRIPT.get().copied().unwrap_or_default();
        let flags = parsed["OPTIONS"].as_object().unwrap();
        let depth = flags
            .get("depth")
            .and_then(Value::as_str)
            .unwrap_or("1")
            .parse::<usize>()
            .map_err(io::Error::other)?;
        let refs = flags.contains_key("return_refs");
        let full = flags.contains_key("full_match");
        let sort = flags.contains_key("sort");
        let offset = result.len();
        // The Perl walk starts at depth one with the record itself.
        if !ts && refs && (full || depth <= 1) && matches("")? {
            eprintln!("Use of uninitialized value in key group");
            result.push(String::new());
        }
        let mut stack: Vec<_> = row.iter().rev().map(|(k, v)| (k.clone(), 1, v)).collect();
        while let Some((name, level, value)) = stack.pop() {
            if (full || level + 1 >= depth)
                && (refs
                    || (!value.is_container()
                        && !matches!(value, Value::Bool(_) | Value::PerlRef(_))))
                && matches(&name)?
            {
                result.push(name.clone());
            }
            if full || level < depth {
                match value.inner() {
                    Value::Object(map) => stack.extend(
                        map.iter()
                            .rev()
                            .map(|(k, v)| (format!("{name}/{k}"), level + 1, v)),
                    ),
                    Value::Array(items) => {
                        stack.extend(items.iter().enumerate().rev().map(|(i, v)| {
                            // Perl's KeyGroups.pm appends the literal "#index".
                            // Reading it subsequently fails. Preserve the CLI
                            // error and CSV header, but use real indices in TS mode.
                            let path = if ts {
                                format!("{name}/#{i}")
                            } else {
                                format!("{name}/#index")
                            };
                            (path, level + 1, v)
                        }))
                    }
                    _ => {}
                }
            }
        }
        if sort {
            result[offset..].sort()
        }
    }
    Ok(result)
}

// Perl checks that intermediate containers exist when binding a key group.
// A missing final leaf is still selectable. A scalar cannot be traversed.
// Children of one multiplex operation share successful Perl KeySpec
// lookups. Accumulators and regex expansion still belong to each child.
// Keep the binding scope local to the factory, including nested multiplex.
#[derive(Clone, Default)]
pub struct Bindings(Rc<RefCell<HashMap<String, String>>>);
thread_local! {
    static BINDINGS: RefCell<Option<Bindings>> = const { RefCell::new(None) };
}
impl Bindings {
    pub fn with<T>(&self, run: impl FnOnce() -> T) -> T {
        let outer = BINDINGS.replace(Some(self.clone()));
        let result = run();
        BINDINGS.replace(outer);
        result
    }
}

// Tied FETCH returns undef without vivifying a missing leaf.
// A new hash assigned by a snippet is not tied, even under a tied root.
pub(crate) fn missing_tied(row: &Row, key: &str, id: Option<u64>) -> bool {
    if let Some((parent, leaf)) = key.rsplit_once('/') {
        let Some(Value::Shared(tag, inner)) = crate::expr::lookup(row, parent) else {
            return false;
        };
        crate::snippets::tied_field(*tag)
            && inner.as_object().is_some_and(|m| !m.contains_key(leaf))
    } else {
        id.is_some_and(Value::is_annotation) && !row.contains_key(key)
    }
}

// A tied hash from annotate does not create an entry when KeyGroups
// takes a reference to a missing leaf. Its resolved name is then undef.
pub(crate) fn annotation_keys(row: &Row, keys: &mut [String], id: Option<u64>) {
    if id.is_some_and(crate::value::Value::is_annotation) {
        for name in keys {
            if missing_tied(row, name, id) {
                eprintln!("Use of uninitialized value $key in hash element");
                name.clear();
            }
        }
    }
}

pub fn available(spec: &str, row: &Row) -> io::Result<Vec<String>> {
    let bindings = BINDINGS.with_borrow(Clone::clone);
    if let Some(cache) = bindings.filter(|_| !TYPESCRIPT.get().copied().unwrap_or_default()) {
        let mut keys = Vec::new();
        for part in spec.split(',') {
            let bound = cache.0.borrow().get(part).cloned();
            if part.starts_with('!') {
                keys.extend(available_unbound(part, row)?);
            } else if let Some(name) = bound {
                container_exists(row, &name)?;
                keys.push(name);
            } else if let Some(name) = available_unbound(part, row)?.pop() {
                cache.0.borrow_mut().insert(part.to_owned(), name.clone());
                keys.push(name);
            }
        }
        return Ok(keys);
    }
    available_unbound(spec, row)
}

thread_local! {
    static WRITTEN_OUT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Select group keys for collate, multiplex and topn. There a key written out
/// in full belongs to every record, also when the first record lacks its
/// parent. The commands that rewrite or print the selected fields keep
/// selecting from the first record.
pub fn written_out<T>(select: impl FnOnce() -> T) -> T {
    let before = WRITTEN_OUT.replace(true);
    let result = select();
    WRITTEN_OUT.set(before);
    result
}

fn available_unbound(spec: &str, row: &Row) -> io::Result<Vec<String>> {
    let mut fields = expand(spec, row)?;
    if TYPESCRIPT.get().copied().unwrap_or_default() {
        return Ok(fields);
    }
    let mut kept = Vec::with_capacity(fields.len());
    for field in fields.drain(..) {
        // A regex walk already found its containers, also for the
        // literal #index path that Perl rejects only on access.
        // A group key written out in full is a key of every record. Perl
        // took the key list from the first record and dropped a nested
        // key whose parent that record lacked, so the whole stream fell
        // into one group.
        let literal = WRITTEN_OUT.get()
            && spec
                .split(',')
                .any(|part| !part.starts_with(['!', '@']) && canonical_key(part) == field);
        let mut found = (spec.contains('!') && row.contains_key(&field))
            || field.ends_with("/#index")
            || field.contains("/#index/")
            || container_exists(row, &field)?
            || literal;
        if field.contains('/') && !spec.contains(['!', '@', '\\']) {
            found |= crate::expr::selection_cached(&field, found);
        }
        if found {
            // A cached probe for a/b may also satisfy has_key_spec("a-b").
            // The second, literal walk cannot find a-b and returns an
            // empty path, which KeyGroups joins into the empty string.
            if field.contains('-')
                && !row.contains_key(&field)
                && !spec.contains('!')
                && crate::expr::chain_alias(&field).is_some_and(|key| {
                    key != field && key.contains('/') && crate::expr::selection_cached(&key, false)
                })
            {
                eprintln!("Use of uninitialized value $key in hash element");
                kept.push(String::new());
                continue;
            }
            // KeyGroups joins the resolved components with '/'. It
            // does not re-escape slashes in literal names. Direct
            // aggregate operands bypass KeyGroups and keep the escape.
            kept.push(if field.contains(r"\/") {
                field.replace(r"\/", "/")
            } else {
                field
            });
        }
    }
    Ok(kept)
}
pub fn container_exists(row: &Row, spec: &str) -> io::Result<bool> {
    if !spec.contains('/') {
        return Ok(true);
    }
    let mut parts = crate::expr::components(spec);
    let Some(first) = parts.next() else {
        return Ok(true);
    };
    let mut node = row.get(first.as_ref());
    for part in parts {
        node = match node.map(Value::inner) {
            None | Some(Value::Null) => return Ok(false),
            // KeySpec's compiled lookup treats a numeric # component as
            // an array subscript even when a hash has that literal key.
            Some(Value::Object(_) | Value::Record(_))
                if part
                    .strip_prefix('#')
                    .is_some_and(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit())) =>
            {
                return Err(crate::key_error("Not an ARRAY reference"))
            }
            Some(Value::Object(map) | Value::Record(map)) => map.get(part.as_ref()),
            Some(Value::Array(arr)) => {
                let Some(i) = part.strip_prefix('#').and_then(|i| i.parse::<usize>().ok()) else {
                    return Err(crate::key_error(format!(
                        "Cannot select non-numeric index: {part}"
                    )));
                };
                arr.get(i)
            }
            _ => {
                return Err(crate::key_error(format!(
                    "Cannot look for {part} in scalar"
                )))
            }
        }
    }
    Ok(true)
}
