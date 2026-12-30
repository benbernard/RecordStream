//! One thread limit for the whole process. `-j N` wins, then `RECS_THREADS`,
//! then the older `RAYON_NUM_THREADS`, then every CPU this process may use.
//!
//! Nothing here starts a thread. A command asks `threads()` once it has
//! seen enough input to gain from a pool, and calls `pool()` just before
//! its first parallel region. With a limit of one, callers take their
//! ordinary sequential loop and no pool is ever built.
use std::sync::{Once, OnceLock};

static REQUEST: OnceLock<usize> = OnceLock::new();
static THREADS: OnceLock<usize> = OnceLock::new();
static GRAIN: OnceLock<Option<usize>> = OnceLock::new();

/// An explicit count is honoured as given, also above the CPU count.
const MAX: usize = 1024;

/// The trailer every command's help page gets. Perl and TypeScript recs
/// have no such option, so the comparison tests remove exactly this text.
pub const HELP: &str = "
Native recs:
   -j N, --jobs N   Use at most N threads. The default is every CPU this
                    process may use. -j 1 runs on a single thread. The
                    output is the same for every N.
";

/// CPUs available to this process. On Linux this counts the affinity mask
/// and applies a cgroup CPU quota.
pub fn available() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

fn variable(name: &str) -> Option<usize> {
    let n = std::env::var(name).ok()?.trim().parse::<usize>().ok()?;
    (n > 0).then_some(n)
}

/// The number of threads a command may use, at least one.
pub fn threads() -> usize {
    *THREADS.get_or_init(|| {
        REQUEST
            .get()
            .copied()
            .filter(|&n| n > 0)
            .or_else(|| variable("RECS_THREADS"))
            .or_else(|| variable("RAYON_NUM_THREADS"))
            .unwrap_or_else(available)
            .clamp(1, MAX)
    })
}

/// True when a command with enough input should start the worker pool.
/// Call it only then: counting the CPUs is not free, and a small input
/// never needs the answer.
pub fn parallel() -> bool {
    forced() || threads() > 1
}

/// True when this process must not start worker threads.
pub fn serial() -> bool {
    threads() == 1
}

/// Build the shared pool with exactly `threads()` workers. Call it only
/// on a path that is about to run in parallel.
pub fn pool() {
    static BUILD: Once = Once::new();
    BUILD.call_once(|| {
        // A pool built earlier, in a unit test, is left as it is.
        let _ = rayon::ThreadPoolBuilder::new()
            .num_threads(threads())
            .thread_name(|i| format!("recs-{i}"))
            .build_global();
    });
}

/// Bytes of input per parallel piece. `RECS_JOBS_GRAIN` is a test hook: a
/// tiny grain sends a ten-line input through every split and merge.
pub fn grain(default: usize) -> usize {
    GRAIN
        .get_or_init(|| variable("RECS_JOBS_GRAIN"))
        .unwrap_or(default)
}

/// True when a test hook asks for the worker pool on any input size and
/// for any thread count: `RECS_JOBS_GRAIN`, or `RECS_JOBS_FORCE=1` which
/// keeps the ordinary piece sizes. The second measures what the pool
/// itself costs with a single worker.
pub fn forced() -> bool {
    static FORCE: OnceLock<bool> = OnceLock::new();
    GRAIN.get_or_init(|| variable("RECS_JOBS_GRAIN")).is_some()
        || *FORCE.get_or_init(|| variable("RECS_JOBS_FORCE").is_some())
}

/// `RECS_TRACE_JOBS=1` reports on stderr how many workers and pieces a
/// command used and where the coordinating thread spent its time.
pub fn trace() -> bool {
    static TRACE: OnceLock<bool> = OnceLock::new();
    *TRACE.get_or_init(|| std::env::var_os("RECS_TRACE_JOBS").is_some())
}

/// `Some` when `word` is the switch. The inner value is a count written
/// in the same word, or `None` when the count is the next argument.
fn switch(word: &str) -> Option<Option<&str>> {
    if !word.starts_with('-') {
        return None;
    }
    let raw = word.trim_start_matches('-');
    let (name, value) = raw
        .split_once('=')
        .map_or((raw, None), |(k, v)| (k, Some(v)));
    if matches!(name, "j" | "jobs") {
        return Some(value);
    }
    // The bundled spelling -j4, as for make.
    let digits = word.strip_prefix("-j")?;
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some(Some(digits))
}

