//! Scalar validation for the layout matcher. Returning None restarts the
//! original decoder with the whole input. No partial result is observable.

/// Short, unescaped strings in the one-off compact parser.
#[inline]
pub(super) fn plain(bytes: &[u8]) -> Option<usize> {
    let text = &bytes[1..];
    for (i, &b) in text.iter().take(32).enumerate() {
        match b {
            b'"' => return Some(i + 2),
            b'\\' | 0..=31 => return None,
            128.. => break,
            _ => (),
        }
    }
    let end = memchr::memchr2(b'"', b'\\', text)?;
    if text[end] != b'"'
        || text[..end].iter().copied().min().is_some_and(|b| b < 32)
        || (!text[..end].is_ascii() && simdutf8::basic::from_utf8(&text[..end]).is_err())
    {
        return None;
    }
    Some(end + 2)
}

/// Length including both quotes. Only accept escapes that the public
/// encoder would produce verbatim. Other spellings use the ordinary decoder.
#[inline]
pub(super) fn string(bytes: &[u8]) -> Option<usize> {
    let mut rest = bytes.strip_prefix(b"\"")?;
    loop {
        let end = memchr::memchr2(b'"', b'\\', rest)?;
        let text = &rest[..end];
        if text.iter().copied().min().is_some_and(|b| b < 32)
            || (!text.is_ascii() && simdutf8::basic::from_utf8(text).is_err())
        {
            return None;
        }
        if rest[end] == b'"' {
            return Some(bytes.len() - rest.len() + end + 1);
        }
        rest = &rest[end + 1..];
        rest = match rest {
            [b'"' | b'\\' | b'n' | b'r' | b't' | b'b' | b'f', tail @ ..] => tail,
            [b'u', b'0', b'0', b'0', b'0'..=b'7' | b'b' | b'e' | b'f', tail @ ..]
            | [b'u', b'0', b'0', b'1', b'0'..=b'9' | b'a'..=b'f', tail @ ..] => tail,
            _ => return None,
        }
    }
}

#[inline]
fn digits(s: &[u8], i: &mut usize) -> Option<()> {
    let start = *i;
    while s.get(*i).is_some_and(u8::is_ascii_digit) {
        *i += 1;
    }
    (*i > start).then_some(())
}

/// Validate the entire number grammar before skipping any conversion.
/// Negative zero, wide integers and decimal tokens can change on output.
#[inline]
pub(super) fn number(s: &[u8]) -> Option<(usize, bool)> {
    let mut i = usize::from(s.first() == Some(&b'-'));
    let zero = s.get(i) == Some(&b'0');
    if zero {
        i += 1;
    } else {
        digits(s, &mut i)?;
    }
    let mut literal = i <= 15 && !(zero && i > 1);
    if s.get(i) == Some(&b'.') {
        literal = false;
        i += 1;
        digits(s, &mut i)?;
    }
    if matches!(s.get(i), Some(b'e' | b'E')) {
        literal = false;
        i += 1;
        i += usize::from(matches!(s.get(i), Some(b'+' | b'-')));
        digits(s, &mut i)?;
    }
    (i <= 128).then_some((i, literal))
}
