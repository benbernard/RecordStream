//! A full repaint is only necessary on entry, explicit refresh or resize.
//! Never write raw input, error text or ANSI sequences from a stage to the TTY.
use super::*;
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{DisableBracketedPaste, EnableBracketedPaste},
    execute, queue,
    style::{Color, Print, ResetColor, SetForegroundColor},
    terminal::{
        self, BeginSynchronizedUpdate, Clear, ClearType, DisableLineWrap, EnableLineWrap,
        EndSynchronizedUpdate, EnterAlternateScreen, LeaveAlternateScreen,
    },
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub fn clean(value: &str) -> String {
    let mut line = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for ch in chars.by_ref() {
                if ('@'..='~').contains(&ch) {
                    break;
                }
            }
        } else if c == '\t' {
            line.push_str("  ");
        } else if c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
            line.push(' ');
        } else {
            line.push(c);
        }
    }
    line
}

pub fn width(value: &str) -> usize {
    UnicodeWidthStr::width(value)
}

pub fn slice(value: &str, start: usize, w: usize) -> String {
    if w == 0 {
        return String::new();
    }
    let mut col = 0usize;
    let mut result = String::new();
    for g in value.graphemes(true) {
        let next = col + width(g);
        if next > start.saturating_add(w) {
            break;
        }
        if col >= start {
            result.push_str(g);
        } else if next > start {
            result.push_str(&" ".repeat(next - start));
        }
        col = next;
    }
    result
}

pub fn pad(value: &str, w: usize) -> String {
    let value = clean(value);
    let mut value = if width(&value) > w && w > 0 {
        format!("{}…", slice(&value, 0, w - 1))
    } else {
        slice(&value, 0, w)
    };
    value.push_str(&" ".repeat(w.saturating_sub(width(&value))));
    value
}

pub fn wrap(value: &str, w: usize) -> Vec<String> {
    let mut rows = vec![];
    let w = w.max(2);
    for line in value.lines() {
        let mut buf = String::new();
        let mut n = 0;
        for word in clean(line).split_whitespace() {
            if n > 0 && n + 1 + width(word) > w {
                rows.push(std::mem::take(&mut buf));
                n = 0;
            }
            if n > 0 {
                buf.push(' ');
                n += 1;
            }
            for g in word.graphemes(true) {
                if n + width(g) > w {
                    rows.push(std::mem::take(&mut buf));
                    n = 0;
                }
                buf.push_str(g);
                n += width(g);
            }
        }
        rows.push(buf);
    }
    rows
}

// Unlike help paragraphs, notices can contain paths with significant spaces.
// Prefer a break between components and keep the final filename together.
pub fn notice(value: &str, w: usize) -> Vec<String> {
    let value = clean(value);
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut used = 0;
    for part in value.split_inclusive(['/', '\\']) {
        if used > 0 && used + width(part) > w {
            lines.push(std::mem::take(&mut line));
            used = 0;
        }
        for g in part.graphemes(true) {
            if used + width(g) > w {
                // A long component can be a sentence. Carry its final word
                // and the preceding spaces together. Spaces at the end of
                // a terminal row disappear on capture or copy.
                let split = line
                    .rfind(' ')
                    .map(|i| line[..i].trim_end_matches(' ').len())
                    .filter(|&i| i > 0 && width(&line[i..]) + width(g) <= w)
                    .unwrap_or(line.len());
                let carry = line.split_off(split);
                lines.push(std::mem::replace(&mut line, carry));
                used = width(&line);
            }
            line.push_str(g);
            used += width(g);
        }
    }
    lines.push(line);
    lines
}

#[derive(Default)]
pub struct Screen {
    previous: Vec<String>,
    size: (usize, usize),
    active: bool,
}

