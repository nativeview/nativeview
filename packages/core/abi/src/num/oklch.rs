//! Single-source `const fn` OKLCH ⇄ OKLab ⇄ sRGB color conversion, gamut mapping, and
//! premultiplied color mixing shared by compile-time CSS evaluation (`nativeview-style-syntax`)
//! and runtime styling (`nativeview-style`, `nativeview-ui`).
//!
//! All transcendentals use range-reduced series accurate well below `1/255` per sRGB channel so
//! compile-time `css_theme!`, `tw!`, `const` palettes, and runtime `ColorExpr` produce identical
//! quantized sRGBA values with zero heap allocations.

use crate::num::{oklab_to_linear, quantize_u8, srgb_in_gamut};
use crate::style_types::ColorRgba;

/// Chroma ceiling for generated/gamut-mapped colors (the sRGB gamut peaks near C ≈ 0.32).
pub const MAX_CHROMA: f32 = 0.4;

const PI: f64 = core::f64::consts::PI;
const LN_2: f64 = core::f64::consts::LN_2;

/// Reduces finite `x` into `[-π, π]` using `% TAU` so arbitrarily large `|x|` never overflows `i64`.
#[inline]
const fn wrap_pi(x: f64) -> f64 {
    let tau = 2.0 * PI;
    let mut r = x % tau;
    if r > PI {
        r -= tau;
    }
    if r < -PI {
        r += tau;
    }
    r
}

/// `const fn` Taylor-series sine on `[-π, π]` (returns `NaN` on non-finite inputs).
pub const fn sin(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    let x = wrap_pi(x);
    let x2 = x * x;
    let mut term = x;
    let mut sum = x;
    let mut n = 1;
    while n < 14 {
        term *= -x2 / ((2 * n) as f64 * (2 * n + 1) as f64);
        sum += term;
        n += 1;
    }
    sum
}

/// `const fn` cosine via phase-shifted [`sin`].
pub const fn cos(x: f64) -> f64 {
    sin(x + PI / 2.0)
}

/// `const fn` `e^x` via `x = k·ln2 + r` reduction and a Taylor series on `|r| ≤ ln2/2`.
pub const fn exp(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x < -700.0 {
        return 0.0;
    }
    if x > 700.0 {
        return f64::INFINITY;
    }
    let k = if x >= 0.0 {
        (x / LN_2 + 0.5) as i64
    } else {
        (x / LN_2 - 0.5) as i64
    };
    let r = x - k as f64 * LN_2;
    let mut term = 1.0;
    let mut sum = 1.0;
    let mut n = 1;
    while n < 18 {
        term *= r / n as f64;
        sum += term;
        n += 1;
    }
    let bits = ((k + 1023) as u64) << 52;
    sum * f64::from_bits(bits)
}

/// `const fn` natural logarithm for `x > 0` (including IEEE-754 subnormals) via mantissa/exponent
/// split and the `atanh` series.
pub const fn ln(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x <= 0.0 {
        return f64::NEG_INFINITY;
    }
    if x.is_infinite() {
        return f64::INFINITY;
    }
    // Scale subnormal inputs (biased exponent == 0) up by 2^54 so mantissa bits normalize cleanly.
    let (norm_x, exp_adj) = if ((x.to_bits() >> 52) & 0x7ff) == 0 {
        (x * f64::from_bits((1023u64 + 54) << 52), -54i64)
    } else {
        (x, 0i64)
    };
    let bits = norm_x.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i64 - 1023 + exp_adj;
    let mantissa = f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | 0x3ff0_0000_0000_0000);
    let z = (mantissa - 1.0) / (mantissa + 1.0);
    let z2 = z * z;
    let mut term = z;
    let mut sum = z;
    let mut n = 1;
    while n < 16 {
        term *= z2;
        sum += term / (2 * n + 1) as f64;
        n += 1;
    }
    2.0 * sum + exponent as f64 * LN_2
}

/// `const fn` `x^y` for finite `x ≥ 0`; non-finite or non-positive `x` → `0.0`.
pub const fn powf(x: f64, y: f64) -> f64 {
    if !x.is_finite() || x <= 0.0 {
        0.0
    } else {
        exp(y * ln(x))
    }
}