fn invalid(value: Option<&str>) -> String {
    match value {
        Some(v) => format!("recs: -j needs a thread count, not '{v}'. For example -j 4"),
        None => "recs: -j needs a thread count. For example -j 4".to_owned(),
    }
}

/// Remove `-j N` from the options of one command, which start at `at`.
/// Only the leading options are searched: the scan stops at the first
/// positional word and at `--`, as Getopt does for the snippet commands.
/// An option that takes a value keeps it, including a value of `-j`.
/// Returns the index of the first word that was not consumed as an option.
fn scan(
    cmd: &str,
    args: &mut Vec<String>,
    mut at: usize,
    end: &mut usize,
    lenient: bool,
    found: &mut Vec<usize>,
) -> Result<usize, String> {
    let cmd = cmd.strip_prefix("recs-").unwrap_or(cmd);
    while at < *end {
        let word = args[at].as_str();
        if !word.starts_with('-') || word == "-" || word == "--" {
            break;
        }
        if let Some(value) = switch(word) {
            let (count, used) = match value {
                Some(v) => (v.to_owned(), 1),
                None if at + 1 < *end => (args[at + 1].clone(), 2),
                None => return Err(invalid(None)),
            };
            let n = count
                .replace('_', "")
                .parse::<usize>()
                .map_err(|_| invalid(Some(&count)))?;
            found.push(n);
            args.drain(at..at + used);
            *end -= used;
            continue;
        }
        let raw = word.trim_start_matches('-');
        let (name, value) = raw
            .split_once('=')
            .map_or((raw, None), |(k, v)| (k, Some(v)));
        let operands = if value.is_some() {
            0
        } else if let Some(spec) = crate::arguments::spec(cmd, name) {
            if spec.contains(':') {
                0
            } else {
                crate::arguments::count(spec)
            }
        } else if matches!(
            name,
            "lang"
                | "l"
                | "expr"
                | "snippet-file"
                | "pre"
                | "post"
                | "port"
                | "sqlite"
                | "password-file"
                | "after-context"
                | "before-context"
        ) {
            1
        } else {
            // An option this table does not know. Where the table has
            // no entry for the command at all, assume it takes the next
            // word unless that word is another option.
            usize::from(lenient && at + 1 < *end && !args[at + 1].starts_with('-'))
        };
        at += 1 + operands;
    }
    Ok(at.min(*end))
}

/// Find and remove every `-j N` / `--jobs N` in a command line whose
/// first word is the command name, and return the counts. A chain and a
/// multiplex also search the options of their inner commands.
fn collect(args: &mut Vec<String>, typescript: bool) -> Result<Vec<usize>, String> {
    let mut found = vec![];
    let Some(cmd) = args.first().cloned() else {
        return Ok(found);
    };
    if cmd.starts_with('-') || matches!(cmd.as_str(), "help" | "story" | "examples" | "explorer")
    {
        return Ok(found);
    }
    if !args.iter().any(|a| a.starts_with("-j") || a.starts_with("--j")) {
        return Ok(found);
    }
    let lenient = |name: &str| typescript || !crate::arguments::known(name);
    if cmd == "chain" || (typescript && args.iter().any(|a| a == "|")) {
        // Stages are separated by a lone "|". A chain's own options come
        // before the first stage name. TypeScript also accepts a bare
        // pipeline, whose first stage is the command itself.
        let mut start = 0;
        if cmd == "chain" {
            let mut end = args.len();
            start = scan("chain", args, 1, &mut end, false, &mut found)?;
        }
        while start < args.len() {
            let mut end = args[start..]
                .iter()
                .position(|a| a == "|")
                .map_or(args.len(), |n| start + n);
            let name = args[start].clone();
            scan(&name, args, start + 1, &mut end, lenient(&name), &mut found)?;
            start = end + 1;
        }
        return Ok(found);
    }
    let mut end = args.len();
    let mut next = scan(&cmd, args, 1, &mut end, lenient(&cmd), &mut found)?;
    if cmd == "multiplex" {
        if args.get(next).is_some_and(|a| a == "--") {
            next += 1;
        }
        if let Some(name) = args.get(next).cloned() {
            scan(&name, args, next + 1, &mut end, lenient(&name), &mut found)?;
        }
    }
    Ok(found)
}