impl Screen {
    pub fn enter() -> io::Result<Self> {
        let mut screen = Self::default();
        screen.resume()?;
        Ok(screen)
    }
    fn resume(&mut self) -> io::Result<()> {
        terminal::enable_raw_mode()?;
        self.active = true;
        self.previous.clear();
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            DisableLineWrap,
            EnableBracketedPaste,
            Hide
        )
    }
    fn leave(&mut self) {
        if self.active {
            let _ = execute!(
                io::stdout(),
                EndSynchronizedUpdate,
                ResetColor,
                Show,
                DisableBracketedPaste,
                EnableLineWrap,
                LeaveAlternateScreen
            );
            let _ = terminal::disable_raw_mode();
            self.active = false;
        }
    }
    pub fn editor(&mut self, file: &Path) -> io::Result<String> {
        let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vim".to_owned());
        let args = if Path::new(&editor).is_file() {
            vec![editor]
        } else {
            command::words(&editor)?
        };
        let Some((name, args)) = args.split_first() else {
            return Err(io::Error::other("Empty $EDITOR"));
        };
        self.leave();
        let status = std::process::Command::new(name)
            .args(args)
            .arg(file)
            .status();
        self.resume()?;
        let status = status?;
        Ok(if status.success() {
            "Returned from editor · original data unchanged".into()
        } else {
            format!("Editor exited with {status}")
        })
    }
    pub fn draw(&mut self, view: &mut View) -> io::Result<()> {
        let (cols, rows) = terminal::size()?;
        let size = (cols as usize, rows as usize);
        if size.0 == 0 || size.1 == 0 {
            return Ok(());
        }
        let full = view.redraw || self.size != size || self.previous.is_empty();
        view.redraw = false;
        view.width = size.0;
        view.height = size.1;
        if self.size != size {
            // At End, growing the terminal can expose rows above the old
            // page. Read those before painting the first enlarged frame.
            view.sync_page();
        }
        self.size = size;
        let mut lines = if cols < 38 || rows < 9 {
            vec!["recs explorer".into(), "Resize to 80 × 24 or larger".into()]
        } else {
            view.rows(size.0, size.1)
        };
        lines.resize(size.1, String::new());
        let mut out = io::stdout().lock();
        queue!(out, BeginSynchronizedUpdate)?;
        if full {
            queue!(out, Clear(ClearType::All))?;
        }
        for (i, row) in lines.iter_mut().enumerate() {
            *row = slice(&clean(row), 0, size.0).trim_end().to_owned();
            if !full && self.previous.get(i) == Some(row) {
                continue;
            }
            let color = if row.contains("ERROR") || row.starts_with(" Error") {
                Color::Red
            } else if i == 0 || i == 1 {
                Color::Cyan
            } else if i == size.1 - 1 || row.starts_with(" ›") || row.starts_with(" ▸") {
                Color::Yellow
            } else if i == size.1 - 2 {
                Color::DarkCyan
            } else {
                Color::Reset
            };
            queue!(
                out,
                MoveTo(0, i as u16),
                Clear(ClearType::CurrentLine),
                SetForegroundColor(color),
                Print(row.as_str())
            )?;
        }
        queue!(out, ResetColor, EndSynchronizedUpdate)?;
        out.flush()?;
        self.previous = lines;
        Ok(())
    }
}
impl Drop for Screen {
    fn drop(&mut self) {
        self.leave()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_keep_words_and_path_spaces() {
        let s = "Use this file separately.";
        assert_eq!(notice(s, 17), ["Use this file", " separately."]);
        let s = "Saved to /tmp/東京 data  files/a long filename.txt";
        for size in 3..50 {
            let lines = notice(s, size);
            assert_eq!(lines.concat(), s);
            assert!(lines.iter().all(|line| width(line) <= size));
        }
    }

    #[test]
    fn unicode_windows_respect_terminal_cells() {
        assert_eq!(slice("東京 abc", 1, 4), " 京 ");
        assert_eq!(pad("東京", 5), "東京 ");
        assert_eq!(slice("e\u{301}🇫🇷!", 0, 3), "e\u{301}🇫🇷");
        assert_eq!(slice("👩‍💻中", 0, 2), "👩‍💻");
        assert_eq!(clean("\x1b[31mHi\x1b[0m\r\n"), "Hi  ");
        assert!(!clean("\x1b]52;c;dGVzdA==\x07").contains(char::is_control));
    }
}