/// `const fn` cube root.
pub const fn cbrt(x: f64) -> f64 {
    if x == 0.0 {
        0.0
    } else if x < 0.0 {
        -powf(-x, 1.0 / 3.0)
    } else {
        powf(x, 1.0 / 3.0)
    }
}

/// `const fn` square root for `x ≥ 0`.
pub const fn sqrt(x: f64) -> f64 {
    powf(x, 0.5)
}

/// `const fn` `atan` via two half-angle reductions and a Taylor series on `|z| ≤ tan(π/16)`.
pub const fn atan(z: f64) -> f64 {
    if z < 0.0 {
        return -atan(-z);
    }
    if z > 1.0 {
        return PI / 2.0 - atan(1.0 / z);
    }
    let z1 = z / (1.0 + sqrt(1.0 + z * z));
    let z2 = z1 / (1.0 + sqrt(1.0 + z1 * z1));
    let sq = z2 * z2;
    let mut term = z2;
    let mut sum = z2;
    let mut n = 1;
    while n < 12 {
        term *= -sq;
        sum += term / (2 * n + 1) as f64;
        n += 1;
    }
    4.0 * sum
}

/// `const fn` four-quadrant `atan2(y, x)`.
pub const fn atan2(y: f64, x: f64) -> f64 {
    if x > 0.0 {
        atan(y / x)
    } else if x < 0.0 {
        if y >= 0.0 {
            atan(y / x) + PI
        } else {
            atan(y / x) - PI
        }
    } else if y > 0.0 {
        PI / 2.0
    } else if y < 0.0 {
        -PI / 2.0
    } else {
        0.0
    }
}

/// Linear-light channel → 8-bit sRGB (IEC 61966-2-1 transfer function).
pub const fn encode_srgb_channel(v: f64) -> u8 {
    let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    let e = if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * powf(v, 1.0 / 2.4) - 0.055
    };
    (e * 255.0 + 0.5) as u8
}

/// 8-bit sRGB → linear-light channel (IEC 61966-2-1 inverse transfer function).
pub const fn decode_srgb_channel(c: u8) -> f64 {
    let v = c as f64 / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        powf((v + 0.055) / 1.055, 2.4)
    }
}

/// Converts linear-light sRGB `[r, g, b]` to OKLab `[l, a, b]`.
pub const fn linear_srgb_to_oklab([lr, lg, lb]: [f64; 3]) -> [f64; 3] {
    let l_ = cbrt(0.412_221_470_8 * lr + 0.536_332_536_3 * lg + 0.051_445_992_9 * lb);
    let m_ = cbrt(0.211_903_498_2 * lr + 0.680_699_545_1 * lg + 0.107_396_956_6 * lb);
    let s_ = cbrt(0.088_302_461_9 * lr + 0.281_718_837_6 * lg + 0.629_978_700_5 * lb);
    [
        0.210_454_255_3 * l_ + 0.793_617_785_0 * m_ - 0.004_072_046_8 * s_,
        1.977_998_495_1 * l_ - 2.428_592_205_0 * m_ + 0.450_593_709_9 * s_,
        0.025_904_037_1 * l_ + 0.782_771_766_2 * m_ - 0.808_675_766_0 * s_,
    ]
}

/// Converts 8-bit sRGB `(r, g, b)` to OKLab `[l, a, b]`.
pub const fn srgb_to_oklab(r: u8, g: u8, b: u8) -> [f64; 3] {
    linear_srgb_to_oklab([
        decode_srgb_channel(r),
        decode_srgb_channel(g),
        decode_srgb_channel(b),
    ])
}

/// Converts 8-bit sRGB `(r, g, b)` to OKLCH `[l, c, h]` (`l ∈ [0, 1]`, `c ≥ 0`, `h ∈ [0, 360)`).
///
/// Achromatic colors (`c < 1e-6`) report hue `0.0` (matching CSS Color 4/5 powerless hue).
pub const fn srgb_to_oklch(r: u8, g: u8, b: u8) -> [f32; 3] {
    let [l, a, bb] = srgb_to_oklab(r, g, b);
    let c = sqrt(a * a + bb * bb);
    if c < 1e-6 {
        return [l as f32, 0.0, 0.0];
    }
    let mut h = atan2(bb, a) * 180.0 / PI;
    if h < 0.0 {
        h += 360.0;
    }
    if h >= 360.0 {
        h = 0.0;
    }
    [l as f32, c as f32, h as f32]
}

