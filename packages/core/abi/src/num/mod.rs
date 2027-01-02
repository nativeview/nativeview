//! Fixed-point decimal codec for style values (CSS lengths, opacity, flex factors, colors).
//!
//! `core::fmt` float printing (Grisu + Dragon4 fallback, ~11 KB of wasm) and `str::parse::<f32>`
//! (Eisel-Lemire + big-decimal fallback + a 10 KB power-of-five table) exist to round-trip
//! arbitrary doubles. Style values need neither, so every float that crosses a text boundary in
//! wasm-linked code goes through this module instead (docs/UPSTREAM.md, "Rust std on wasm32").
//!
//! # Formatting spec (`write_f32` / `write_f64`)
//!
//! This is the CSS number format of the whole engine; any other implementation (e.g. a JS
//! CommandBuffer interpreter) must reproduce it byte for byte:
//!
//! 1. `f32` inputs are widened to `f64` exactly; all arithmetic below is IEEE-754 binary64.
//! 2. A non-finite `v` (NaN, ±inf) prints `0`.
//! 3. `n = min(floor(|v| * 1000 + 0.5), 2^53)` — round half up on the magnitude to a multiple of
//!    1/1000 (one rounding of the product, then one of the sum, as in JS
//!    `Math.min(Math.floor(Math.abs(v) * 1000 + 0.5), 2 ** 53)`).
//! 4. `n == 0` prints `0` (so `-0.0` and `-0.0004` print `0`, never `-0`).
//! 5. Otherwise: `-` if `v < 0`, then the decimal digits of `n / 1000` (integer division, no
//!    leading zeros), then — only if `n % 1000 != 0` — `.` and the three digits of `n % 1000`
//!    with trailing zeros removed. Never an exponent, never a `+`.
//!
//! Examples: `12` → `12`, `0.5` → `0.5`, `-3.125` → `-3.125`, `1/3` → `0.333`, `0.9996` → `1`,
//! `128/255` → `0.502`, `1e300` → `9007199254740.992`.
//!
//! # Parsing spec (`parse_f32` / `parse_f64`)
//!
//! Grammar (ASCII only, no surrounding whitespace): `[+-]? (D+ ('.' D*)? | '.' D+) ([eE] [+-]? D+)?`
//! with `D = [0-9]`. Everything else — `inf`, `nan`, hex, `_`, units, a lone sign or dot — is
//! rejected with `None`, as is a result that overflows to ±inf. The sign is kept on zero (`-0`
//! parses to `-0.0`, like std).
//!
//! The first 19 significant digits are accumulated into a `u64` mantissa `m` and the decimal
//! exponent adjusted for the rest. When `m <= 2^53` and the exponent is within ±22 the result is a
//! single correctly rounded IEEE operation (`m * 10^e` or `m / 10^e`, both operands exact —
//! Clinger's fast path; exponents up to 37 are first folded into the mantissa while it stays
//! `<= 2^53`), i.e. **bit-identical to `str::parse::<f64>`**. `parse_f32` first tries
//! the same fast path in binary32 (`m <= 2^24`, exponent within ±10), which is bit-identical to
//! `str::parse::<f32>` and covers every style literal up to 7 significant digits; otherwise it
//! rounds the `f64` result. Outside the fast paths the result is within a few ULP of std.

/// Single-source `const fn` OKLCH/OKLab conversion, gamut mapping, and mixing math.
pub mod oklch;
/// Thread-safety, monotonic revision-buffer, bounded-collection, and ASCII suffix helpers.
pub mod sync;
pub use sync::*;
pub use nativeview_codec::web_url::starts_with_ignore_ascii_case;

/// Fractional digits kept by [`write_f64`] (1/1000 px is below any device pixel).
pub const FRACTION_DIGITS: u32 = 3;
/// Maximum finite scalar magnitude accepted across CSS parsers, typed style builders, and
/// native backends (`HeadlessBackend` / `SkiaBackend`), sealing range invariants at ingress.
pub const MAX_STYLE_SCALAR: f32 = 1e7;

