//! Tiny decimal codec for style values (CSS lengths, opacity, flex factors, colors).
//!
//! `core::fmt` float printing (Grisu + Dragon4 fallback, ~11 KB of wasm) and `str::parse::<f32>`
//! (Eisel-Lemire + big-decimal fallback + 10 KB power-of-five table) are built for shortest
//! round-trip output of arbitrary doubles. Style values only need a fixed number of decimals, so
//! this module formats with at most [`FRACTION_DIGITS`] fractional digits and parses plain
//! `[+-]digits[.digits][e[+-]digits]` decimals without either machinery.

/// Fractional digits kept by [`write_f64`] (1/1000 px is below any device pixel).
pub const FRACTION_DIGITS: u32 = 3;
const SCALE: f64 = 1000.0;

/// Appends `v` as a plain decimal: no exponent, at most 3 fractional digits, trailing zeros
/// trimmed (`12`, `0.5`, `-3.125`). Non-finite values print as `0`; magnitudes beyond `u64`
/// saturate.
pub fn write_f64(out: &mut String, v: f64) {
    if !v.is_finite() {
        out.push('0');
        return;
    }
    let scaled = (v.abs() * SCALE + 0.5) as u64; // saturating float->int cast
    if scaled == 0 {
        out.push('0');
        return;
    }
    if v < 0.0 {
        out.push('-');
    }
    write_u64(out, scaled / SCALE as u64);
    let mut frac = (scaled % SCALE as u64) as u32;
    if frac != 0 {
        out.push('.');
        let mut div = SCALE as u32 / 10;
        while frac != 0 {
            out.push((b'0' + (frac / div) as u8) as char);
            frac %= div;
            div /= 10;
        }
    }
}

#[inline]
pub fn write_f32(out: &mut String, v: f32) {
    write_f64(out, v as f64);
}

/// Appends the decimal digits of `n` without going through `core::fmt`.
pub fn write_u64(out: &mut String, mut n: u64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    // SAFETY: only ASCII digits were written.
    out.push_str(unsafe { core::str::from_utf8_unchecked(&buf[i..]) });
}

pub fn write_i64(out: &mut String, n: i64) {
    if n < 0 {
        out.push('-');
    }
    write_u64(out, n.unsigned_abs());
}

/// Parses `[+-]digits[.digits][(e|E)[+-]digits]` (either digit run may be empty, not both).
/// Rejects `inf`, `nan`, hex and surrounding whitespace. Keeps the first 19 significant digits,
/// which is exact for every value that survives a later `as f32`.
pub fn parse_f64(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut i = 0;
    let neg = match b.first() {
        Some(b'-') => {
            i = 1;
            true
        }
        Some(b'+') => {
            i = 1;
            false
        }
        _ => false,
    };
    let mut mant: u64 = 0;
    let mut exp: i32 = 0;
    let mut digits = 0u32;
    let mut seen = false;
    let mut frac = false;
    while i < b.len() {
        match b[i] {
            c @ b'0'..=b'9' => {
                seen = true;
                if digits < 19 {
                    mant = mant * 10 + (c - b'0') as u64;
                    if mant != 0 {
                        digits += 1;
                    }
                    if frac {
                        exp -= 1;
                    }
                } else if !frac {
                    exp += 1;
                }
            }
            b'.' if !frac => frac = true,
            _ => break,
        }
        i += 1;
    }
    if !seen {
        return None;
    }
    if i < b.len() {
        if b[i] | 0x20 != b'e' {
            return None;
        }
        i += 1;
        let eneg = match b.get(i) {
            Some(b'-') => {
                i += 1;
                true
            }
            Some(b'+') => {
                i += 1;
                false
            }
            _ => false,
        };
        if i == b.len() {
            return None;
        }
        let mut e: i32 = 0;
        for &c in &b[i..] {
            if !c.is_ascii_digit() {
                return None;
            }
            e = e.saturating_mul(10).saturating_add((c - b'0') as i32);
        }
        exp = exp.saturating_add(if eneg { -e } else { e });
    }
    let mut v = mant as f64;
    if exp < 0 {
        v /= pow10(exp.unsigned_abs());
    } else {
        v *= pow10(exp as u32);
    }
    Some(if neg { -v } else { v })
}

#[inline]
pub fn parse_f32(s: &str) -> Option<f32> {
    parse_f64(s).map(|v| v as f32)
}

fn pow10(mut e: u32) -> f64 {
    // Square-and-multiply over exact powers 10^1,10^2,10^4,..; saturates to inf/0 naturally.
    let mut r = 1.0f64;
    let mut p = 10.0f64;
    while e != 0 {
        if e & 1 != 0 {
            r *= p;
        }
        p *= p;
        e >>= 1;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(v: f64) -> String {
        let mut s = String::new();
        write_f64(&mut s, v);
        s
    }

    #[test]
    fn formats_fixed_point_trimmed() {
        assert_eq!(fmt(0.0), "0");
        assert_eq!(fmt(-0.0), "0");
        assert_eq!(fmt(12.0), "12");
        assert_eq!(fmt(0.5), "0.5");
        assert_eq!(fmt(-3.125), "-3.125");
        assert_eq!(fmt(1.0 / 3.0), "0.333");
        assert_eq!(fmt(0.9996), "1");
        assert_eq!(fmt(0.0004), "0");
        assert_eq!(fmt(-0.0004), "0");
        assert_eq!(fmt(0.05), "0.05");
        assert_eq!(fmt(100.25), "100.25");
        assert_eq!(fmt(f64::NAN), "0");
        assert_eq!(fmt(f64::INFINITY), "0");
        assert_eq!(fmt(1e30), "18446744073709551.615");
        assert_eq!(fmt(255.0 / 255.0), "1");
        assert_eq!(fmt(128.0 / 255.0), "0.502");
    }

    #[test]
    fn integers() {
        let mut s = String::new();
        write_i64(&mut s, i64::MIN);
        s.push(' ');
        write_u64(&mut s, 0);
        s.push(' ');
        write_i64(&mut s, 42);
        assert_eq!(s, "-9223372036854775808 0 42");
    }

    #[test]
    fn parses_plain_decimals_like_std() {
        for s in [
            "0", "1", "-1", "+2.5", ".5", "5.", "0.1", "16", "100.0", "-0.75", "1e3", "2.5E-2",
            "123456.789", "0.000001", "3.4028235e38", "00012", "1.17549435e-38",
            "12345678901234567890123", "0.1234567890123456789012",
        ] {
            let ours = parse_f32(s).unwrap();
            let std = s.parse::<f32>().unwrap();
            assert_eq!(ours.to_bits(), std.to_bits(), "{s}");
        }
    }

    #[test]
    fn rejects_non_plain_input() {
        for s in ["", "-", "+", ".", "e5", "1e", "1e+", "inf", "NaN", "1px", " 1", "1 ", "0x10", "1.2.3", "--1"] {
            assert_eq!(parse_f32(s), None, "{s:?}");
        }
    }

    #[test]
    fn roundtrips_style_values() {
        for v in [0.0f32, 1.0, 0.5, 12.25, 320.0, 0.125, 99.999, -8.0] {
            let mut s = String::new();
            write_f32(&mut s, v);
            assert_eq!(parse_f32(&s), Some(v), "{s}");
        }
    }
}
