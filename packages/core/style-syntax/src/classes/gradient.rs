//! Conic gradient (`bg-conic`, `bg-conic-<deg>`, `bg-conic/increasing`, `bg-conic-[...]`) and
//! gradient color-stop (`from-*`, `via-*`, `to-*`) utility parsers.

use crate::classes::color::{try_parse_color_spec, ColorSpec, ColorValue};
use crate::classes::parse_util::{decode_tailwind_underscores, parse_strict_non_neg_f32};
use crate::classes::utility::UtilityDecl;
use crate::css::color_expr::parse_color_expr;
use crate::error::StyleSyntaxError;
use crate::span::ByteSpan;

/// Color stop inside an arbitrary `bg-conic-[...]` gradient.
#[derive(Debug, Clone, PartialEq)]
pub struct ConicGradientStopSpec {
    /// Stop color specification.
    pub color: ColorSpec,
    /// Optional normalized stop position in `0.0..=1.0`.
    pub position: Option<f32>,
}

/// Parsed Tailwind v4 conic gradient (`bg-conic`, `bg-conic-90`, `-bg-conic-45`,
/// `bg-conic/increasing`, `bg-conic-[from_90deg_at_50%_50%,#ff0000_0%,#0000ff_100%]`).
#[derive(Debug, Clone, PartialEq)]
pub struct BgConicSpec {
    /// Normalized horizontal center (`0.0..=1.0`, default `0.5`).
    pub center_x: f32,
    /// Normalized vertical center (`0.0..=1.0`, default `0.5`).
    pub center_y: f32,
    /// Starting angle in degrees clockwise from 12 o'clock (default `0.0`).
    pub start_angle_deg: f32,
    /// Explicit inline stops when parsed from `bg-conic-[...]`; empty when stops come from
    /// companion `from-*` / `via-*` / `to-*` utilities.
    pub stops: Vec<ConicGradientStopSpec>,
}

/// Target slot for Tailwind gradient stop utilities (`from-*`, `via-*`, `to-*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GradientStopSlot {
    /// Starting stop (`from-*`, default `0.0`).
    From,
    /// Middle stop (`via-*`, default `0.5`).
    Via,
    /// Ending stop (`to-*`, default `1.0`).
    To,
}

/// Value for a `from-*`, `via-*`, or `to-*` gradient stop utility.
#[derive(Debug, Clone, PartialEq)]
pub enum GradientStopDecl {
    /// Stop color (`from-red-500`, `via-primary/80`, `to-[#00f]`).
    Color(ColorSpec),
    /// Normalized stop position in `0.0..=1.0` (`from-10%`, `via-50%`, `to-90%`).
    Position(f32),
}

/// Attempts to parse `bg-conic*`, `-bg-conic*`, `from-*`, `via-*`, or `to-*`.
pub(crate) fn try_parse_gradient(
    raw: &str,
    span: ByteSpan,
) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    if let Some(decl) = try_parse_bg_conic(raw, span)? {
        return Ok(Some(decl));
    }
    for (prefix, slot) in [
        ("from-", GradientStopSlot::From),
        ("via-", GradientStopSlot::Via),
        ("to-", GradientStopSlot::To),
    ] {
        if let Some(rest) = raw.strip_prefix(prefix) {
            return parse_gradient_stop_utility(slot, rest, raw, span).map(Some);
        }
    }
    Ok(None)
}

fn try_parse_bg_conic(
    raw: &str,
    span: ByteSpan,
) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    let (negative, unsigned) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw),
    };
    let Some(after) = unsigned.strip_prefix("bg-conic") else {
        return Ok(None);
    };
    if after.is_empty() {
        return Ok(Some(UtilityDecl::BgConic(BgConicSpec {
            center_x: 0.5,
            center_y: 0.5,
            start_angle_deg: 0.0,
            stops: Vec::new(),
        })));
    }
    if let Some(mod_tail) = after.strip_prefix('/') {
        let msg = if is_valid_conic_modifier(mod_tail) {
            format!(
                "conic gradient interpolation modifier `/{mod_tail}` in `{raw}` is not supported yet (BackgroundFill::Conic uses sRGB stop interpolation)"
            )
        } else {
            format!("invalid conic gradient interpolation modifier `/{mod_tail}` in `{raw}`")
        };
        return Err(StyleSyntaxError::new(span, msg));
    }
    let Some(rest) = after.strip_prefix('-') else {
        return Ok(None);
    };
    let (base, modifier) = split_top_level_slash(rest);
    if let Some(m) = modifier {
        let msg = if is_valid_conic_modifier(m) {
            format!(
                "conic gradient interpolation modifier `/{m}` in `{raw}` is not supported yet (BackgroundFill::Conic uses sRGB stop interpolation)"
            )
        } else {
            format!("invalid conic gradient interpolation modifier `/{m}` in `{raw}`")
        };
        return Err(StyleSyntaxError::new(span, msg));
    }
    if let Some(inner) = base.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        if negative {
            return Err(StyleSyntaxError::new(
                span,
                format!("cannot negate arbitrary conic gradient `{raw}`"),
            ));
        }
        return parse_arbitrary_bg_conic(inner, raw, span).map(|s| Some(UtilityDecl::BgConic(s)));
    }
    if let Some(deg) = parse_strict_non_neg_f32(base) {
        return Ok(Some(UtilityDecl::BgConic(BgConicSpec {
            center_x: 0.5,
            center_y: 0.5,
            start_angle_deg: if negative { -deg } else { deg },
            stops: Vec::new(),
        })));
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid conic gradient `{raw}` (expected `bg-conic`, `bg-conic-<deg>`, or `bg-conic-[...]`)"),
    ))
}