/// Returns `true` iff `v` is finite and within `[-MAX_STYLE_SCALAR, MAX_STYLE_SCALAR]`.
#[inline]
pub const fn is_valid_style_scalar(v: f32) -> bool {
    v.is_finite() && v >= -MAX_STYLE_SCALAR && v <= MAX_STYLE_SCALAR
}

/// Returns `v` when finite and positive, otherwise `0.0` (collapsing negatives, `-0.0`, NaN, and ±inf).
#[inline(always)]
pub const fn finite_non_neg_f32(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        0.0
    }
}

/// Returns `v` when finite and strictly positive, otherwise `fallback`.
#[inline(always)]
pub const fn positive_or_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { fallback }
}

/// Returns `v` when finite and not negative, otherwise `fallback`.
#[inline(always)]
pub const fn non_neg_or_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v >= 0.0 { v } else { fallback }
}

/// Returns `true` if `year` is a leap year of the proleptic Gregorian calendar.
#[inline]
pub const fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

/// Encodes one linear-light channel (clamped to `0..=1`) as gamma-encoded sRGB.
#[inline]
pub fn linear_to_srgb_f32(v: f32) -> f32 {
    let x = v.clamp(0.0, 1.0);
    if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// Returns `v` when finite, otherwise `fallback`.
#[inline(always)]
pub const fn finite_or_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

/// Parses two ASCII hex digits `(hi, lo)` into a byte.
#[inline(always)]
pub const fn parse_hex_byte(hi: u8, lo: u8) -> Option<u8> {
    match (crate::hex_nibble(hi), crate::hex_nibble(lo)) {
        (Some(h), Some(l)) => Some((h << 4) | l),
        _ => None,
    }
}

/// Narrows `v` to the nearest finite `f32` (saturating at `f32::MIN` / `f32::MAX`; non-finite and
/// `-0.0` become `0.0`).
#[inline]
pub fn saturating_f32(v: f64) -> f32 {
    if !v.is_finite() {
        return 0.0;
    }
    canonical_f32(v.clamp(f64::from(f32::MIN), f64::from(f32::MAX)) as f32)
}

/// Folds `-0.0` to `+0.0` (keeping every other value, NaN and infinities included) so hashes and
/// cache keys never split across signed zeros.
#[inline(always)]
pub const fn canonical_f32(v: f32) -> f32 {
    if v == 0.0 { 0.0 } else { v }
}

/// Canonicalizes an `f32` to deterministic IEEE-754 bits (folding `-0.0` and non-finite to `0`).
#[inline(always)]
pub const fn canonical_f32_bits(v: f32) -> u32 {
    if !v.is_finite() || v == 0.0 {
        0
    } else {
        v.to_bits()
    }
}

/// Converts OKLab `(l, a, b)` coordinates to linear sRGB `[r, g, b]`.
#[inline]
pub const fn oklab_to_linear(l: f64, a: f64, b: f64) -> [f64; 3] {
    let l_ = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let m_ = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let s_ = l - 0.089_484_177_5 * a - 1.291_485_548_0 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [
        4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3,
        -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701_0 * s3,
    ]
}

/// Returns `true` when linear sRGB `[r, g, b]` lies within the `[0, 1]` sRGB gamut (with `1e-4` epsilon).
#[inline]
pub const fn srgb_in_gamut(rgb: [f64; 3]) -> bool {
    const EPS: f64 = 1e-4;
    rgb[0] >= -EPS
        && rgb[0] <= 1.0 + EPS
        && rgb[1] >= -EPS
        && rgb[1] <= 1.0 + EPS
        && rgb[2] >= -EPS
        && rgb[2] <= 1.0 + EPS
}

/// Quantizes a normalized `0.0..=1.0` float to an 8-bit integer (`0..=255`).
#[inline]
pub const fn quantize_u8(v: f64) -> u8 {
    let clamped = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    (clamped * 255.0 + 0.5) as u8
}

/// Stack-formats a decimal `u32` into `buf` without heap allocation.
#[must_use]
#[inline]
pub fn format_u32_ascii(mut v: u32, buf: &mut [u8; 10]) -> &str {
    if v == 0 {
        buf[9] = b'0';
        return core::str::from_utf8(&buf[9..]).unwrap_or("0");
    }
    let mut pos = buf.len();
    while v > 0 {
        pos -= 1;
        buf[pos] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    core::str::from_utf8(&buf[pos..]).unwrap_or("0")
}

/// ASCII case-insensitive [`str::strip_prefix`] (URI schemes, MIME types), without allocation.
#[must_use]
#[inline]
pub fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

/// ASCII case-insensitive substring test without allocation.
#[must_use]
#[inline]
pub fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() {
        return true;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

/// The value paired with the first name in `table` equal to `key` ignoring ASCII case, without
/// allocating (keyword parsing for CLI flags, config values and log levels).
#[must_use]
#[inline]
pub fn lookup_ignore_ascii_case<T: Copy>(table: &[(&str, T)], key: &str) -> Option<T> {
    table.iter().find(|(name, _)| key.eq_ignore_ascii_case(name)).map(|&(_, value)| value)
}

/// Appends `item` to `out` unless an equal element is already present.
#[inline]
pub fn push_unique<T: PartialEq>(out: &mut Vec<T>, item: T) {
    if !out.contains(&item) {
        out.push(item);
    }
}

/// Appends lowercase `#rrggbb` (ignoring alpha) for `color` into `out`.
#[inline]
pub fn write_hex_rgb(out: &mut String, color: crate::ColorRgba) {
    use core::fmt::Write;
    let _ = write!(out, "{}", color.hex_rgb());
}

/// Returns `v` when finite, otherwise `0.0`.
#[inline(always)]
pub const fn sanitize_finite_f32(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

/// Linearly interpolates `a` to `b` by `t`.
#[inline(always)]
pub const fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Saturating `usize` to `u32` conversion.
#[inline(always)]
pub fn saturating_u32(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// Percent-decodes `%XX` hex escapes, or `None` for a malformed escape or invalid UTF-8.
#[must_use]
pub fn percent_decode_strict(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            out.push(parse_hex_byte(*bytes.get(i + 1)?, *bytes.get(i + 2)?)?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Decodes one name or value of `application/x-www-form-urlencoded` (a query string or a form body):
/// `+` is a space, the rest as in [`percent_decode_strict`].
#[must_use]
pub fn form_decode_strict(raw: &str) -> Option<String> {
    percent_decode_strict(&raw.replace('+', " "))
}

/// Percent-decodes `%XX` hex escapes into UTF-8 (preserving malformed escapes verbatim and
/// replacing invalid UTF-8 sequences lossily).
#[must_use]
pub fn percent_decode_lossy(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                nativeview_codec::hex_nibble(bytes[i + 1]),
                nativeview_codec::hex_nibble(bytes[i + 2]),
            )
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

const SCALE: f64 = 1000.0;
/// Largest scaled magnitude: integers up to 2^53 are exact in binary64 (and in JS numbers).
const MAX_SCALED: f64 = 9_007_199_254_740_992.0;

/// Exact powers of ten representable in binary64 (`5^22 < 2^53`).
const POW10_F64: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];
/// Exact powers of ten representable in binary32 (`5^10 < 2^24`).
const POW10_F32: [f32; 11] = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10];

/// Formats `v` in the fixed-point format of the module spec (`12`, `0.5`, `-3.125`) into a
/// caller-owned 24-byte stack buffer with zero heap allocation (max output length is 18 bytes).
pub fn format_f64(buf: &mut [u8; 24], v: f64) -> &str {
    if !v.is_finite() {
        return "0";
    }
    let scaled = (v.abs() * SCALE + 0.5).floor().min(MAX_SCALED) as u64;
    if scaled == 0 {
        return "0";
    }
    let mut len = 0usize;
    if v < 0.0 {
        buf[len] = b'-';
        len += 1;
    }
    let mut int_part = scaled / SCALE as u64;
    let int_start = len;
    loop {
        buf[len] = b'0' + (int_part % 10) as u8;
        len += 1;
        int_part /= 10;
        if int_part == 0 {
            break;
        }
    }
    buf[int_start..len].reverse();
    let mut frac = (scaled % SCALE as u64) as u32;
    if frac != 0 {
        buf[len] = b'.';
        len += 1;
        let mut div = SCALE as u32 / 10;
        while frac != 0 {
            buf[len] = b'0' + (frac / div) as u8;
            len += 1;
            frac %= div;
            div /= 10;
        }
    }
    core::str::from_utf8(&buf[..len]).unwrap_or("0")
}

/// Formats `n` in decimal into a caller-owned 24-byte stack buffer with zero heap allocation.
pub fn format_u64(buf: &mut [u8; 24], mut n: u64) -> &str {
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    core::str::from_utf8(&buf[i..]).unwrap_or("0")
}

/// Formats `n` in decimal with a leading `-` when negative into a caller-owned 24-byte stack buffer.
pub fn format_i64(buf: &mut [u8; 24], n: i64) -> &str {
    let mut v = n.unsigned_abs();
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    if n < 0 {
        i -= 1;
        buf[i] = b'-';
    }
    core::str::from_utf8(&buf[i..]).unwrap_or("0")
}

/// Formats `v` with exactly `decimals` fractional digits (clamped to `0..=6`, trailing zeros kept)
/// into a caller-owned 24-byte stack buffer with zero heap allocation and no `core::fmt::float`.
pub fn format_f64_fixed(buf: &mut [u8; 24], v: f64, decimals: u8) -> &str {
    const POW10_U64: [u64; 7] = [1, 10, 100, 1_000, 10_000, 100_000, 1_000_000];
    let d = usize::from(decimals.min(6));
    let scale = POW10_U64[d];
    let scaled = if v.is_finite() {
        (v.abs() * (scale as f64) + 0.5).floor().min(MAX_SCALED) as u64
    } else {
        0
    };
    let mut len = 0usize;
    if v.is_finite() && v < 0.0 && scaled != 0 {
        buf[len] = b'-';
        len += 1;
    }
    let mut int_part = scaled / scale;
    let int_start = len;
    loop {
        buf[len] = b'0' + (int_part % 10) as u8;
        len += 1;
        int_part /= 10;
        if int_part == 0 {
            break;
        }
    }
    buf[int_start..len].reverse();
    if d > 0 {
        buf[len] = b'.';
        len += 1;
        let mut frac = scaled % scale;
        let mut div = scale / 10;
        for _ in 0..d {
            buf[len] = b'0' + (frac / div) as u8;
            len += 1;
            frac %= div;
            div = (div / 10).max(1);
        }
    }
    core::str::from_utf8(&buf[..len]).unwrap_or("0")
}

/// Appends `v` with exactly `decimals` fractional digits (clamped to `0..=6`, trailing zeros kept)
/// without going through `core::fmt::float`.
#[inline]
pub fn write_f32_fixed(out: &mut String, v: f32, decimals: u8) {
    let mut buf = [0u8; 24];
    out.push_str(format_f64_fixed(&mut buf, f64::from(v), decimals));
}

/// Appends `v` in the fixed-point format of the module spec (`12`, `0.5`, `-3.125`).
pub fn write_f64(out: &mut String, v: f64) {
    let mut buf = [0u8; 24];
    out.push_str(format_f64(&mut buf, v));
}

/// `v`, or `0.0` when it is NaN or infinite.
#[inline]
pub const fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

/// [`write_f64`] for an `f32` (widened exactly).
#[inline]
pub fn write_f32(out: &mut String, v: f32) {
    write_f64(out, f64::from(v));
}

/// Appends the decimal digits of `n` without going through `core::fmt`.
pub fn write_u64(out: &mut String, n: u64) {
    let mut buf = [0u8; 24];
    out.push_str(format_u64(&mut buf, n));
}

/// Appends `n` in decimal with a leading `-` when negative.
pub fn write_i64(out: &mut String, n: i64) {
    let mut buf = [0u8; 24];
    out.push_str(format_i64(&mut buf, n));
}

/// Returns `v` formatted per the module spec (allocates; prefer [`write_f64`] into a scratch buffer).
pub fn f64_to_string(v: f64) -> String {
    let mut s = String::new();
    write_f64(&mut s, v);
    s
}

/// A decimal literal split into sign, a ≤ 19-digit mantissa and a base-10 exponent.
struct Decimal {
    neg: bool,
    mant: u64,
    exp: i32,
}

fn scan_decimal(s: &str) -> Option<Decimal> {
    let b = s.as_bytes();
    let (neg, mut i) = match b.first() {
        Some(b'-') => (true, 1),
        Some(b'+') => (false, 1),
        _ => (false, 0),
    };
    let (mut mant, mut exp, mut sig, mut seen, mut frac) = (0u64, 0i32, 0u32, false, false);
    while i < b.len() {
        match b[i] {
            c @ b'0'..=b'9' => {
                seen = true;
                if sig < 19 {
                    mant = mant * 10 + u64::from(c - b'0');
                    if mant != 0 {
                        sig += 1;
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
            e = e.saturating_mul(10).saturating_add(i32::from(c - b'0'));
        }
        exp = exp.saturating_add(if eneg { -e } else { e });
    }
    Some(Decimal { neg, mant, exp })
}

fn decimal_to_f64(d: &Decimal) -> f64 {
    let m = d.mant as f64;
    // Disguised fast path: `12e30` = `12_000_000_000e22`, exact while the shifted mantissa fits.
    let shifted = (22..22 + 16)
        .contains(&d.exp)
        .then(|| d.mant.checked_mul(10u64.pow((d.exp - 22) as u32)))
        .flatten()
        .filter(|&s| s <= 1 << 53);
    let v = if d.mant == 0 {
        0.0
    } else if d.mant <= 1 << 53 && d.exp.unsigned_abs() <= 22 {
        let p = POW10_F64[d.exp.unsigned_abs() as usize];
        if d.exp < 0 { m / p } else { m * p }
    } else if let Some(s) = shifted {
        s as f64 * POW10_F64[22]
    } else {
        // Slow path: chunked exact powers; within a few ULP, saturates to 0 / inf.
        let (mut v, mut e) = (m, d.exp);
        while e > 0 && v.is_finite() {
            let k = e.min(22);
            v *= POW10_F64[k as usize];
            e -= k;
        }
        while e < 0 && v != 0.0 {
            let k = (-e).min(22);
            v /= POW10_F64[k as usize];
            e += k;
        }
        v
    };
    if d.neg { -v } else { v }
}

/// Parses a plain decimal per the module spec; bit-identical to `str::parse::<f64>` on the fast path.
pub fn parse_f64(s: &str) -> Option<f64> {
    let v = decimal_to_f64(&scan_decimal(s)?);
    v.is_finite().then_some(v)
}

/// Parses a plain decimal per the module spec; bit-identical to `str::parse::<f32>` for every
/// literal with ≤ 7 significant digits and a decimal exponent within ±10.
pub fn parse_f32(s: &str) -> Option<f32> {
    let d = scan_decimal(s)?;
    let v = if d.mant <= 1 << 24 && d.exp.unsigned_abs() <= 10 {
        let m = d.mant as f32;
        let p = POW10_F32[d.exp.unsigned_abs() as usize];
        let v = if d.exp < 0 { m / p } else { m * p };
        if d.neg { -v } else { v }
    } else {
        decimal_to_f64(&d) as f32
    };
    v.is_finite().then_some(v)
}

#[cfg(test)]
mod tests;