/// Converts OKLab `(l, a, b)` + 8-bit `alpha` into gamut-mapped 8-bit sRGBA.
pub const fn oklab_to_srgb_rgba(l: f32, a: f32, b: f32, alpha: u8) -> ColorRgba {
    let l = if l.is_nan() {
        0.0
    } else {
        (l as f64).clamp(0.0, 1.0)
    };
    let mut oa = if a.is_finite() { a as f64 } else { 0.0 };
    let mut ob = if b.is_finite() { b as f64 } else { 0.0 };
    if l <= 0.0 || l >= 1.0 {
        oa = 0.0;
        ob = 0.0;
    } else {
        // Bound huge (oa, ob) chroma onto the MAX_CHROMA circle along the exact hue ray
        // (overflow-safe even near f64::MAX) so 18-step gamut bisection converges accurately.
        let max_ab = if oa.abs() > ob.abs() { oa.abs() } else { ob.abs() };
        if max_ab > 0.0 {
            let na = oa / max_ab;
            let nb = ob / max_ab;
            let norm = sqrt(na * na + nb * nb);
            if max_ab > (MAX_CHROMA as f64) / norm {
                let scale = (MAX_CHROMA as f64) / norm;
                oa = na * scale;
                ob = nb * scale;
            }
        }
        if !srgb_in_gamut(oklab_to_linear(l, oa, ob)) {
            let (mut lo, mut hi) = (0.0, 1.0);
            let mut i = 0;
            while i < 18 {
                let mid = (lo + hi) * 0.5;
                if srgb_in_gamut(oklab_to_linear(l, oa * mid, ob * mid)) {
                    lo = mid;
                } else {
                    hi = mid;
                }
                i += 1;
            }
            oa *= lo;
            ob *= lo;
        }
    }
    let [r, g, bl] = oklab_to_linear(l, oa, ob);
    ColorRgba::rgba(
        encode_srgb_channel(r),
        encode_srgb_channel(g),
        encode_srgb_channel(bl),
        alpha,
    )
}

/// Converts OKLCH `(l, c, h_deg)` + 8-bit `alpha` into gamut-mapped 8-bit sRGBA by bisecting
/// chroma while preserving lightness and hue.
pub const fn oklch_to_srgb_rgba(l: f32, c: f32, h: f32, alpha: u8) -> ColorRgba {
    let l = if l.is_nan() {
        0.0
    } else {
        (l as f64).clamp(0.0, 1.0)
    };
    let rad = if h.is_finite() {
        (h % 360.0) as f64 * PI / 180.0
    } else {
        0.0
    };
    let (ca, sa) = (cos(rad), sin(rad));
    let mut ch = if c > 0.0 && l > 0.0 && l < 1.0 {
        (c as f64).min(MAX_CHROMA as f64)
    } else {
        0.0
    };
    if !srgb_in_gamut(oklab_to_linear(l, ch * ca, ch * sa)) {
        let (mut lo, mut hi) = (0.0, ch);
        let mut i = 0;
        while i < 18 {
            let mid = (lo + hi) * 0.5;
            if srgb_in_gamut(oklab_to_linear(l, mid * ca, mid * sa)) {
                lo = mid;
            } else {
                hi = mid;
            }
            i += 1;
        }
        ch = lo;
    }
    let [r, g, b] = oklab_to_linear(l, ch * ca, ch * sa);
    ColorRgba::rgba(
        encode_srgb_channel(r),
        encode_srgb_channel(g),
        encode_srgb_channel(b),
        alpha,
    )
}

/// Multiplies `color`'s alpha channel by `factor` (clamped to `0.0..=1.0`, non-finite → `0`).
pub const fn scale_alpha_rgba(color: ColorRgba, factor: f32) -> ColorRgba {
    if !factor.is_finite() || factor <= 0.0 {
        return ColorRgba::rgba(color.r, color.g, color.b, 0);
    }
    if factor >= 1.0 {
        return color;
    }
    let scaled = (color.a as f64 * factor as f64 + 0.5) as u8;
    ColorRgba::rgba(color.r, color.g, color.b, scaled)
}

const fn clamp_ratio(ratio_a: f32) -> f64 {
    if ratio_a.is_nan() {
        0.5
    } else {
        (ratio_a as f64).clamp(0.0, 1.0)
    }
}