fn is_valid_conic_modifier(m: &str) -> bool {
    matches!(
        m,
        "increasing" | "decreasing" | "shorter" | "longer"
    ) || m.starts_with("in-")
}

fn split_top_level_slash(s: &str) -> (&str, Option<&str>) {
    let mut bracket_depth = 0usize;
    let mut paren_depth = 0usize;
    for (idx, b) in s.bytes().enumerate() {
        match b {
            b'[' => bracket_depth += 1,
            b']' => bracket_depth = bracket_depth.saturating_sub(1),
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b'/' if bracket_depth == 0 && paren_depth == 0 => {
                return (&s[..idx], Some(&s[idx + 1..]));
            }
            _ => {}
        }
    }
    (s, None)
}

fn parse_arbitrary_bg_conic(
    inner: &str,
    full: &str,
    span: ByteSpan,
) -> Result<BgConicSpec, StyleSyntaxError> {
    let decoded = decode_tailwind_underscores(inner.trim());
    let text = decoded.trim();
    if text.is_empty() {
        return Err(StyleSyntaxError::new(
            span,
            format!("empty arbitrary conic gradient `{full}`"),
        ));
    }
    let parts = split_top_level_commas(text);
    let mut start_angle_deg = 0.0f32;
    let mut center_x = 0.5f32;
    let mut center_y = 0.5f32;
    let mut stop_start = 0usize;

    if let Some(first) = parts.first() {
        let trimmed = first.trim();
        if trimmed.starts_with("from ") || trimmed.starts_with("at ") {
            parse_conic_prelude(trimmed, &mut start_angle_deg, &mut center_x, &mut center_y, full, span)?;
            stop_start = 1;
        }
    }

    let mut stops = Vec::new();
    for raw_stop in &parts[stop_start..] {
        let st = raw_stop.trim();
        if st.is_empty() {
            return Err(StyleSyntaxError::new(
                span,
                format!("empty color stop in `{full}`"),
            ));
        }
        stops.push(parse_conic_stop_item(st, full, span)?);
    }

    if !stops.is_empty() && stops.len() < 2 {
        return Err(StyleSyntaxError::new(
            span,
            format!("conic gradient `{full}` requires at least 2 color stops"),
        ));
    }

    Ok(BgConicSpec {
        center_x,
        center_y,
        start_angle_deg,
        stops,
    })
}

fn parse_conic_prelude(
    prelude: &str,
    start_angle_deg: &mut f32,
    center_x: &mut f32,
    center_y: &mut f32,
    full: &str,
    span: ByteSpan,
) -> Result<(), StyleSyntaxError> {
    let tokens: Vec<&str> = prelude.split_ascii_whitespace().collect();
    let mut idx = 0usize;
    while idx < tokens.len() {
        match tokens[idx] {
            "from" => {
                idx += 1;
                let Some(angle_tok) = tokens.get(idx) else {
                    return Err(StyleSyntaxError::new(
                        span,
                        format!("missing angle after `from` in `{full}`"),
                    ));
                };
                *start_angle_deg = parse_css_angle_deg(angle_tok).ok_or_else(|| {
                    StyleSyntaxError::new(
                        span,
                        format!("invalid conic start angle `{angle_tok}` in `{full}`"),
                    )
                })?;
                idx += 1;
            }
            "at" => {
                idx += 1;
                let Some(tok1) = tokens.get(idx).copied() else {
                    return Err(StyleSyntaxError::new(
                        span,
                        format!("missing center position after `at` in `{full}`"),
                    ));
                };
                idx += 1;
                let tok2 = tokens.get(idx).copied().filter(|t| *t != "from");
                if tok2.is_some() {
                    idx += 1;
                }
                let (cx, cy) = parse_conic_position(tok1, tok2).ok_or_else(|| {
                    StyleSyntaxError::new(
                        span,
                        format!("invalid conic center position in `{full}`"),
                    )
                })?;
                *center_x = cx;
                *center_y = cy;
            }
            other => {
                return Err(StyleSyntaxError::new(
                    span,
                    format!("unexpected token `{other}` in conic gradient header `{full}`"),
                ));
            }
        }
    }
    Ok(())
}

#[derive(Copy, Clone)]
enum PosToken {
    X(f32),
    Y(f32),
    Center,
    Pct(f32),
}

