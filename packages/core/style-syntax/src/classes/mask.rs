//! Tailwind v4 `mix-blend-*` and `mask-*` (`mask-none`, `mask-alpha`, `mask-luminance`,
//! directional linear fade `mask-{t,b,l,r,x,y}-{from,to}-*`, `mask-linear-*`, `mask-radial*`,
//! `mask-conic*`, and `mask-[url(...)]`) utility parsers.

use nativeview_tables::tables::{BlendMode, MaskImage, MaskMode};

use crate::classes::color::{try_parse_color_spec, ColorSpec};
use crate::classes::parse_util::{decode_tailwind_underscores, parse_strict_non_neg_f32};
use crate::classes::utility::UtilityDecl;
use crate::error::StyleSyntaxError;
use crate::span::ByteSpan;

/// Target direction or gradient kind for `mask-*-{from,to}-*` stop utilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaskEdge {
    /// `mask-t-*` (bottom-to-top fade, `0deg`)
    Top,
    /// `mask-b-*` (top-to-bottom fade, `180deg`)
    Bottom,
    /// `mask-l-*` (right-to-left fade, `270deg`)
    Left,
    /// `mask-r-*` (left-to-right fade, `90deg`)
    Right,
    /// `mask-x-*` (horizontal dual-edge fade, 4-stop linear `90deg`)
    X,
    /// `mask-y-*` (vertical dual-edge fade, 4-stop linear `180deg`)
    Y,
    /// `mask-linear-*` (custom-angle linear gradient mask)
    Linear,
    /// `mask-radial-*` (elliptical radial gradient mask)
    Radial,
    /// `mask-conic-*` (angular sweep conic gradient mask)
    Conic,
}

/// Bound slot for `mask-*-from-*` / `mask-*-to-*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaskStopBound {
    /// Starting opaque/from stop (`-from-*`).
    From,
    /// Ending transparent/to stop (`-to-*`).
    To,
}

/// Value carried by a `mask-*-{from,to}-*` utility.
#[derive(Debug, Clone, PartialEq)]
pub enum MaskStopValue {
    /// Normalized stop offset in `0.0..=1.0` (e.g. `50%` -> `0.5`).
    Position(f32),
    /// Explicit stop color (e.g. `black`, `white`, `transparent`, `black/50`, `#fff`).
    Color(ColorSpec),
}

