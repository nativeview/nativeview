//! Compile-time CSS color conversion (OKLCH, OKLab, Relative OKLCH, HSL, RGB, Hex, Named,
//! `color-mix`, `light-dark`) producing quantized 8-bit sRGBA values.
//!
//! All OKLCH/OKLab conversion and gamut-mapping math delegates to the single-source `const fn`
//! core in [`nativeview_abi::oklch`] so compile-time and runtime colors are bit-identical.

use nativeview_abi::num::quantize_u8;
use nativeview_abi::oklch::{
    decode_srgb_channel, encode_srgb_channel, oklab_to_srgb_rgba, oklch_to_srgb_rgba,
    scale_alpha_rgba, srgb_to_oklab, srgb_to_oklch,
};
use nativeview_abi::ColorRgba;

use crate::css::{
    CssColorExpr, CssColorMixSpace, CssValue, HueInterpolation, OklchChannel, RelativeChannelExpr,
    Rgba8,
};
use crate::eval::relative_color::eval_relative_channel_calc;

#[inline]
const fn to_rgba8(c: ColorRgba) -> Rgba8 {
    Rgba8::new(c.r, c.g, c.b, c.a)
}

#[inline]
const fn to_color_rgba(c: Rgba8) -> ColorRgba {
    ColorRgba::rgba(c.r, c.g, c.b, c.a)
}

/// Multiplies `c`'s alpha channel by `factor` (`0.0..=1.0`).
pub fn scale_alpha(c: Rgba8, factor: f32) -> Rgba8 {
    to_rgba8(scale_alpha_rgba(to_color_rgba(c), factor))
}

/// Converts OKLab `(l, a, b)` + optional alpha (`0.0..=1.0`) to gamut-mapped sRGBA.
pub fn oklab_to_srgb(l: f32, a: f32, b: f32, alpha: Option<f32>) -> Rgba8 {
    let a_u8 = alpha.map_or(255, |v| quantize_u8(f64::from(v)));
    to_rgba8(oklab_to_srgb_rgba(l, a, b, a_u8))
}

/// Converts OKLCH `(l, c, h)` + optional alpha (`0.0..=1.0`) to gamut-mapped sRGBA.
pub fn oklch_to_srgb(l: f32, c: f32, h: f32, alpha: Option<f32>) -> Rgba8 {
    let a_u8 = alpha.map_or(255, |v| quantize_u8(f64::from(v)));
    to_rgba8(oklch_to_srgb_rgba(l, c, h, a_u8))
}

