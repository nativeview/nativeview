//! CSS color expression evaluation and CSS Color 5 `color-mix` math.
//!
//! Reuses [`nativeview_style::color`] (`Oklch`, `mix_oklab`, `mix_srgb`, `scale_alpha`) so CLI
//! theme imports produce bit-for-bit identical sRGB colors to the compile-time macros and runtime.

use nativeview_abi::ColorRgba;
use nativeview_style::color::{mix_oklab, mix_srgb, scale_alpha, Oklch};
use nativeview_style_syntax::{ByteSpan, ColorExpr, ColorSpace, CssValue, HueInterpolation};

use super::resolve::{format_span_err, DeclMap};

/// Evaluates a parsed [`ColorExpr`] to an 8-bit sRGBA [`ColorRgba`].
pub(crate) fn eval_color_expr(
    expr: &ColorExpr,
    span: ByteSpan,
    env: &DeclMap,
    is_dark: bool,
    depth: usize,
    src: &str,
    source_label: &str,
) -> Result<ColorRgba, String> {
    if depth > 16 {
        return Err(format_span_err(
            source_label,
            src,
            span,
            "cyclic `var()` reference while resolving color expression",
        ));
    }
    match expr {
        ColorExpr::Hex(rgba) => Ok(ColorRgba::rgba(rgba.r, rgba.g, rgba.b, rgba.a)),
        ColorExpr::Rgb { r, g, b, alpha } => Ok(rgb_to_color(*r, *g, *b, *alpha)),
        ColorExpr::Hsl { h, s, l, alpha } => Ok(hsl_to_color(*h, *s, *l, *alpha)),
        ColorExpr::Oklch { l, c, h, alpha } => {
            let base = Oklch::new(*l, *c, *h);
            Ok(match alpha {
                Some(a) => base.to_srgb_alpha(*a),
                None => base.to_srgb(),
            })
        }
        ColorExpr::Oklab { l, a, b, alpha } => {
            let c = f64::from(*a).hypot(f64::from(*b)) as f32;
            let h = f64::from(*b).atan2(f64::from(*a)).to_degrees() as f32;
            let base = Oklch::new(*l, c, h);
            Ok(match alpha {
                Some(al) => base.to_srgb_alpha(*al),
                None => base.to_srgb(),
            })
        }
        ColorExpr::LightDark { light, dark } => {
            let chosen = if is_dark { dark } else { light };
            eval_color_expr(chosen, span, env, is_dark, depth + 1, src, source_label)
        }
        ColorExpr::ColorMix {
            space,
            hue,
            first,
            second,
        } => {
            let c1 = eval_color_expr(
                &first.color,
                span,
                env,
                is_dark,
                depth + 1,
                src,
                source_label,
            )?;
            let c2 = eval_color_expr(
                &second.color,
                span,
                env,
                is_dark,
                depth + 1,
                src,
                source_label,
            )?;
            Ok(mix_colors(
                *space,
                *hue,
                c1,
                first.percent,
                c2,
                second.percent,
            ))
        }
        ColorExpr::Var { name, fallback } => {
            if let Some((target, target_span)) = env.get(name) {
                match target {
                    CssValue::Color(c) => {
                        return eval_color_expr(
                            c,
                            *target_span,
                            env,
                            is_dark,
                            depth + 1,
                            src,
                            source_label,
                        );
                    }
                    CssValue::Var {
                        name: inner_name,
                        fallback: inner_fb,
                    } => {
                        let wrapped = ColorExpr::Var {
                            name: inner_name.clone(),
                            fallback: inner_fb.clone(),
                        };
                        return eval_color_expr(
                            &wrapped,
                            *target_span,
                            env,
                            is_dark,
                            depth + 1,
                            src,
                            source_label,
                        );
                    }
                    other => {
                        return Err(format_span_err(
                            source_label,
                            src,
                            span,
                            format!("CSS variable `{name}` resolved to non-color value `{other:?}`"),
                        ));
                    }
                }
            }
            if let Some(fb) = fallback {
                match fb.as_ref() {
                    CssValue::Color(c) => {
                        return eval_color_expr(
                            c,
                            span,
                            env,
                            is_dark,
                            depth + 1,
                            src,
                            source_label,
                        );
                    }
                    CssValue::Var {
                        name: fnm,
                        fallback: ffb,
                    } => {
                        let wrapped = ColorExpr::Var {
                            name: fnm.clone(),
                            fallback: ffb.clone(),
                        };
                        return eval_color_expr(
                            &wrapped,
                            span,
                            env,
                            is_dark,
                            depth + 1,
                            src,
                            source_label,
                        );
                    }
                    _ => {}
                }
            }
            Err(format_span_err(
                source_label,
                src,
                span,
                format!("unresolved CSS color variable `{name}`"),
            ))
        }
        ColorExpr::Named(name) => lookup_named_color(name).ok_or_else(|| {
            format_span_err(
                source_label,
                src,
                span,
                format!("unsupported CSS named color `{name}`"),
            )
        }),
    }
}

fn quantize_u8(v: f64) -> u8 {
    let clamped = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    (clamped * 255.0 + 0.5) as u8
}

fn rgb_to_color(r: f32, g: f32, b: f32, alpha: Option<f32>) -> ColorRgba {
    let ch = |v: f32| -> u8 {
        if v.is_finite() {
            (v.clamp(0.0, 255.0) + 0.5) as u8
        } else {
            0
        }
    };
    let a = alpha.map_or(255, |v| quantize_u8(f64::from(v)));
    ColorRgba::rgba(ch(r), ch(g), ch(b), a)
}

