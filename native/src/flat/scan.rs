//! Bounded string and number validation for borrowed records. All custom
//! SIMD lives here. No padding, alignment or readable next line is assumed.
//! A failed scan restarts the ordinary decoder with the complete line.
#![deny(unsafe_op_in_unsafe_fn)]

#[inline]
pub(super) fn plain(bytes: &[u8]) -> Option<usize> {
    quoted::<false>(bytes)
}

#[inline]
pub(super) fn string(bytes: &[u8]) -> Option<usize> {
    quoted::<true>(bytes)
}

/// Length including both quotes. Only accept escapes the public encoder
/// writes verbatim. Escaped aliases and other spellings take the slow path.
#[inline]
fn quoted<const ESCAPES: bool>(bytes: &[u8]) -> Option<usize> {
    let text = bytes.strip_prefix(b"\"")?;
    // Short text can have a long suffix of unrelated fields. Check
    // the first word before dispatching to a vector implementation.
    // High bits flag non-ASCII. Subtracting 32 flags controls, and
    // subtracting one after XOR flags quote and backslash. No byte
    // before the first event can borrow, so its position is exact.
    let mut skip = 0;
    if let Some(word) = text.first_chunk::<8>() {
        const ONES: u64 = 0x0101_0101_0101_0101;
        let x = u64::from_le_bytes(*word);
        let mark = (x
            | x.wrapping_sub(32 * ONES)
            | (x ^ (34 * ONES)).wrapping_sub(ONES)
            | (x ^ (92 * ONES)).wrapping_sub(ONES))
            & (128 * ONES);
        if mark != 0 {
            let at = mark.trailing_zeros() as usize / 8;
            if word[at] == b'"' {
                return Some(at + 2);
            }
        } else {
            skip = 8;
        }
    }
    if text.len() >= 32 {
        #[cfg(all(target_arch = "x86_64", not(feature = "scalar-json")))]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: runtime detection covers all target features used.
            return unsafe { avx2::<ESCAPES>(text) };
        }
        #[cfg(all(target_arch = "aarch64", not(feature = "scalar-json")))]
        if std::arch::is_aarch64_feature_detected!("neon") {
            // SAFETY: runtime detection covers all target features used.
            return unsafe { neon::<ESCAPES>(text) };
        }
    }
    scalar::<ESCAPES>(text, skip, false)
}

#[inline]
fn escape(s: &[u8]) -> Option<usize> {
    match s {
        [_, b'"' | b'\\' | b'n' | b'r' | b't' | b'b' | b'f', ..] => Some(2),
        [_, b'u', b'0', b'0', b'0', b'0'..=b'7' | b'b' | b'e' | b'f', ..]
        | [_, b'u', b'0', b'0', b'1', b'0'..=b'9' | b'a'..=b'f', ..] => Some(6),
        _ => None,
    }
}

#[inline]
fn finish(text: &[u8], i: usize, high: bool) -> Option<usize> {
    if high {
        // One validation, even with many escapes. Ignore any bytes read
        // past the terminator in the final vector.
        simdutf8::basic::from_utf8(&text[..i]).ok()?;
    }
    Some(i + 2)
}

#[inline]
fn scalar<const ESCAPES: bool>(text: &[u8], mut i: usize, mut high: bool) -> Option<usize> {
    while let Some(&b) = text.get(i) {
        match b {
            b'"' => return finish(text, i, high),
            b'\\' if ESCAPES => {
                i += escape(&text[i..])?;
                continue;
            }
            0..=31 | b'\\' => return None,
            _ => high |= b >= 128,
        }
        i += 1;
    }
    None
}

