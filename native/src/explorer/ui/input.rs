//! Preserve Escape boundaries when the PTY batches input. In particular,
//! ESC ESC must leave insert mode *and* dismiss the form, and ESC ESC [ F
//! must cancel a dialog and then deliver End. Crossterm 0.29's Unix parser
//! merges a pair of ESC bytes, losing one and corrupting the next key.
use super::*;
use event::Event;

#[derive(Default)]
pub(super) struct Input {
    #[cfg(unix)]
    bytes: Vec<u8>,
    #[cfg(unix)]
    at: usize,
}

#[cfg(not(unix))]
impl Input {
    pub fn next(&mut self, timeout: Duration, _size: (usize, usize)) -> io::Result<Option<Event>> {
        if event::poll(timeout)? {
            event::read().map(Some)
        } else {
            Ok(None)
        }
    }
}

#[cfg(unix)]
impl Input {
    pub fn next(&mut self, timeout: Duration, size: (usize, usize)) -> io::Result<Option<Event>> {
        use rustix::event::{poll, PollFd, PollFlags, Timespec};
        let stdin = io::stdin();
        let mut fds = [PollFd::new(&stdin, PollFlags::IN)];
        loop {
            let pending = &self.bytes[self.at..];
            if let Some((key, n)) = decode(pending) {
                self.at += n;
                return Ok(Some(key));
            }
            if !timeout.is_zero() {
                let (w, h) = crossterm::terminal::size()?;
                if size != (w as usize, h as usize) {
                    return Ok(Some(Event::Resize(w, h)));
                }
            }
            let wait = if !pending.is_empty() {
                timeout.min(Duration::from_millis(24))
            } else {
                timeout
            };
            let wait = Timespec::try_from(wait).unwrap();
            match poll(&mut fds, Some(&wait)) {
                Ok(0) => {
                    if !timeout.is_zero()
                        && pending.first() == Some(&27)
                        && !pending.starts_with(PASTE)
                    {
                        self.at += 1;
                        return Ok(Some(Event::Key(K::Esc.into())));
                    }
                    return Ok(None);
                }
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => return Err(e.into()),
                Ok(_) => {}
            }
            if self.at != 0 {
                self.bytes.drain(..self.at);
                self.at = 0;
            }
            let mut buf = [0u8; 8192];
            let n = match rustix::io::read(&stdin, &mut buf) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "Terminal closed",
                    ))
                }
                Ok(n) => n,
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => return Err(e.into()),
            };
            self.bytes.extend_from_slice(&buf[..n]);
        }
    }
}

#[cfg(unix)]
const PASTE: &[u8] = b"\x1b[200~";
#[cfg(unix)]
fn decode(bytes: &[u8]) -> Option<(Event, usize)> {
    let first = *bytes.first()?;
    let key = |k: K, n| Some((Event::Key(k.into()), n));
    match first {
        27 if bytes.starts_with(PASTE) => {
            let end = b"\x1b[201~";
            let text = &bytes[PASTE.len()..];
            let n = memchr::memmem::find(text, end)?;
            Some((
                Event::Paste(String::from_utf8_lossy(&text[..n]).into_owned()),
                PASTE.len() + n + end.len(),
            ))
        }
        27 => match *bytes.get(1)? {
            b'[' | b'O' => {
                let end = bytes[2..].iter().position(|c| (0x40..=0x7e).contains(c))? + 2;
                let seq = &bytes[2..=end];
                let code = match seq {
                    b"A" => K::Up,
                    b"B" => K::Down,
                    b"C" => K::Right,
                    b"D" => K::Left,
                    b"H" | b"1~" | b"7~" => K::Home,
                    b"F" | b"4~" | b"8~" => K::End,
                    b"3~" => K::Delete,
                    b"5~" => K::PageUp,
                    b"6~" => K::PageDown,
                    b"Z" => K::BackTab,
                    _ => K::Null,
                };
                key(code, end + 1)
            }
            c @ (b'f' | b'b') => Some((
                Event::Key(KeyEvent::new(K::Char(c.into()), KeyModifiers::ALT)),
                2,
            )),
            _ => key(K::Esc, 1),
        },
        b'\r' | b'\n' => key(K::Enter, 1),
        b'\t' => key(K::Tab, 1),
        8 | 127 => key(K::Backspace, 1),
        1..=26 => Some((
            Event::Key(KeyEvent::new(
                K::Char((first + 96).into()),
                KeyModifiers::CONTROL,
            )),
            1,
        )),
        0..=31 => key(K::Null, 1),
        _ => {
            let n = match first {
                32..=126 => 1,
                0xc2..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf4 => 4,
                _ => 1,
            };
            let c = std::str::from_utf8(bytes.get(..n)?)
                .ok()
                .and_then(|s| s.chars().next())
                .unwrap_or('�');
            key(K::Char(c), if c == '�' && first != 0xef { 1 } else { n })
        }
    }
}

#[cfg(all(unix, test))]
mod tests {
    use super::*;
    #[test]
    fn keys_do_not_steal_each_others_escape() {
        let mut bytes = &b"\x1b\x1b\x1b[F\x1b[A"[..];
        for code in [K::Esc, K::Esc, K::End, K::Up] {
            let (event, n) = decode(bytes).unwrap();
            assert_eq!(event, Event::Key(code.into()));
            bytes = &bytes[n..];
        }
        assert!(bytes.is_empty());
        assert!(decode(b"\x1b[").is_none());
        assert!(decode(&[0xe6, 0x9d]).is_none());
        assert_eq!(decode("東A".as_bytes()).unwrap().1, 3);
        assert_eq!(
            decode(b"\x1b[200~A|\nq\x1b[201~").unwrap().0,
            Event::Paste("A|\nq".into())
        );
    }
}
