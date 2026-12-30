//! The public encoder rounds a binary64 value to 15 significant decimal
//! digits. For common exponents the exact scaled significand fits in u128.
//! Keep the general formatter for zero, subnormals and either extreme.
use super::PURE;

const POW5: [u64; 28] = {
    let mut powers = [1; 28];
    let mut i = 1;
    while i < powers.len() {
        powers[i] = powers[i - 1] * 5;
        i += 1;
    }
    powers
};

/// Exactly round |x| to digits * 10^(-scale), with 15 digits.
fn rounded(x: f64) -> Option<(u64, usize)> {
    let bits = x.to_bits();
    let exponent = ((bits >> 52) & 2047) as i32 - 1023;
    if !(-40..=49).contains(&exponent) {
        return None;
    }
    let mantissa = (bits & ((1 << 52) - 1)) | (1 << 52);
    // floor(log10(2^exponent)) over this range. A leading significand
    // in [1, 2) may cross one further power of ten. Check before rounding
    // so we never round twice. 5^27 fits u64 and all shifts are 3..=66.
    let mut scale = (14 - ((exponent * 78913) >> 18)) as usize;
    let mut shift = (52 - exponent) as usize - scale;
    let product = |s: usize| u128::from(mantissa) * u128::from(POW5[s]);
    let mut scaled = product(scale);
    const LIMIT: u64 = 1_000_000_000_000_000;
    if scaled >> shift >= u128::from(LIMIT) {
        scale = scale.checked_sub(1)?;
        shift += 1;
        scaled = product(scale);
    }
    let mut digits = (scaled >> shift) as u64;
    let remainder = scaled & ((1 << shift) - 1);
    let half = 1 << (shift - 1);
    digits += u64::from(remainder > half || (remainder == half && digits % 2 == 1));
    if digits == LIMIT {
        scale = scale.checked_sub(1)?;
        digits /= 10;
    }
    debug_assert!((LIMIT / 10..LIMIT).contains(&digits));
    Some((digits, scale))
}

/// Return exactly the same bytes as decimal_slow, without a heap buffer.
/// The widest result is sign + digit + point + 14 digits + "e-13".
pub(super) fn encode(x: f64, json: bool, buf: &mut [u8; 24]) -> Option<&str> {
    let (digits, scale) = rounded(x)?;
    let mut storage = itoa::Buffer::new();
    let text = storage.format(digits).trim_end_matches('0').as_bytes();
    let mut len = 0;
    let mut append = |s: &[u8]| {
        buf[len..len + s.len()].copy_from_slice(s);
        len += s.len();
    };
    if x.is_sign_negative() {
        append(b"-");
    }
    match scale {
        19.. => {
            append(&text[..1]);
            if text.len() > 1 {
                append(b".");
                append(&text[1..]);
            }
            let e = (scale - 14) as u8;
            append(&[b'e', b'-', b'0' + e / 10, b'0' + e % 10]);
        }
        15..=18 => {
            append(&b"0.000"[..scale - 13]);
            append(text);
        }
        _ => {
            let split = 15 - scale;
            if text.len() > split {
                append(&text[..split]);
                append(b".");
                append(&text[split..]);
            } else {
                append(text);
                append(&b"00000000000000"[..split - text.len()]);
                if json && !*PURE && x.fract() == 0. {
                    append(b".0");
                }
            }
        }
    }
    std::str::from_utf8(&buf[..len]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(x: f64) {
        for json in [false, true] {
            if let Some(s) = encode(x, json, &mut [0; 24]) {
                assert_eq!(s, super::super::decimal_slow(x, json), "{x:?} {json}");
            }
        }
    }

    #[test]
    fn boundary_and_random_rounding_matches_scientific_formatter() {
        for exponent in -40..=49 {
            let base = 2_f64.powi(exponent);
            assert_eq!((exponent * 78913) >> 18, base.log10().floor() as i32);
            assert!(rounded(base).is_some());
            for i in 0..=16 {
                check(f64::from_bits(base.to_bits() + i));
                check(-f64::from_bits(base.to_bits() - i));
            }
        }
        for power in -15..=16 {
            let x = 10_f64.powi(power);
            for i in 0..=64 {
                check(f64::from_bits(x.to_bits() + i));
                check(-f64::from_bits(x.to_bits() - i));
            }
        }
        // Exact halfway ties, both even and odd last retained digits.
        for n in 0..1000 {
            check(100_000_000_000_000.5 + n as f64);
            check(-100_000_000_000_000.5 - n as f64);
        }
        for x in [0., -0., f64::INFINITY, f64::NAN, f64::MIN_POSITIVE] {
            assert!(rounded(x).is_none());
        }
        let mut seed = 0x91ef_2c0b_246d_6729_u64;
        for i in 0..200_000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let fraction = seed & ((1 << 52) - 1);
            let sign = seed & (1 << 63);
            check(f64::from_bits(sign | ((983 + i % 90) << 52) | fraction));
        }
    }
}