/// Attempts to parse `mix-blend-*`, `mask-*`, or `-mask-{linear,conic}-*`.
pub(crate) fn try_parse_blend_or_mask(
    raw: &str,
    span: ByteSpan,
) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    if let Some(rest) = raw.strip_prefix("mix-blend-") {
        return parse_mix_blend_mode(rest, raw, span).map(Some);
    }

    let (negative, unsigned) = match raw.strip_prefix('-') {
        Some(rest) if rest.starts_with("mask-") => (true, rest),
        _ => (false, raw),
    };
    let Some(rest) = unsigned.strip_prefix("mask-") else {
        return Ok(None);
    };

    if negative {
        if let Some(ang_str) = rest.strip_prefix("linear-") {
            return parse_mask_angle(ang_str, true, raw, span)
                .map(|deg| Some(UtilityDecl::MaskLinearAngle(deg)));
        }
        if let Some(ang_str) = rest.strip_prefix("conic-") {
            return parse_mask_angle(ang_str, true, raw, span)
                .map(|deg| Some(UtilityDecl::MaskConicAngle(deg)));
        }
        return Err(StyleSyntaxError::new(
            span,
            format!("cannot negate mask utility `{raw}`"),
        ));
    }

    match rest {
        "none" => return Ok(Some(UtilityDecl::MaskNone)),
        "alpha" => return Ok(Some(UtilityDecl::MaskMode(MaskMode::Alpha))),
        "luminance" => return Ok(Some(UtilityDecl::MaskMode(MaskMode::Luminance))),
        "radial" | "radial-circle" | "radial-ellipse" => {
            return Ok(Some(UtilityDecl::MaskRadial { rx: 1.0, ry: 1.0 }));
        }
        "conic" => return Ok(Some(UtilityDecl::MaskConicAngle(0.0))),
        _ => {}
    }

    // Arbitrary `mask-[url(...)]`
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return parse_arbitrary_mask_url(inner, raw, span).map(Some);
    }

    // Radial center position (`mask-radial-at-*`)
    if let Some(pos_str) = rest.strip_prefix("radial-at-") {
        let (cx, cy) = parse_radial_at(pos_str, raw, span)?;
        return Ok(Some(UtilityDecl::MaskRadialAt { cx, cy }));
    }

    // Edge/gradient stop utilities (`mask-{t,b,l,r,x,y,linear,radial,conic}-{from,to}-*`)
    for (prefix, edge) in [
        ("t-", MaskEdge::Top),
        ("b-", MaskEdge::Bottom),
        ("l-", MaskEdge::Left),
        ("r-", MaskEdge::Right),
        ("x-", MaskEdge::X),
        ("y-", MaskEdge::Y),
        ("linear-", MaskEdge::Linear),
        ("radial-", MaskEdge::Radial),
        ("conic-", MaskEdge::Conic),
    ] {
        if let Some(after_edge) = rest.strip_prefix(prefix) {
            if let Some(val_str) = after_edge.strip_prefix("from-") {
                let value = parse_mask_stop_value(val_str, raw, span)?;
                return Ok(Some(UtilityDecl::MaskEdgeStop {
                    edge,
                    bound: MaskStopBound::From,
                    value,
                }));
            }
            if let Some(val_str) = after_edge.strip_prefix("to-") {
                let value = parse_mask_stop_value(val_str, raw, span)?;
                return Ok(Some(UtilityDecl::MaskEdgeStop {
                    edge,
                    bound: MaskStopBound::To,
                    value,
                }));
            }
            // Angle forms: `mask-linear-<deg>`, `mask-conic-<deg>`
            if edge == MaskEdge::Linear {
                return parse_mask_angle(after_edge, false, raw, span)
                    .map(|deg| Some(UtilityDecl::MaskLinearAngle(deg)));
            }
            if edge == MaskEdge::Conic {
                return parse_mask_angle(after_edge, false, raw, span)
                    .map(|deg| Some(UtilityDecl::MaskConicAngle(deg)));
            }
            if edge == MaskEdge::Radial
                && let Some(inner) = after_edge.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
            {
                let (rx, ry) = parse_radial_radii(inner, raw, span)?;
                return Ok(Some(UtilityDecl::MaskRadial { rx, ry }));
            }
        }
    }

    Err(StyleSyntaxError::new(
        span,
        format!("invalid mask utility `{raw}`"),
    ))
}

fn parse_mix_blend_mode(
    rest: &str,
    full: &str,
    span: ByteSpan,
) -> Result<UtilityDecl, StyleSyntaxError> {
    let mode = match rest {
        "normal" => BlendMode::Normal,
        "multiply" => BlendMode::Multiply,
        "screen" => BlendMode::Screen,
        "overlay" => BlendMode::Overlay,
        "darken" => BlendMode::Darken,
        "lighten" => BlendMode::Lighten,
        "color-dodge" => BlendMode::ColorDodge,
        "color-burn" => BlendMode::ColorBurn,
        "hard-light" => BlendMode::HardLight,
        "soft-light" => BlendMode::SoftLight,
        "difference" => BlendMode::Difference,
        "exclusion" => BlendMode::Exclusion,
        "hue" => BlendMode::Hue,
        "saturation" => BlendMode::Saturation,
        "color" => BlendMode::Color,
        "luminosity" => BlendMode::Luminosity,
        "plus-lighter" => BlendMode::PlusLighter,
        _ => {
            return Err(StyleSyntaxError::new(
                span,
                format!("unknown mix-blend-mode `{full}`"),
            ));
        }
    };
    Ok(UtilityDecl::MixBlendMode(mode))
}

fn parse_mask_angle(
    raw_val: &str,
    negative: bool,
    full: &str,
    span: ByteSpan,
) -> Result<f32, StyleSyntaxError> {
    let deg = if let Some(inner) = raw_val.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let s = inner.trim();
        let parsed = if let Some(n) = s.strip_suffix("deg") {
            n.parse::<f32>().ok()
        } else if let Some(n) = s.strip_suffix("turn") {
            n.parse::<f32>().ok().map(|v| v * 360.0)
        } else if let Some(n) = s.strip_suffix("rad") {
            n.parse::<f32>().ok().map(f32::to_degrees)
        } else if let Some(n) = s.strip_suffix("grad") {
            n.parse::<f32>().ok().map(|v| v * 0.9)
        } else {
            s.parse::<f32>().ok()
        };
        parsed.filter(|v| v.is_finite())
    } else {
        parse_strict_non_neg_f32(raw_val)
    };
    let Some(v) = deg else {
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid mask angle `{raw_val}` in `{full}`"),
        ));
    };
    Ok(if negative { -v } else { v })
}

