//! Compile-time CSS color conversion (OKLCH, OKLab, HSL, RGB, Hex, Named, `color-mix`,
//! `light-dark`) producing quantized 8-bit sRGBA values and `ColorRgba` tokens.

use nativeview_style_syntax::{
    ColorExpr as CssColorExpr, ColorSpace, CssValue, HueInterpolation, Rgba8,
};
use proc_macro2::TokenStream;
use quote::quote;

/// Emits `::nativeview_style::__macro_support::ColorRgba::rgba(r, g, b, a)`.
pub(crate) fn rgba_tokens(c: Rgba8) -> TokenStream {
    let (r, g, b, a) = (c.r, c.g, c.b, c.a);
    quote! { ::nativeview_style::__macro_support::ColorRgba::rgba(#r, #g, #b, #a) }
}

/// Multiplies `c`'s alpha channel by `factor` (`0.0..=1.0`).
pub(crate) fn scale_alpha(c: Rgba8, factor: f32) -> Rgba8 {
    if !factor.is_finite() || factor <= 0.0 {
        return Rgba8::new(c.r, c.g, c.b, 0);
    }
    if factor >= 1.0 {
        return c;
    }
    let a = (f64::from(c.a) * f64::from(factor) + 0.5).clamp(0.0, 255.0) as u8;
    Rgba8::new(c.r, c.g, c.b, a)
}

/// Quantizes a normalized `0.0..=1.0` float to `0..=255`.
fn quantize_u8(v: f64) -> u8 {
    let clamped = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    (clamped * 255.0 + 0.5) as u8
}

fn encode_srgb(v: f64) -> u8 {
    let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    let e = if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (e * 255.0 + 0.5) as u8
}

fn decode_srgb(c: u8) -> f64 {
    let v = f64::from(c) / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn oklab_to_linear(l: f64, a: f64, b: f64) -> [f64; 3] {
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

fn srgb_to_oklab(c: Rgba8) -> [f64; 3] {
    let r = decode_srgb(c.r);
    let g = decode_srgb(c.g);
    let b = decode_srgb(c.b);
    let l_ = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m_ = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s_ = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l_ + 0.793_617_785_0 * m_ - 0.004_072_046_8 * s_,
        1.977_998_495_1 * l_ - 2.428_592_205_0 * m_ + 0.450_593_709_9 * s_,
        0.025_904_037_1 * l_ + 0.782_771_766_2 * m_ - 0.808_675_766_0 * s_,
    ]
}

fn in_gamut(rgb: [f64; 3]) -> bool {
    const EPS: f64 = 1e-4;
    rgb[0] >= -EPS
        && rgb[0] <= 1.0 + EPS
        && rgb[1] >= -EPS
        && rgb[1] <= 1.0 + EPS
        && rgb[2] >= -EPS
        && rgb[2] <= 1.0 + EPS
}

/// Converts OKLab `(l, a, b)` + optional alpha (`0.0..=1.0`) to gamut-mapped sRGBA.
pub(crate) fn oklab_to_srgb(l: f32, a: f32, b: f32, alpha: Option<f32>) -> Rgba8 {
    let l = if l.is_nan() { 0.0 } else { f64::from(l).clamp(0.0, 1.0) };
    let mut oa = if a.is_finite() { f64::from(a) } else { 0.0 };
    let mut ob = if b.is_finite() { f64::from(b) } else { 0.0 };
    if l <= 0.0 || l >= 1.0 {
        oa = 0.0;
        ob = 0.0;
    } else if !in_gamut(oklab_to_linear(l, oa, ob)) {
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..18 {
            let mid = (lo + hi) * 0.5;
            if in_gamut(oklab_to_linear(l, oa * mid, ob * mid)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        oa *= lo;
        ob *= lo;
    }
    let [r, g, bl] = oklab_to_linear(l, oa, ob);
    let a_u8 = alpha.map_or(255, |v| quantize_u8(f64::from(v)));
    Rgba8::new(encode_srgb(r), encode_srgb(g), encode_srgb(bl), a_u8)
}

/// Converts OKLCH `(l, c, h)` + optional alpha (`0.0..=1.0`) to gamut-mapped sRGBA.
pub(crate) fn oklch_to_srgb(l: f32, c: f32, h: f32, alpha: Option<f32>) -> Rgba8 {
    let l = if l.is_nan() { 0.0 } else { f64::from(l).clamp(0.0, 1.0) };
    let rad = if h.is_finite() {
        f64::from(h % 360.0) * core::f64::consts::PI / 180.0
    } else {
        0.0
    };
    let (ca, sa) = (rad.cos(), rad.sin());
    let mut ch = if c > 0.0 && l > 0.0 && l < 1.0 {
        f64::from(c).min(0.4)
    } else {
        0.0
    };
    if !in_gamut(oklab_to_linear(l, ch * ca, ch * sa)) {
        let (mut lo, mut hi) = (0.0, ch);
        for _ in 0..18 {
            let mid = (lo + hi) * 0.5;
            if in_gamut(oklab_to_linear(l, mid * ca, mid * sa)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        ch = lo;
    }
    let [r, g, b] = oklab_to_linear(l, ch * ca, ch * sa);
    let a_u8 = alpha.map_or(255, |v| quantize_u8(f64::from(v)));
    Rgba8::new(encode_srgb(r), encode_srgb(g), encode_srgb(b), a_u8)
}

/// Converts HSL `(h deg, s %, l %)` + optional alpha (`0.0..=1.0`) to sRGBA.
pub(crate) fn hsl_to_srgb(h: f32, s: f32, l: f32, alpha: Option<f32>) -> Rgba8 {
    let h = if h.is_finite() {
        ((f64::from(h) % 360.0) + 360.0) % 360.0
    } else {
        0.0
    };
    let s = if s.is_finite() { (f64::from(s) / 100.0).clamp(0.0, 1.0) } else { 0.0 };
    let l = if l.is_finite() { (f64::from(l) / 100.0).clamp(0.0, 1.0) } else { 0.0 };
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c * 0.5;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let a_u8 = alpha.map_or(255, |v| quantize_u8(f64::from(v)));
    Rgba8::new(
        quantize_u8(r1 + m),
        quantize_u8(g1 + m),
        quantize_u8(b1 + m),
        a_u8,
    )
}

/// Converts `rgb(r, g, b)` (`0..=255`) + optional alpha (`0.0..=1.0`) to sRGBA.
pub(crate) fn rgb_to_srgb(r: f32, g: f32, b: f32, alpha: Option<f32>) -> Rgba8 {
    let ch = |v: f32| -> u8 {
        if v.is_finite() {
            (v.clamp(0.0, 255.0) + 0.5) as u8
        } else {
            0
        }
    };
    let a_u8 = alpha.map_or(255, |v| quantize_u8(f64::from(v)));
    Rgba8::new(ch(r), ch(g), ch(b), a_u8)
}

/// Evaluates CSS Color 5 `color-mix` weights `(p1, p2, alpha_mult)`.
pub(crate) fn normalize_mix_weights(pct1: Option<f32>, pct2: Option<f32>) -> (f64, f64, f64) {
    let (mut p1, mut p2) = match (pct1, pct2) {
        (None, None) => (0.5, 0.5),
        (Some(a), None) => {
            let a = (f64::from(a) / 100.0).clamp(0.0, 1.0);
            (a, 1.0 - a)
        }
        (None, Some(b)) => {
            let b = (f64::from(b) / 100.0).clamp(0.0, 1.0);
            (1.0 - b, b)
        }
        (Some(a), Some(b)) => (
            (f64::from(a) / 100.0).max(0.0),
            (f64::from(b) / 100.0).max(0.0),
        ),
    };
    let sum = p1 + p2;
    if sum <= 1e-9 {
        return (0.5, 0.5, 0.0);
    }
    let alpha_mult = if sum < 1.0 { sum } else { 1.0 };
    p1 /= sum;
    p2 /= sum;
    (p1, p2, alpha_mult)
}

fn interpolate_hue(h1: f64, h2: f64, t: f64, mode: HueInterpolation) -> f64 {
    let mut a = ((h1 % 360.0) + 360.0) % 360.0;
    let mut b = ((h2 % 360.0) + 360.0) % 360.0;
    let diff = b - a;
    match mode {
        HueInterpolation::Shorter => {
            if diff > 180.0 {
                a += 360.0;
            } else if diff < -180.0 {
                b += 360.0;
            }
        }
        HueInterpolation::Longer => {
            if diff > 0.0 && diff < 180.0 {
                a += 360.0;
            } else if diff > -180.0 && diff <= 0.0 {
                b += 360.0;
            }
        }
        HueInterpolation::Increasing => {
            if b < a {
                b += 360.0;
            }
        }
        HueInterpolation::Decreasing => {
            if a < b {
                a += 360.0;
            }
        }
    }
    (((a * (1.0 - t) + b * t) % 360.0) + 360.0) % 360.0
}

/// Evaluates CSS `color-mix(in <space> [<hue>], c1 [p1%], c2 [p2%])`.
pub(crate) fn mix_colors(
    space: ColorSpace,
    hue: Option<HueInterpolation>,
    c1: Rgba8,
    pct1: Option<f32>,
    c2: Rgba8,
    pct2: Option<f32>,
) -> Rgba8 {
    let (p1, p2, alpha_mult) = normalize_mix_weights(pct1, pct2);
    let a1 = f64::from(c1.a) / 255.0;
    let a2 = f64::from(c2.a) / 255.0;
    let a_pre = p1 * a1 + p2 * a2;
    let a_out = (a_pre * alpha_mult).clamp(0.0, 1.0);
    if a_pre <= 1e-9 || a_out <= 1e-9 {
        return Rgba8::new(0, 0, 0, 0);
    }
    let w1 = (p1 * a1) / a_pre;
    let w2 = (p2 * a2) / a_pre;

    match space {
        ColorSpace::Oklab => {
            let [l1, oa1, ob1] = srgb_to_oklab(c1);
            let [l2, oa2, ob2] = srgb_to_oklab(c2);
            oklab_to_srgb(
                (l1 * w1 + l2 * w2) as f32,
                (oa1 * w1 + oa2 * w2) as f32,
                (ob1 * w1 + ob2 * w2) as f32,
                Some(a_out as f32),
            )
        }
        ColorSpace::Oklch => {
            let [l1, oa1, ob1] = srgb_to_oklab(c1);
            let [l2, oa2, ob2] = srgb_to_oklab(c2);
            let ch1 = (oa1 * oa1 + ob1 * ob1).sqrt();
            let ch2 = (oa2 * oa2 + ob2 * ob2).sqrt();
            let h1 = ob1.atan2(oa1).to_degrees();
            let h2 = ob2.atan2(oa2).to_degrees();
            let l = l1 * w1 + l2 * w2;
            let c = ch1 * w1 + ch2 * w2;
            let h = if ch1 < 1e-5 {
                h2
            } else if ch2 < 1e-5 {
                h1
            } else {
                interpolate_hue(h1, h2, w2, hue.unwrap_or(HueInterpolation::Shorter))
            };
            oklch_to_srgb(l as f32, c as f32, h as f32, Some(a_out as f32))
        }
        ColorSpace::Srgb | ColorSpace::DisplayP3 => {
            let r = (f64::from(c1.r) / 255.0) * w1 + (f64::from(c2.r) / 255.0) * w2;
            let g = (f64::from(c1.g) / 255.0) * w1 + (f64::from(c2.g) / 255.0) * w2;
            let b = (f64::from(c1.b) / 255.0) * w1 + (f64::from(c2.b) / 255.0) * w2;
            Rgba8::new(
                quantize_u8(r),
                quantize_u8(g),
                quantize_u8(b),
                quantize_u8(a_out),
            )
        }
        ColorSpace::SrgbLinear => {
            let r = decode_srgb(c1.r) * w1 + decode_srgb(c2.r) * w2;
            let g = decode_srgb(c1.g) * w1 + decode_srgb(c2.g) * w2;
            let b = decode_srgb(c1.b) * w1 + decode_srgb(c2.b) * w2;
            Rgba8::new(
                encode_srgb(r),
                encode_srgb(g),
                encode_srgb(b),
                quantize_u8(a_out),
            )
        }
        ColorSpace::Hsl => {
            let (h1, s1, l1) = srgb_to_hsl(c1);
            let (h2, s2, l2) = srgb_to_hsl(c2);
            let h = interpolate_hue(h1, h2, w2, hue.unwrap_or(HueInterpolation::Shorter));
            let s = s1 * w1 + s2 * w2;
            let l = l1 * w1 + l2 * w2;
            hsl_to_srgb(h as f32, (s * 100.0) as f32, (l * 100.0) as f32, Some(a_out as f32))
        }
    }
}

fn srgb_to_hsl(c: Rgba8) -> (f64, f64, f64) {
    let r = f64::from(c.r) / 255.0;
    let g = f64::from(c.g) / 255.0;
    let b = f64::from(c.b) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d <= 1e-9 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let mut h = if (max - r).abs() < 1e-9 {
        ((g - b) / d) + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-9 {
        ((b - r) / d) + 2.0
    } else {
        ((r - g) / d) + 4.0
    };
    h *= 60.0;
    (h, s, l)
}

/// Resolves a CSS named color keyword with zero heap allocations.
pub(crate) fn lookup_named_color(name: &str) -> Option<Rgba8> {
    if name.eq_ignore_ascii_case("transparent") {
        return Some(Rgba8::new(0, 0, 0, 0));
    }
    const NAMED: &[(&str, u32)] = &[
        ("white", 0xffffff),
        ("black", 0x000000),
        ("red", 0xff0000),
        ("green", 0x008000),
        ("blue", 0x0000ff),
        ("yellow", 0xffff00),
        ("orange", 0xffa500),
        ("purple", 0x800080),
        ("pink", 0xffc0cb),
        ("cyan", 0x00ffff),
        ("aqua", 0x00ffff),
        ("magenta", 0xff00ff),
        ("fuchsia", 0xff00ff),
        ("gray", 0x808080),
        ("grey", 0x808080),
        ("silver", 0xc0c0c0),
        ("navy", 0x000080),
        ("teal", 0x008080),
        ("maroon", 0x800000),
        ("olive", 0x808000),
        ("lime", 0x00ff00),
        ("rebeccapurple", 0x663399),
    ];
    let (_, hex) = NAMED.iter().find(|(k, _)| name.eq_ignore_ascii_case(k))?;
    Some(Rgba8::new(
        ((hex >> 16) & 0xFF) as u8,
        ((hex >> 8) & 0xFF) as u8,
        (hex & 0xFF) as u8,
        255,
    ))
}

/// Evaluates a parsed [`CssColorExpr`] to an 8-bit sRGBA value, optionally resolving `var(--name)`
/// through `resolve_var`.
pub(crate) fn eval_color_expr<F>(
    expr: &CssColorExpr,
    is_dark: bool,
    resolve_var: &F,
    depth: usize,
) -> Result<Rgba8, String>
where
    F: Fn(&str, usize) -> Option<Result<CssValue, String>>,
{
    if depth > 16 {
        return Err("cyclic `var()` reference while resolving color expression".to_owned());
    }
    match expr {
        CssColorExpr::Hex(rgba) => Ok(*rgba),
        CssColorExpr::Rgb { r, g, b, alpha } => Ok(rgb_to_srgb(*r, *g, *b, *alpha)),
        CssColorExpr::Hsl { h, s, l, alpha } => Ok(hsl_to_srgb(*h, *s, *l, *alpha)),
        CssColorExpr::Oklch { l, c, h, alpha } => Ok(oklch_to_srgb(*l, *c, *h, *alpha)),
        CssColorExpr::Oklab { l, a, b, alpha } => Ok(oklab_to_srgb(*l, *a, *b, *alpha)),
        CssColorExpr::LightDark { light, dark } => {
            if is_dark {
                eval_color_expr(dark, is_dark, resolve_var, depth + 1)
            } else {
                eval_color_expr(light, is_dark, resolve_var, depth + 1)
            }
        }
        CssColorExpr::ColorMix {
            space,
            hue,
            first,
            second,
        } => {
            let c1 = eval_color_expr(&first.color, is_dark, resolve_var, depth + 1)?;
            let c2 = eval_color_expr(&second.color, is_dark, resolve_var, depth + 1)?;
            Ok(mix_colors(
                *space,
                *hue,
                c1,
                first.percent,
                c2,
                second.percent,
            ))
        }
        CssColorExpr::Var { name, fallback } => {
            if let Some(res) = resolve_var(name, depth + 1) {
                match res? {
                    CssValue::Color(c) => {
                        return eval_color_expr(&c, is_dark, resolve_var, depth + 1);
                    }
                    CssValue::Var {
                        name: next_name,
                        fallback: next_fb,
                    } => {
                        let chained = CssColorExpr::Var {
                            name: next_name,
                            fallback: next_fb,
                        };
                        return eval_color_expr(&chained, is_dark, resolve_var, depth + 1);
                    }
                    other => {
                        return Err(format!(
                            "CSS variable `{name}` resolved to non-color value `{other:?}`"
                        ));
                    }
                }
            }
            if let Some(fb) = fallback {
                if let CssValue::Color(c) = fb.as_ref() {
                    return eval_color_expr(c, is_dark, resolve_var, depth + 1);
                }
                if let CssValue::Var { name: fnm, fallback: ffb } = fb.as_ref() {
                    let wrapped = CssColorExpr::Var {
                        name: fnm.clone(),
                        fallback: ffb.clone(),
                    };
                    return eval_color_expr(&wrapped, is_dark, resolve_var, depth + 1);
                }
            }
            Err(format!("unresolved CSS color variable `{name}`"))
        }
        CssColorExpr::Named(name) => lookup_named_color(name)
            .ok_or_else(|| format!("unsupported CSS named color `{name}`")),
    }
}

/// Returns `true` when `expr` depends on dark/light polarity or CSS `var(...)`.
pub(crate) fn color_expr_is_dynamic(expr: &CssColorExpr) -> bool {
    match expr {
        CssColorExpr::LightDark { .. } | CssColorExpr::Var { .. } => true,
        CssColorExpr::ColorMix { first, second, .. } => {
            color_expr_is_dynamic(&first.color) || color_expr_is_dynamic(&second.color)
        }
        _ => false,
    }
}