/// Apply the switches of one command line. The smallest count wins and
/// zero means no limit.
pub fn extract(args: &mut Vec<String>, typescript: bool) -> Result<(), String> {
    if let Some(n) = collect(args, typescript)?.into_iter().filter(|&n| n > 0).min() {
        let _ = REQUEST.set(n);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip(words: &[&str], typescript: bool) -> Result<(Vec<String>, Vec<usize>), String> {
        let mut args: Vec<String> = words.iter().map(|s| s.to_string()).collect();
        let found = collect(&mut args, typescript)?;
        Ok((args, found))
    }

    #[test]
    fn every_spelling_is_removed() {
        for form in [
            &["-j", "3"][..],
            &["-j3"],
            &["-j=3"],
            &["--jobs", "3"],
            &["--jobs=3"],
            &["--j", "3"],
        ] {
            let mut words = vec!["grep"];
            words.extend_from_slice(form);
            words.extend(["-v", "{{x}} > 1", "file"]);
            let (args, found) = strip(&words, false).unwrap();
            assert_eq!(args, ["grep", "-v", "{{x}} > 1", "file"], "{form:?}");
            assert_eq!(found, [3]);
        }
    }

    #[test]
    fn option_values_and_operands_are_left_alone() {
        // The delimiter is the two characters "-j".
        let (args, found) = strip(&["fromsplit", "-d", "-j", "-k", "a,b"], false).unwrap();
        assert_eq!(args, ["fromsplit", "-d", "-j", "-k", "a,b"]);
        assert!(found.is_empty());
        // After the first positional word everything is an operand.
        let (args, found) = strip(&["sort", "-k", "x", "data", "-j", "2"], false).unwrap();
        assert_eq!(args.len(), 6);
        assert!(found.is_empty());
        // After "--" too.
        let (args, found) = strip(&["grep", "--", "-j", "2"], false).unwrap();
        assert_eq!(args.len(), 4);
        assert!(found.is_empty());
        // A longer word that only starts with the letter is not the switch.
        let (args, _) = strip(&["tocsv", "-k", "a", "--join"], false).unwrap();
        assert_eq!(args.len(), 4);
    }

    #[test]
    fn switches_follow_other_options() {
        let (args, found) =
            strip(&["collate", "-k", "team", "-a", "count", "-j", "2"], false).unwrap();
        assert_eq!(args, ["collate", "-k", "team", "-a", "count"]);
        assert_eq!(found, [2]);
        let (args, found) = strip(&["collate", "--mr-agg", "n", "a", "b", "c", "-j", "5"], false)
            .unwrap();
        assert_eq!(args.len(), 6);
        assert_eq!(found, [5]);
    }

    #[test]
    fn nested_commands_take_the_switch() {
        let (args, found) = strip(
            &[
                "chain", "-j", "4", "recs-grep", "-j", "2", "{{x}}", "|", "recs-sort", "--jobs=8",
                "-k", "x",
            ],
            false,
        )
        .unwrap();
        assert_eq!(
            args,
            ["chain", "recs-grep", "{{x}}", "|", "recs-sort", "-k", "x"]
        );
        assert_eq!(found, [4, 2, 8]);
        let (args, found) = strip(
            &["multiplex", "-k", "a", "--", "recs-collate", "-j", "2", "-a", "count"],
            false,
        )
        .unwrap();
        assert_eq!(
            args,
            ["multiplex", "-k", "a", "--", "recs-collate", "-a", "count"]
        );
        assert_eq!(found, [2]);
    }

    #[test]
    fn a_missing_or_malformed_count_is_an_error() {
        assert!(strip(&["grep", "-j"], false).is_err());
        assert!(strip(&["grep", "-j", "many", "1"], false).is_err());
        assert!(strip(&["grep", "--jobs=-1", "1"], false).is_err());
        let (_, found) = strip(&["grep", "-j", "0", "1"], false).unwrap();
        assert_eq!(found, [0]);
    }
}