#[cfg(all(target_arch = "x86_64", not(feature = "scalar-json")))]
#[target_feature(enable = "avx2")]
unsafe fn avx2<const ESCAPES: bool>(text: &[u8]) -> Option<usize> {
    use std::arch::x86_64::*;
    let space = _mm256_set1_epi8(32);
    // The low nibbles of quote and backslash differ. A table lookup plus
    // equality marks both, and also NUL (which is a forbidden control).
    let lookup = _mm256_broadcastsi128_si256(_mm_setr_epi8(
        0, 0, 34, 0, 0, 0, 0, 0, 0, 0, 0, 0, 92, 0, 0, 0,
    ));
    let punctuation = |v| _mm256_cmpeq_epi8(_mm256_shuffle_epi8(lookup, v), v);
    let mut i = 0;
    // Most large fields contain uninterrupted ASCII. Fold four vectors
    // before branching. Signed min also trips on any non-ASCII byte.
    for group in text.chunks_exact(128) {
        // The hardware stream prefetcher can lag on fields larger than
        // the last-level cache. Keep both cache lines of a future group
        // in flight, only after verifying an uninterrupted ASCII prefix.
        const AHEAD: usize = 3 * 1024;
        if i != 0 && text.len() - i >= AHEAD + 128 {
            // SAFETY: i starts on a complete 128-byte group. The
            // remaining length includes the entire future group too.
            unsafe {
                let ahead = text.as_ptr().add(i + AHEAD);
                _mm_prefetch(ahead.cast(), _MM_HINT_T0);
                _mm_prefetch(ahead.add(64).cast(), _MM_HINT_T0);
            }
        }
        let mut minimum = _mm256_set1_epi8(127);
        let mut mask = _mm256_setzero_si256();
        for block in group.chunks_exact(32) {
            // SAFETY: chunks_exact supplies exactly 32 initialized bytes
            // and loadu has no alignment requirement.
            let v = unsafe { _mm256_loadu_si256(block.as_ptr().cast()) };
            minimum = _mm256_min_epi8(minimum, v);
            mask = _mm256_or_si256(mask, punctuation(v));
        }
        let events = _mm256_or_si256(mask, _mm256_cmpgt_epi8(space, minimum));
        if _mm256_movemask_epi8(events) != 0 {
            break;
        }
        i += 128;
    }

    let mut high = false;
    while text.len() - i >= 32 {
        // SAFETY: i only advances over a full block or a checked escape.
        // The loop condition guarantees all 32 bytes are inside text.
        let v = unsafe { _mm256_loadu_si256(text.as_ptr().add(i).cast()) };
        let limit = _mm256_set1_epi8(31);
        let controls = _mm256_cmpeq_epi8(_mm256_max_epu8(v, limit), limit);
        let events = _mm256_or_si256(controls, punctuation(v));
        let mut bits = _mm256_movemask_epi8(events) as u32 as u64;
        high |= _mm256_movemask_epi8(v) != 0;
        let mut advance = 32;
        while bits != 0 {
            let at = bits.trailing_zeros() as usize;
            let pos = i + at;
            match text[pos] {
                b'"' => return finish(text, pos, high),
                b'\\' if ESCAPES => {
                    // Skip a quoted quote or backslash, including when
                    // the escape straddles the vector boundary. at + 6
                    // is at most 37, hence the widened mask.
                    let next = at + escape(&text[pos..])?;
                    bits &= u64::MAX << next;
                    advance = advance.max(next);
                }
                _ => return None,
            }
        }
        i += advance;
    }
    scalar::<ESCAPES>(text, i, high)
}

#[cfg(all(target_arch = "aarch64", not(feature = "scalar-json")))]
#[target_feature(enable = "neon")]
unsafe fn neon<const ESCAPES: bool>(text: &[u8]) -> Option<usize> {
    use std::arch::aarch64::*;
    let mut i = 0;
    let mut high = false;
    for block in text.chunks_exact(16) {
        // SAFETY: every block is a complete unaligned 16-byte load.
        let v = unsafe { vld1q_u8(block.as_ptr()) };
        let punctuation = vorrq_u8(vceqq_u8(v, vdupq_n_u8(34)), vceqq_u8(v, vdupq_n_u8(92)));
        let events = vorrq_u8(punctuation, vcltq_u8(v, vdupq_n_u8(32)));
        if vmaxvq_u8(events) != 0 {
            break;
        }
        high |= vmaxvq_u8(v) >= 128;
        i += 16;
    }
    scalar::<ESCAPES>(text, i, high)
}

/// Only called for validated integer slots of at most fifteen digits.
/// The bound rules out overflow and the syntax check rules out non-ASCII.
#[inline]
pub(super) fn integer(raw: &[u8]) -> i64 {
    let negative = raw[0] == b'-';
    let mut n = 0;
    for b in &raw[usize::from(negative)..] {
        n = n * 10 + i64::from(b - b'0');
    }
    if negative {
        -n
    } else {
        n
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

/// Compact objects accept only exactly printable integers. Let the caller
/// check the following delimiter, which also rejects floats and exponents.
#[inline]
pub(super) fn plain_integer(s: &[u8]) -> Option<usize> {
    let start = usize::from(s[0] == b'-');
    if s.get(start) == Some(&b'0') {
        return (start == 0).then_some(1);
    }
    let mut end = start;
    digits(s, &mut end)?;
    (end - start <= 15).then_some(end)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn compare(input: &[u8]) {
        let body = &input[1..];
        assert_eq!(string(input), scalar::<true>(body, 0, false), "{input:?}");
        assert_eq!(plain(input), scalar::<false>(body, 0, false), "{input:?}");
    }

    #[test]
    fn vector_boundaries_and_all_bytes() {
        for start in 0..160 {
            let mut prefix = vec![b'a'; start + 1];
            prefix[0] = b'"';
            for b in 0..=255 {
                let mut line = prefix.clone();
                line.push(b);
                line.extend_from_slice(b"abc\"\xff");
                compare(&line);
                line.extend_from_slice(&[0; 160]);
                compare(&line);
            }
            for end in [
                b"\\\\\"".as_slice(),
                b"\\\"\"",
                b"\\u0000\"",
                b"\\u001f",
                b"\\u001f\"",
                b"\\u00",
                b"\xf0\x9f\x8c\x99\"",
                b"\xed\xa0\x80\"",
                b"\xc2\"",
                b"\\n\\t\\u001b\\r\\\\\\\"\"",
            ] {
                let mut line = prefix.clone();
                line.extend_from_slice(end);
                compare(&line);
                line.extend_from_slice(&[b'x'; 180]);
                compare(&line);
            }
        }
    }

    #[test]
    fn unaligned_long_inputs_and_short_tails() {
        let mut data = vec![b'x'; 4096];
        for offset in 0..64 {
            data[offset] = b'"';
            for tail in 0..129 {
                let end = data.len() - tail;
                compare(&data[offset..end]);
                data[end - 1] = b'"';
                compare(&data[offset..end]);
                data[end - 1] = b'x';
            }
        }
    }
}