fn hsl_to_color(h: f32, s: f32, l: f32, alpha: Option<f32>) -> ColorRgba {
    let h = if h.is_finite() {
        ((f64::from(h) % 360.0) + 360.0) % 360.0
    } else {
        0.0
    };
    let s = if s.is_finite() {
        (f64::from(s) / 100.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let l = if l.is_finite() {
        (f64::from(l) / 100.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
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
    let a = alpha.map_or(255, |v| quantize_u8(f64::from(v)));
    ColorRgba::rgba(
        quantize_u8(r1 + m),
        quantize_u8(g1 + m),
        quantize_u8(b1 + m),
        a,
    )
}

fn normalize_mix_weights(pct1: Option<f32>, pct2: Option<f32>) -> (f64, f64, f64) {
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
    let alpha_mult = sum.min(1.0);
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

fn mix_colors(
    space: ColorSpace,
    hue: Option<HueInterpolation>,
    c1: ColorRgba,
    pct1: Option<f32>,
    c2: ColorRgba,
    pct2: Option<f32>,
) -> ColorRgba {
    let (p1, p2, alpha_mult) = normalize_mix_weights(pct1, pct2);
    if alpha_mult <= 1e-9 {
        return ColorRgba::TRANSPARENT;
    }
    match space {
        ColorSpace::Oklab => {
            let mixed = mix_oklab(c1, c2, p1 as f32);
            scale_alpha(mixed, alpha_mult as f32)
        }
        ColorSpace::Srgb | ColorSpace::DisplayP3 => {
            let mixed = mix_srgb(c1, c2, p1 as f32);
            scale_alpha(mixed, alpha_mult as f32)
        }
        ColorSpace::Oklch => {
            let Some((w1, w2, a_out)) = premul_weights(c1.a, c2.a, p1, p2, alpha_mult) else {
                return ColorRgba::TRANSPARENT;
            };
            let o1 = Oklch::from_srgb(c1);
            let o2 = Oklch::from_srgb(c2);
            let l = f64::from(o1.l) * w1 + f64::from(o2.l) * w2;
            let c = f64::from(o1.c) * w1 + f64::from(o2.c) * w2;
            let h = if o1.c < 1e-5 {
                f64::from(o2.h)
            } else if o2.c < 1e-5 {
                f64::from(o1.h)
            } else {
                interpolate_hue(
                    f64::from(o1.h),
                    f64::from(o2.h),
                    w2,
                    hue.unwrap_or(HueInterpolation::Shorter),
                )
            };
            Oklch::new(l as f32, c as f32, h as f32).to_srgb_alpha(a_out as f32)
        }
        ColorSpace::SrgbLinear => {
            let Some((w1, w2, a_out)) = premul_weights(c1.a, c2.a, p1, p2, alpha_mult) else {
                return ColorRgba::TRANSPARENT;
            };
            let decode = |v: u8| {
                let s = f64::from(v) / 255.0;
                if s <= 0.040_45 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            };
            let encode = |v: f64| {
                let c = v.clamp(0.0, 1.0);
                let s = if c <= 0.003_130_8 {
                    12.92 * c
                } else {
                    1.055 * c.powf(1.0 / 2.4) - 0.055
                };
                quantize_u8(s)
            };
            ColorRgba::rgba(
                encode(decode(c1.r) * w1 + decode(c2.r) * w2),
                encode(decode(c1.g) * w1 + decode(c2.g) * w2),
                encode(decode(c1.b) * w1 + decode(c2.b) * w2),
                quantize_u8(a_out),
            )
        }
        ColorSpace::Hsl => {
            let Some((w1, w2, a_out)) = premul_weights(c1.a, c2.a, p1, p2, alpha_mult) else {
                return ColorRgba::TRANSPARENT;
            };
            let (h1, s1, l1) = srgb_to_hsl(c1);
            let (h2, s2, l2) = srgb_to_hsl(c2);
            let h = interpolate_hue(h1, h2, w2, hue.unwrap_or(HueInterpolation::Shorter));
            let s = s1 * w1 + s2 * w2;
            let l = l1 * w1 + l2 * w2;
            hsl_to_color(h as f32, (s * 100.0) as f32, (l * 100.0) as f32, Some(a_out as f32))
        }
    }
}

fn premul_weights(a1_u8: u8, a2_u8: u8, p1: f64, p2: f64, alpha_mult: f64) -> Option<(f64, f64, f64)> {
    let a1 = f64::from(a1_u8) / 255.0;
    let a2 = f64::from(a2_u8) / 255.0;
    let a_pre = p1 * a1 + p2 * a2;
    let a_out = (a_pre * alpha_mult).clamp(0.0, 1.0);
    if a_pre <= 1e-9 || a_out <= 1e-9 {
        return None;
    }
    Some(((p1 * a1) / a_pre, (p2 * a2) / a_pre, a_out))
}

fn srgb_to_hsl(c: ColorRgba) -> (f64, f64, f64) {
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
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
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

fn lookup_named_color(name: &str) -> Option<ColorRgba> {
    if name.eq_ignore_ascii_case("transparent") {
        return Some(ColorRgba::TRANSPARENT);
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
    Some(ColorRgba::rgb(
        ((hex >> 16) & 0xFF) as u8,
        ((hex >> 8) & 0xFF) as u8,
        (hex & 0xFF) as u8,
    ))
}