/// Premultiplied perceptual color mix in OKLab space, matching CSS Color 5
/// `color-mix(in oklab, a <ratio_a>, b <1 - ratio_a>)`.
pub const fn mix_oklab_rgba(a: ColorRgba, b: ColorRgba, ratio_a: f32) -> ColorRgba {
    let p1 = clamp_ratio(ratio_a);
    let p2 = 1.0 - p1;
    let alpha_a = a.a as f64 / 255.0;
    let alpha_b = b.a as f64 / 255.0;
    let alpha_out = p1 * alpha_a + p2 * alpha_b;
    if alpha_out <= 1e-9 {
        return ColorRgba::TRANSPARENT;
    }

    let w1 = p1 * alpha_a / alpha_out;
    let w2 = p2 * alpha_b / alpha_out;
    if w2 <= 0.0 {
        return ColorRgba::rgba(a.r, a.g, a.b, quantize_u8(alpha_out));
    }
    if w1 <= 0.0 {
        return ColorRgba::rgba(b.r, b.g, b.b, quantize_u8(alpha_out));
    }
    let [la, aa, ba] = srgb_to_oklab(a.r, a.g, a.b);
    let [lb, ab, bb] = srgb_to_oklab(b.r, b.g, b.b);

    let l = (la * w1 + lb * w2).clamp(0.0, 1.0);
    let mut oa = aa * w1 + ab * w2;
    let mut ob = ba * w1 + bb * w2;

    if l <= 0.0 || l >= 1.0 {
        oa = 0.0;
        ob = 0.0;
    } else {
        // Bound huge (oa, ob) chroma onto the MAX_CHROMA circle along the exact hue ray
        // (overflow-safe even near f64::MAX) so 18-step gamut bisection converges accurately.
        let max_ab = if oa.abs() > ob.abs() { oa.abs() } else { ob.abs() };
        if max_ab > 0.0 {
            let na = oa / max_ab;
            let nb = ob / max_ab;
            let norm = sqrt(na * na + nb * nb);
            if max_ab > (MAX_CHROMA as f64) / norm {
                let scale = (MAX_CHROMA as f64) / norm;
                oa = na * scale;
                ob = nb * scale;
            }
        }
        if !srgb_in_gamut(oklab_to_linear(l, oa, ob)) {
            let (mut lo, mut hi) = (0.0, 1.0);
            let mut i = 0;
            while i < 18 {
                let mid = (lo + hi) * 0.5;
                if srgb_in_gamut(oklab_to_linear(l, oa * mid, ob * mid)) {
                    lo = mid;
                } else {
                    hi = mid;
                }
                i += 1;
            }
            oa *= lo;
            ob *= lo;
        }
    }

    let [r, g, bl] = oklab_to_linear(l, oa, ob);
    ColorRgba::rgba(
        encode_srgb_channel(r),
        encode_srgb_channel(g),
        encode_srgb_channel(bl),
        quantize_u8(alpha_out),
    )
}

