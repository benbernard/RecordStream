//! Public scalar tokens shared by learned layouts and changing-key records.
//! Only a projected field or a number needing conversion requires a Value.
use super::{scan, FieldText};
use crate::value::Value;

#[derive(Clone, Copy, Default)]
pub(super) enum Kind {
    String,
    // An exactly printable small integer. Wider integers, -0 and all
    // decimals need the selected backend's numeric policy on output.
    Integer,
    Number,
    Bool,
    #[default]
    Null,
}

#[inline]
pub(super) fn scalar(s: &[u8]) -> Option<(usize, Kind)> {
    Some(match *s.first()? {
        b'"' => (scan::string(s)?, Kind::String),
        b't' if s.starts_with(b"true") => (4, Kind::Bool),
        b'f' if s.starts_with(b"false") => (5, Kind::Bool),
        b'n' if s.starts_with(b"null") => (4, Kind::Null),
        _ => {
            let (size, copy) = scan::number(s)?;
            (size, if copy { Kind::Integer } else { Kind::Number })
        }
    })
}

fn typescript() -> bool {
    crate::value::TYPESCRIPT.get().copied().unwrap_or_default()
}

impl Kind {
    pub(super) fn verbatim(self) -> bool {
        !matches!(self, Self::Number)
    }

    #[inline]
    pub(super) fn read(self, raw: &[u8], fast: bool) -> Option<Value> {
        Some(match self {
            Self::Integer => scan::integer(raw).into(),
            Self::Number => crate::json::number_token(raw, fast)?,
            Self::String if memchr::memchr(b'\\', raw).is_none() => {
                std::str::from_utf8(&raw[1..raw.len() - 1]).ok()?.into()
            }
            Self::String => Value::String(sonic_rs::from_slice(raw).ok()?),
            Self::Bool => (raw.len() == 4).into(),
            Self::Null => Value::Null,
        })
    }

    pub(super) fn text(self, raw: &[u8], fast: bool) -> Option<FieldText<'_>> {
        let bytes = match self {
            Self::String => return Some(FieldText::JsonString(&raw[1..raw.len() - 1])),
            Self::Integer => raw,
            Self::Bool if raw.len() == 4 => b"1",
            Self::Bool => b"0",
            Self::Null => &[][..],
            // A cell shows a number as the input wrote it.
            Self::Number if !fast && !typescript() => raw,
            Self::Number => {
                let s = self.read(raw, fast)?.text();
                return Some(FieldText::Unquoted(s.into_bytes().into()));
            }
        };
        Some(FieldText::Unquoted(bytes.into()))
    }

    #[inline]
    pub(super) fn write(self, raw: &[u8], fast: bool, out: &mut Vec<u8>) -> Option<()> {
        // A number no command changed is printed as the input wrote it:
        // 1.50, 1E3 and -0 stay as they are. Perl 4.0.25 respelled them.
        if self.verbatim() || fast || !typescript() {
            out.extend_from_slice(raw);
        } else if let Some(bytes) = crate::value::short::literal(raw, &mut [0; 24]) {
            out.extend_from_slice(bytes);
        } else {
            crate::json::number_token(raw, false)?.write(out).ok()?;
        }
        Some(())
    }
}
