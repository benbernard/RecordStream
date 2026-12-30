//! Editor motions use scalar offsets rather than byte offsets so no edit
//! can leave half a UTF-8 code point in a pipeline argument.
use super::model::text;
use serde_json::{json, Value as V};

fn class(c: char) -> &'static str {
    if c.is_whitespace() {
        "space"
    } else if c.is_ascii_alphanumeric() || c == '_' {
        "word"
    } else {
        "punct"
    }
}
pub fn initial(n: usize) -> V {
    json!({"mode":"insert","cursorOffset":n,"pending":null})
}
fn find(s: &[char], p: usize, forward: bool, c: char) -> Option<usize> {
    if forward {
        (p + 1..s.len()).find(|&i| s[i] == c)
    } else {
        (0..p.min(s.len())).rev().find(|&i| s[i] == c)
    }
}
fn motion(s: &[char], p: usize, key: &str) -> usize {
    let n = s.len();
    let p = p.min(n);
    let mut i = p;
    let big = matches!(key, "W" | "B");
    let same = |a: char, b: char| {
        if big {
            a.is_whitespace() == b.is_whitespace()
        } else {
            class(a) == class(b)
        }
    };
    match key {
        "0" => 0,
        "$" => n,
        "h" => p.saturating_sub(1),
        "l" => (p + 1).min(n),
        "w" | "W" => {
            while i < n && same(s[p], s[i]) {
                i += 1;
            }
            while i < n && s[i].is_whitespace() {
                i += 1;
            }
            i
        }
        "b" | "B" => {
            if i == 0 {
                return 0;
            }
            i -= 1;
            while i > 0 && s[i].is_whitespace() {
                i -= 1;
            }
            while i > 0 && same(s[i - 1], s[i]) {
                i -= 1;
            }
            i
        }
        "e" => {
            if p + 1 >= n {
                return n.saturating_sub(1);
            }
            i += 1;
            while i < n && s[i].is_whitespace() {
                i += 1;
            }
            while i + 1 < n && same(s[i], s[i + 1]) {
                i += 1;
            }
            i.min(n - 1)
        }
        "ge" => {
            if p == 0 {
                return 0;
            }
            i -= 1;
            while i > 0 && s[i].is_whitespace() {
                i -= 1;
            }
            if i == p - 1 && p < n && !s[p].is_whitespace() {
                while i > 0 && same(s[i - 1], s[i]) {
                    i -= 1;
                }
                i = i.saturating_sub(1);
                while i > 0 && s[i].is_whitespace() {
                    i -= 1;
                }
            }
            i
        }
        _ => p,
    }
}
pub fn process(input: &str, key: &V, mut state: V, value: &str) -> V {
    let mut s: Vec<char> = value.chars().collect();
    let mut insert = state["mode"] == "insert";
    let n = s.len();
    let mut p = (state["cursorOffset"].as_u64().unwrap_or_default() as usize).min(n);
    let ctrl = key["ctrl"] == true;
    let mut pass = key["tab"] == true
        || key["upArrow"] == true
        || key["downArrow"] == true
        || ctrl && input == "c";
    let submitted = key["return"] == true;
    let mut escaped = false;
    let pending = text(&state["pending"]["kind"]).to_owned();
    if !pass && !submitted {
        state["pending"] = V::Null;
        if key["escape"] == true {
            if insert {
                state["lastInsertOffset"] = p.into();
                insert = false;
                p = p.saturating_sub(1);
            } else {
                escaped = pending.is_empty()
            }
        } else if insert {
            if ctrl {
                match input {
                    "u" => {
                        s.clear();
                        p = 0
                    }
                    "k" => s.truncate(p),
                    "w" => {
                        let from = motion(&s, p, "b");
                        s.drain(from..p);
                        p = from
                    }
                    "a" => p = 0,
                    "e" => p = n,
                    "h" if p > 0 => {
                        p -= 1;
                        s.remove(p);
                    }
                    "d" if p < n => {
                        s.remove(p);
                    }
                    "t" if p >= 2 => s.swap(p - 1, p - 2),
                    "l" => pass = true,
                    _ => {}
                }
            } else if key["meta"] == true {
                p = motion(
                    &s,
                    p,
                    if input == "f" {
                        "w"
                    } else if input == "b" {
                        "b"
                    } else {
                        ""
                    },
                )
            } else if key["leftArrow"] == true {
                p = p.saturating_sub(1)
            } else if key["rightArrow"] == true {
                p = (p + 1).min(n)
            } else if key["backspace"] == true || key["delete"] == true {
                if p > 0 {
                    p -= 1;
                    s.remove(p);
                }
            } else {
                s.splice(p..p, input.chars());
                p += input.chars().count();
            }
        } else {
            let cmd = if key["leftArrow"] == true {
                "h"
            } else if key["rightArrow"] == true {
                "l"
            } else {
                input
            };
            match pending.as_str() {
                "r" => {
                    if p < n && !input.is_empty() {
                        s.splice(p..p + 1, input.chars());
                    }
                }
                "g" => match cmd {
                    "e" => p = motion(&s, p, "ge"),
                    "i" => {
                        insert = true;
                        p = state["lastInsertOffset"].as_u64().unwrap_or(n as u64) as usize;
                    }
                    _ => {}
                },
                "c" | "d" => {
                    if cmd == pending {
                        s.clear();
                        p = 0;
                        insert = cmd == "c";
                    } else if matches!(cmd, "f" | "t" | "F" | "T") {
                        state["pending"] = json!({"kind":format!("{pending}{cmd}")});
                    } else {
                        let mut end = motion(&s, p, cmd);
                        if cmd == "e" && p < n {
                            end += 1;
                        }
                        if p != end {
                            s.drain(p.min(end)..p.max(end));
                            p = p.min(end);
                            insert = pending == "c";
                        }
                    }
                }
                "" if !matches!(cmd, ";" | ",") => match cmd {
                    "w" | "b" | "W" | "B" | "h" | "l" | "0" | "$" | "e" => p = motion(&s, p, cmd),
                    "i" | "I" | "a" | "A" => {
                        insert = true;
                        p = match cmd {
                            "I" => 0,
                            "A" => n,
                            "a" => p + 1,
                            _ => p,
                        };
                    }
                    "x" | "s" => {
                        if p < n {
                            s.remove(p);
                        }
                        insert = cmd == "s";
                    }
                    "S" => {
                        s.clear();
                        p = 0;
                        insert = true;
                    }
                    "C" | "D" => {
                        s.truncate(p);
                        insert = cmd == "C";
                    }
                    "~" if p < n => {
                        let c = s[p];
                        s[p] = if c.is_uppercase() {
                            c.to_lowercase().next().unwrap()
                        } else {
                            c.to_uppercase().next().unwrap()
                        };
                        p += 1;
                    }
                    "c" | "d" | "f" | "t" | "F" | "T" | "g" | "r" => {
                        state["pending"] = json!({"kind":cmd})
                    }
                    _ => {}
                },
                _ => {
                    let repeat = pending.is_empty();
                    let last = &state["lastFind"];
                    let forward = if repeat {
                        (last["dir"] == "forward") ^ (cmd == ",")
                    } else {
                        pending.ends_with(['f', 't'])
                    };
                    let inclusive = if repeat {
                        last["inclusive"] == true
                    } else {
                        pending.ends_with(['F', 'f'])
                    };
                    let c = if repeat { text(&last["char"]) } else { input }
                        .chars()
                        .next();
                    let start = if repeat && !inclusive {
                        if forward {
                            p + 1
                        } else {
                            p.saturating_sub(1)
                        }
                    } else {
                        p
                    };
                    if let Some(i) = c.and_then(|c| find(&s, start, forward, c)) {
                        if !repeat {
                            state["lastFind"] = json!({"dir":if forward{"forward"}else{"backward"},"inclusive":inclusive,"char":input});
                        }
                        let end = if forward {
                            i - usize::from(!inclusive)
                        } else {
                            i + usize::from(!inclusive)
                        };
                        if pending.len() == 2 {
                            if forward {
                                s.drain(p..=end);
                            } else {
                                s.drain(end..p);
                                p = end;
                            }
                            insert = pending.starts_with('c');
                        } else {
                            p = end;
                        }
                    }
                }
            }
        }
    }
    state["mode"] = json!(if insert { "insert" } else { "normal" });
    state["cursorOffset"] = p.min(s.len().saturating_sub(usize::from(!insert))).into();
    json!({"state":state,"value":s.into_iter().collect::<String>(),"escaped":escaped,"submitted":submitted,"passThrough":pass})
}
#[cfg(test)]
pub fn api(m: &str, q: &V) -> V {
    let chars: Vec<_> = text(&q[0]).chars().collect();
    let pos = q[1].as_u64().unwrap_or_default() as usize;
    match m {
        "class" => json!(class(chars.first().copied().unwrap_or_default())),
        "initial" => initial(q[0].as_u64().unwrap_or_default() as usize),
        "input" => process(text(&q[0]), &q[1], q[2].clone(), text(&q[3])),
        "f" | "F" => json!(
            find(&chars, pos, m == "f", text(&q[2]).chars().next().unwrap())
                .map_or(-1, |i| i as i64)
        ),
        _ => json!(motion(&chars, pos, m)),
    }
}