/// Premultiplied color mix in 8-bit sRGB space, matching CSS Color 5
/// `color-mix(in srgb, a <ratio_a>, b <1 - ratio_a>)`.
pub const fn mix_srgb_rgba(a: ColorRgba, b: ColorRgba, ratio_a: f32) -> ColorRgba {
    let p1 = clamp_ratio(ratio_a);
    let p2 = 1.0 - p1;
    let alpha_a = a.a as f64 / 255.0;
    let alpha_b = b.a as f64 / 255.0;
    let alpha_out = p1 * alpha_a + p2 * alpha_b;
    if alpha_out <= 1e-9 {
        return ColorRgba::TRANSPARENT;
    }

    let w1 = p1 * alpha_a / alpha_out;
    let w2 = p2 * alpha_b / alpha_out;
    if w2 <= 0.0 {
        return ColorRgba::rgba(a.r, a.g, a.b, quantize_u8(alpha_out));
    }
    if w1 <= 0.0 {
        return ColorRgba::rgba(b.r, b.g, b.b, quantize_u8(alpha_out));
    }
    let r = (a.r as f64 / 255.0) * w1 + (b.r as f64 / 255.0) * w2;
    let g = (a.g as f64 / 255.0) * w1 + (b.g as f64 / 255.0) * w2;
    let bl = (a.b as f64 / 255.0) * w1 + (b.b as f64 / 255.0) * w2;
    ColorRgba::rgba(
        quantize_u8(r),
        quantize_u8(g),
        quantize_u8(bl),
        quantize_u8(alpha_out),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcendental_math_matches_std() {
        for i in -40..=40 {
            let x = i as f64 * 0.37;
            assert!((sin(x) - x.sin()).abs() < 1e-9, "sin {x}");
            assert!((cos(x) - x.cos()).abs() < 1e-9, "cos {x}");
            assert!((exp(x / 4.0) - (x / 4.0).exp()).abs() < 1e-9 * (x / 4.0).exp().max(1.0));
            assert!((atan2(x, 1.3) - x.atan2(1.3)).abs() < 1e-9, "atan2 {x}");
            assert!((atan2(-1.1, x) - (-1.1f64).atan2(x)).abs() < 1e-9, "atan2 x {x}");
        }
        for x in [1e-6, 0.003, 0.5, 1.0, 2.0, 7.5, 1234.5] {
            assert!((ln(x) - f64::ln(x)).abs() < 1e-10, "ln {x}");
            assert!((cbrt(x) - x.cbrt()).abs() < 1e-9 * x.cbrt().max(1.0), "cbrt {x}");
        }
    }

    #[test]
    fn oklch_and_oklab_roundtrip_and_achromatic_hue() {
        assert_eq!(oklch_to_srgb_rgba(0.141, 0.005, 285.823, 255), ColorRgba::rgb(0x09, 0x09, 0x0b));
        assert_eq!(oklch_to_srgb_rgba(0.21, 0.006, 285.885, 255), ColorRgba::rgb(0x18, 0x18, 0x1b));
        let [wl, wc, wh] = srgb_to_oklch(255, 255, 255);
        assert!((wl - 1.0).abs() < 1e-4 && wc == 0.0 && wh == 0.0);
        let [gl, gc, gh] = srgb_to_oklch(128, 128, 128);
        assert!(gl > 0.5 && gl < 0.7 && gc == 0.0 && gh == 0.0);
        for c in [
            ColorRgba::rgb(0x38, 0xbd, 0xf8),
            ColorRgba::rgb(0xa7, 0x8b, 0xfa),
            ColorRgba::rgb(0xdc, 0x26, 0x26),
            ColorRgba::WHITE,
            ColorRgba::BLACK,
        ] {
            let [l, ch, h] = srgb_to_oklch(c.r, c.g, c.b);
            assert_eq!(oklch_to_srgb_rgba(l, ch, h, 255), c);
        }
    }

    #[test]
    fn edge_cases_subnormal_ln_huge_sin_and_huge_oklab_chroma() {
        // Subnormal f64 inputs to const fn ln(x).
        for sub in [1e-315_f64, 1e-320_f64, f64::from_bits(1)] {
            let got = ln(sub);
            let want = sub.ln();
            assert!((got - want).abs() < 1e-9, "subnormal ln({sub:e}): got {got}, want {want}");
        }
        // Huge |x| in sin(x) must not overflow i64 and must match bounded [-1, 1]; non-finite -> NaN.
        for huge in [1e15_f64, -1e15_f64, 1e25_f64, -1e25_f64] {
            let s = sin(huge);
            assert!(s.is_finite() && (-1.0..=1.0).contains(&s), "sin({huge:e}) = {s}");
        }
        assert!(sin(f64::NAN).is_nan());
        assert!(sin(f64::INFINITY).is_nan());
        assert!(sin(f64::NEG_INFINITY).is_nan());

        // Huge OKLab chroma must converge to the gamut boundary along the same hue ray, not gray.
        let boundary = oklch_to_srgb_rgba(0.6, MAX_CHROMA, 0.0, 255);
        let huge_a = oklab_to_srgb_rgba(0.6, 1e6, 0.0, 255);
        let max_a = oklab_to_srgb_rgba(0.6, 1e30, 0.0, 255);
        assert_eq!(huge_a, boundary, "oklab(0.6 1e6 0) must match gamut boundary, not gray");
        assert_eq!(max_a, boundary, "oklab(0.6 1e30 0) must match gamut boundary, not gray");
        assert!(huge_a.r > huge_a.g + 80, "must stay strongly red-shifted, got {huge_a:?}");
    }
}