/// Converts HSL `(h deg, s %, l %)` + optional alpha (`0.0..=1.0`) to sRGBA.
pub fn hsl_to_srgb(h: f32, s: f32, l: f32, alpha: Option<f32>) -> Rgba8 {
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
pub fn rgb_to_srgb(r: f32, g: f32, b: f32, alpha: Option<f32>) -> Rgba8 {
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
pub fn normalize_mix_weights(pct1: Option<f32>, pct2: Option<f32>) -> (f64, f64, f64) {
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
pub fn mix_colors(
    space: CssColorMixSpace,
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
        CssColorMixSpace::Oklab => {
            let [l1, oa1, ob1] = srgb_to_oklab(c1.r, c1.g, c1.b);
            let [l2, oa2, ob2] = srgb_to_oklab(c2.r, c2.g, c2.b);
            oklab_to_srgb(
                (l1 * w1 + l2 * w2) as f32,
                (oa1 * w1 + oa2 * w2) as f32,
                (ob1 * w1 + ob2 * w2) as f32,
                Some(a_out as f32),
            )
        }
        CssColorMixSpace::Oklch => {
            let [l1, ch1, h1] = srgb_to_oklch(c1.r, c1.g, c1.b);
            let [l2, ch2, h2] = srgb_to_oklch(c2.r, c2.g, c2.b);
            let l = f64::from(l1) * w1 + f64::from(l2) * w2;
            let c = f64::from(ch1) * w1 + f64::from(ch2) * w2;
            let h = if f64::from(ch1) < 1e-5 {
                f64::from(h2)
            } else if f64::from(ch2) < 1e-5 {
                f64::from(h1)
            } else {
                interpolate_hue(
                    f64::from(h1),
                    f64::from(h2),
                    w2,
                    hue.unwrap_or(HueInterpolation::Shorter),
                )
            };
            oklch_to_srgb(l as f32, c as f32, h as f32, Some(a_out as f32))
        }
        CssColorMixSpace::Srgb | CssColorMixSpace::DisplayP3 => {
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
        CssColorMixSpace::SrgbLinear => {
            let r = decode_srgb_channel(c1.r) * w1 + decode_srgb_channel(c2.r) * w2;
            let g = decode_srgb_channel(c1.g) * w1 + decode_srgb_channel(c2.g) * w2;
            let b = decode_srgb_channel(c1.b) * w1 + decode_srgb_channel(c2.b) * w2;
            Rgba8::new(
                encode_srgb_channel(r),
                encode_srgb_channel(g),
                encode_srgb_channel(b),
                quantize_u8(a_out),
            )
        }
        CssColorMixSpace::Hsl => {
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
pub fn lookup_named_color(name: &str) -> Option<Rgba8> {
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

fn eval_relative_channel(
    expr: &RelativeChannelExpr,
    target: OklchChannel,
    channels: [f64; 4],
) -> Result<f64, String> {
    match expr {
        RelativeChannelExpr::Channel(OklchChannel::L) => Ok(channels[0]),
        RelativeChannelExpr::Channel(OklchChannel::C) => Ok(channels[1]),
        RelativeChannelExpr::Channel(OklchChannel::H) => Ok(channels[2]),
        RelativeChannelExpr::Channel(OklchChannel::Alpha) => Ok(channels[3]),
        RelativeChannelExpr::Literal(v) => Ok(f64::from(*v)),
        RelativeChannelExpr::Calc(raw) => eval_relative_channel_calc(raw, target, channels),
    }
}

/// Evaluates `expr` directly to floating-point OKLCH + alpha `[l, c, h, a]` when the origin is
/// already in OKLCH/OKLab space (avoiding 8-bit sRGB quantization loss and preserving explicit hue
/// when `c == 0`), falling back to [`eval_color_expr`] + `srgb_to_oklch` for sRGB/HSL origins.
fn eval_color_to_oklch<F>(
    expr: &CssColorExpr,
    is_dark: bool,
    resolve_var: &F,
    depth: usize,
) -> Result<[f64; 4], String>
where
    F: Fn(&str, usize) -> Option<Result<CssValue, String>>,
{
    if depth > 16 {
        return Err("cyclic `var()` reference while resolving color expression".to_owned());
    }
    match expr {
        CssColorExpr::Oklch { l, c, h, alpha } => Ok([
            f64::from(*l).clamp(0.0, 1.0),
            f64::from(*c).max(0.0),
            f64::from(*h),
            f64::from(alpha.unwrap_or(1.0)).clamp(0.0, 1.0),
        ]),
        CssColorExpr::Oklab { l, a, b, alpha } => {
            let oa = f64::from(*a);
            let ob = f64::from(*b);
            let c = oa.hypot(ob);
            let h = if c < 1e-6 {
                0.0
            } else {
                ob.atan2(oa).to_degrees().rem_euclid(360.0)
            };
            Ok([
                f64::from(*l).clamp(0.0, 1.0),
                c,
                h,
                f64::from(alpha.unwrap_or(1.0)).clamp(0.0, 1.0),
            ])
        }
        CssColorExpr::RelativeOklch {
            origin,
            l,
            c,
            h,
            alpha,
        } => {
            let channels = eval_color_to_oklch(origin, is_dark, resolve_var, depth + 1)?;
            let out_l = eval_relative_channel(l, OklchChannel::L, channels)?.clamp(0.0, 1.0);
            let out_c = eval_relative_channel(c, OklchChannel::C, channels)?.max(0.0);
            let out_h = eval_relative_channel(h, OklchChannel::H, channels)?;
            let out_a = match alpha {
                Some(a_expr) => {
                    eval_relative_channel(a_expr, OklchChannel::Alpha, channels)?.clamp(0.0, 1.0)
                }
                None => channels[3],
            };
            Ok([out_l, out_c, out_h, out_a])
        }
        CssColorExpr::LightDark { light, dark } => {
            if is_dark {
                eval_color_to_oklch(dark, is_dark, resolve_var, depth + 1)
            } else {
                eval_color_to_oklch(light, is_dark, resolve_var, depth + 1)
            }
        }
        CssColorExpr::Var { name, fallback } => {
            if let Some(res) = resolve_var(name, depth + 1) {
                match res? {
                    CssValue::Color(c) => {
                        return eval_color_to_oklch(&c, is_dark, resolve_var, depth + 1);
                    }
                    CssValue::Var {
                        name: next_name,
                        fallback: next_fb,
                    } => {
                        let chained = CssColorExpr::Var {
                            name: next_name,
                            fallback: next_fb,
                        };
                        return eval_color_to_oklch(&chained, is_dark, resolve_var, depth + 1);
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
                    return eval_color_to_oklch(c, is_dark, resolve_var, depth + 1);
                }
                if let CssValue::Var {
                    name: fnm,
                    fallback: ffb,
                } = fb.as_ref()
                {
                    let wrapped = CssColorExpr::Var {
                        name: fnm.clone(),
                        fallback: ffb.clone(),
                    };
                    return eval_color_to_oklch(&wrapped, is_dark, resolve_var, depth + 1);
                }
            }
            Err(format!("unresolved CSS color variable `{name}`"))
        }
        _ => {
            let base = eval_color_expr(expr, is_dark, resolve_var, depth + 1)?;
            let [ol, oc, oh] = srgb_to_oklch(base.r, base.g, base.b);
            Ok([
                f64::from(ol),
                f64::from(oc),
                f64::from(oh),
                f64::from(base.a) / 255.0,
            ])
        }
    }
}

/// Evaluates a parsed [`CssColorExpr`] to an 8-bit sRGBA value, optionally resolving `var(--name)`
/// through `resolve_var`.
pub fn eval_color_expr<F>(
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
        CssColorExpr::RelativeOklch { .. } => {
            let [out_l, out_c, out_h, out_a] =
                eval_color_to_oklch(expr, is_dark, resolve_var, depth)?;
            Ok(oklch_to_srgb(
                out_l as f32,
                out_c as f32,
                out_h as f32,
                Some(out_a as f32),
            ))
        }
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
                if let CssValue::Var {
                    name: fnm,
                    fallback: ffb,
                } = fb.as_ref()
                {
                    let wrapped = CssColorExpr::Var {
                        name: fnm.clone(),
                        fallback: ffb.clone(),
                    };
                    return eval_color_expr(&wrapped, is_dark, resolve_var, depth + 1);
                }
            }
            Err(format!("unresolved CSS color variable `{name}`"))
        }
        CssColorExpr::Named(name) => {
            lookup_named_color(name).ok_or_else(|| format!("unsupported CSS named color `{name}`"))
        }
    }
}

/// Returns `true` when `expr` depends on dark/light polarity or CSS `var(...)`.
pub fn color_expr_is_dynamic(expr: &CssColorExpr) -> bool {
    match expr {
        CssColorExpr::LightDark { .. } | CssColorExpr::Var { .. } => true,
        CssColorExpr::ColorMix { first, second, .. } => {
            color_expr_is_dynamic(&first.color) || color_expr_is_dynamic(&second.color)
        }
        CssColorExpr::RelativeOklch { origin, .. } => color_expr_is_dynamic(origin),
        _ => false,
    }
}

/// Returns `true` when `expr` contains a `light-dark(...)` branch.
pub fn color_expr_uses_light_dark(expr: &CssColorExpr) -> bool {
    match expr {
        CssColorExpr::LightDark { .. } => true,
        CssColorExpr::ColorMix { first, second, .. } => {
            color_expr_uses_light_dark(&first.color) || color_expr_uses_light_dark(&second.color)
        }
        CssColorExpr::RelativeOklch { origin, .. } => color_expr_uses_light_dark(origin),
        CssColorExpr::Var {
            fallback: Some(fb), ..
        } => value_uses_light_dark(fb),
        _ => false,
    }
}

/// Returns `true` when `val` contains a `light-dark(...)` expression.
pub fn value_uses_light_dark(val: &CssValue) -> bool {
    match val {
        CssValue::Color(expr) => color_expr_uses_light_dark(expr),
        CssValue::Var {
            fallback: Some(fb), ..
        } => value_uses_light_dark(fb),
        _ => false,
    }
}