fn parse_mask_stop_value(
    val_str: &str,
    full: &str,
    span: ByteSpan,
) -> Result<MaskStopValue, StyleSyntaxError> {
    let unwrapped = val_str
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(val_str)
        .trim();
    if let Some(num) = unwrapped.strip_suffix('%')
        && let Some(v) = parse_strict_non_neg_f32(num)
        && (0.0..=100.0).contains(&v)
    {
        return Ok(MaskStopValue::Position(v / 100.0));
    }
    if let Some(spec) = try_parse_color_spec(val_str, span)? {
        return Ok(MaskStopValue::Color(spec));
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid mask stop `{val_str}` in `{full}` (expected `<0..100>%` or a color)"),
    ))
}

fn parse_radial_at(pos: &str, full: &str, span: ByteSpan) -> Result<(f32, f32), StyleSyntaxError> {
    let named = match pos {
        "center" => Some((0.5, 0.5)),
        "top" => Some((0.5, 0.0)),
        "bottom" => Some((0.5, 1.0)),
        "left" => Some((0.0, 0.5)),
        "right" => Some((1.0, 0.5)),
        "top-left" => Some((0.0, 0.0)),
        "top-right" => Some((1.0, 0.0)),
        "bottom-left" => Some((0.0, 1.0)),
        "bottom-right" => Some((1.0, 1.0)),
        _ => None,
    };
    if let Some(pt) = named {
        return Ok(pt);
    }
    if let Some(inner) = pos.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let decoded = decode_tailwind_underscores(inner.trim());
        let toks: Vec<&str> = decoded.split_ascii_whitespace().collect();
        let parse_pct = |s: &str| -> Option<f32> {
            match s {
                "left" | "top" => Some(0.0),
                "center" => Some(0.5),
                "right" | "bottom" => Some(1.0),
                _ => s
                    .strip_suffix('%')
                    .and_then(|n| n.parse::<f32>().ok())
                    .filter(|v| v.is_finite())
                    .map(|v| v / 100.0),
            }
        };
        match toks.as_slice() {
            [a] => {
                if let Some(x) = parse_pct(a) {
                    return Ok((x, 0.5));
                }
            }
            [a, b] => {
                if let (Some(x), Some(y)) = (parse_pct(a), parse_pct(b)) {
                    return Ok((x, y));
                }
            }
            _ => {}
        }
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid radial mask center `{pos}` in `{full}`"),
    ))
}

fn parse_radial_radii(
    inner: &str,
    full: &str,
    span: ByteSpan,
) -> Result<(f32, f32), StyleSyntaxError> {
    let decoded = decode_tailwind_underscores(inner.trim());
    let toks: Vec<&str> = decoded.split_ascii_whitespace().collect();
    let parse_r = |s: &str| -> Option<f32> {
        let v = if let Some(p) = s.strip_suffix('%') {
            p.parse::<f32>().ok().map(|n| n / 100.0)
        } else {
            s.parse::<f32>().ok()
        }?;
        (v.is_finite() && v >= 0.0).then_some(v)
    };
    match toks.as_slice() {
        [a] => {
            if let Some(r) = parse_r(a) {
                return Ok((r, r));
            }
        }
        [a, b] => {
            if let (Some(rx), Some(ry)) = (parse_r(a), parse_r(b)) {
                return Ok((rx, ry));
            }
        }
        _ => {}
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid radial mask radii `[{inner}]` in `{full}`"),
    ))
}

fn parse_arbitrary_mask_url(
    inner: &str,
    full: &str,
    span: ByteSpan,
) -> Result<UtilityDecl, StyleSyntaxError> {
    let trimmed = inner.trim();
    let Some(body) = trimmed.strip_prefix("url(").and_then(|s| s.strip_suffix(')')) else {
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid arbitrary mask `{full}` (expected `mask-[url(...)]`)"),
        ));
    };
    let mut uri = body.trim();
    if let Some(unq) = uri
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| uri.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
    {
        uri = unq;
    }
    if !MaskImage::is_valid_uri(uri) {
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid or unsafe mask URI in `{full}`"),
        ));
    }
    Ok(UtilityDecl::MaskUrl(uri.to_owned()))
}