fn parse_pos_token(tok: &str) -> Option<PosToken> {
    match tok {
        "left" => Some(PosToken::X(0.0)),
        "right" => Some(PosToken::X(1.0)),
        "top" => Some(PosToken::Y(0.0)),
        "bottom" => Some(PosToken::Y(1.0)),
        "center" => Some(PosToken::Center),
        _ => {
            let pct = tok.strip_suffix('%')?.parse::<f32>().ok()?;
            pct.is_finite().then_some(PosToken::Pct(pct / 100.0))
        }
    }
}

/// CSS Values 4 `<position>` 1- or 2-value syntax (`at top`, `at top left`, `at 25% 75%`, `at -25% 125%`).
fn parse_conic_position(t1: &str, t2: Option<&str>) -> Option<(f32, f32)> {
    let p1 = parse_pos_token(t1)?;
    let Some(t2) = t2 else {
        return Some(match p1 {
            PosToken::X(x) | PosToken::Pct(x) => (x, 0.5),
            PosToken::Y(y) => (0.5, y),
            PosToken::Center => (0.5, 0.5),
        });
    };
    let p2 = parse_pos_token(t2)?;
    match (p1, p2) {
        (PosToken::X(x) | PosToken::Pct(x), PosToken::Y(y) | PosToken::Pct(y)) => Some((x, y)),
        (PosToken::X(x) | PosToken::Pct(x), PosToken::Center) => Some((x, 0.5)),
        (PosToken::Y(y), PosToken::X(x)) => Some((x, y)),
        (PosToken::Y(y), PosToken::Center) => Some((0.5, y)),
        (PosToken::Center, PosToken::X(x)) => Some((x, 0.5)),
        (PosToken::Center, PosToken::Y(y) | PosToken::Pct(y)) => Some((0.5, y)),
        (PosToken::Center, PosToken::Center) => Some((0.5, 0.5)),
        _ => None,
    }
}

fn parse_css_angle_deg(tok: &str) -> Option<f32> {
    let d = if let Some(n) = tok.strip_suffix("deg") {
        n.parse::<f32>().ok()
    } else if let Some(n) = tok.strip_suffix("turn") {
        n.parse::<f32>().ok().map(|v| v * 360.0)
    } else if let Some(n) = tok.strip_suffix("grad") {
        n.parse::<f32>().ok().map(|v| v * 0.9)
    } else if let Some(n) = tok.strip_suffix("rad") {
        n.parse::<f32>().ok().map(f32::to_degrees)
    } else if tok == "0" {
        Some(0.0)
    } else {
        None
    }?;
    d.is_finite().then_some(d)
}

fn parse_stop_position(tok: &str) -> Option<f32> {
    if let Some(pct) = tok.strip_suffix('%') {
        let v = pct.parse::<f32>().ok()?;
        return v.is_finite().then_some((v / 100.0).clamp(0.0, 1.0));
    }
    parse_css_angle_deg(tok).map(|deg| (deg / 360.0).clamp(0.0, 1.0))
}

fn parse_conic_stop_item(
    st: &str,
    full: &str,
    span: ByteSpan,
) -> Result<ConicGradientStopSpec, StyleSyntaxError> {
    // Split off an optional trailing position token outside parentheses (e.g. `rgb(255 0 0) 25%`).
    let (color_str, position) = split_trailing_stop_position(st);
    let color = if let Ok(expr) = parse_color_expr(color_str) {
        ColorSpec {
            color: ColorValue::Arbitrary(expr),
            alpha: None,
        }
    } else if let Some(spec) = try_parse_color_spec(color_str, span)? {
        spec
    } else {
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid conic gradient color stop `{st}` in `{full}`"),
        ));
    };
    Ok(ConicGradientStopSpec { color, position })
}

fn split_trailing_stop_position(st: &str) -> (&str, Option<f32>) {
    let mut paren_depth = 0usize;
    let mut last_ws = None;
    for (idx, b) in st.bytes().enumerate() {
        match b {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b' ' | b'\t' if paren_depth == 0 => last_ws = Some(idx),
            _ => {}
        }
    }
    if let Some(ws) = last_ws {
        let tail = st[ws + 1..].trim();
        if let Some(pos) = parse_stop_position(tail) {
            return (st[..ws].trim(), Some(pos));
        }
    }
    (st, None)
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut paren_depth = 0usize;
    let mut start = 0usize;
    for (idx, b) in s.bytes().enumerate() {
        match b {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b',' if paren_depth == 0 => {
                out.push(&s[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

fn parse_gradient_stop_utility(
    slot: GradientStopSlot,
    rest: &str,
    full: &str,
    span: ByteSpan,
) -> Result<UtilityDecl, StyleSyntaxError> {
    let pct_str = rest
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(rest)
        .trim();
    if let Some(num) = pct_str.strip_suffix('%')
        && let Some(v) = parse_strict_non_neg_f32(num)
        && (0.0..=100.0).contains(&v)
    {
        return Ok(UtilityDecl::GradientStop {
            slot,
            value: GradientStopDecl::Position(v / 100.0),
        });
    }
    if let Some(spec) = try_parse_color_spec(rest, span)? {
        return Ok(UtilityDecl::GradientStop {
            slot,
            value: GradientStopDecl::Color(spec),
        });
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid gradient stop `{rest}` in `{full}`"),
    ))
}
