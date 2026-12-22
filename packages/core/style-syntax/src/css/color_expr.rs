//! CSS color expression parser (`#hex`, `rgb()`, `rgba()`, `hsl()`, `oklch()`, `oklab()`,
//! `light-dark()`, `color-mix()`, `var()`, named colors).

use crate::css::relative_color::{parse_relative_oklch, split_top_level_slash};
use crate::css::value::{
    has_balanced_outer_parens, make_err, parse_var_inner, split_top_level_commas,
    split_top_level_whitespace, strip_call_ci,
};
use crate::css::{
    ColorMixStop, CssColorExpr, CssColorMixSpace, HueInterpolation, MAX_CSS_NESTING_DEPTH, Rgba8,
};
use crate::error::CssParseError;
use crate::span::ByteSpan;

/// Parses a standalone CSS color expression (`#hex`, `rgb()`, `rgba()`, `hsl()`, `hsla()`,
/// `oklch()`, `oklab()`, `light-dark()`, `color-mix()`, `var()`, or named color).
pub fn parse_color_expr(raw: &str) -> Result<CssColorExpr, CssParseError> {
    let span = ByteSpan::new(0, raw.len());
    parse_color_expr_in(raw, raw.trim(), span, 0)
}

/// Returns `true` when a trimmed CSS value is a single color literal or balanced color function.
pub(crate) fn is_color_start(s: &str) -> bool {
    if s.starts_with('#') {
        return true;
    }
    let Some(paren) = s.find('(') else {
        return false;
    };
    let Some(inner) = s.get(paren + 1..).and_then(|r| r.strip_suffix(')')) else {
        return false;
    };
    let fn_name = &s[..paren];
    let is_color_fn = fn_name.eq_ignore_ascii_case("rgb")
        || fn_name.eq_ignore_ascii_case("rgba")
        || fn_name.eq_ignore_ascii_case("hsl")
        || fn_name.eq_ignore_ascii_case("hsla")
        || fn_name.eq_ignore_ascii_case("oklch")
        || fn_name.eq_ignore_ascii_case("oklab")
        || fn_name.eq_ignore_ascii_case("light-dark")
        || fn_name.eq_ignore_ascii_case("color-mix");
    is_color_fn && has_balanced_outer_parens(inner)
}

pub(crate) fn parse_color_expr_in(
    full_src: &str,
    trimmed: &str,
    span: ByteSpan,
    depth: usize,
) -> Result<CssColorExpr, CssParseError> {
    if depth >= MAX_CSS_NESTING_DEPTH {
        return Err(make_err(
            full_src,
            span,
            format!("CSS color nesting depth exceeds maximum ({MAX_CSS_NESTING_DEPTH})"),
        ));
    }
    if trimmed.is_empty() {
        return Err(make_err(full_src, span, "expected CSS color expression"));
    }
    if let Some(hex_digits) = trimmed.strip_prefix('#') {
        return parse_hex(hex_digits)
            .map(CssColorExpr::Hex)
            .ok_or_else(|| make_err(full_src, span, format!("invalid hex color `{trimmed}`")));
    }
    if let Some(inner) = strip_call_ci(trimmed, "rgb").or_else(|| strip_call_ci(trimmed, "rgba")) {
        return parse_rgb(full_src, inner, span);
    }
    if let Some(inner) = strip_call_ci(trimmed, "hsl").or_else(|| strip_call_ci(trimmed, "hsla")) {
        return parse_hsl(full_src, inner, span);
    }
    if let Some(inner) = strip_call_ci(trimmed, "oklch") {
        return parse_oklch(full_src, inner, span, depth);
    }
    if let Some(inner) = strip_call_ci(trimmed, "oklab") {
        return parse_oklab(full_src, inner, span);
    }
    if let Some(inner) = strip_call_ci(trimmed, "light-dark") {
        return parse_light_dark(full_src, inner, span, depth + 1);
    }
    if let Some(inner) = strip_call_ci(trimmed, "color-mix") {
        return parse_color_mix(full_src, inner, span, depth + 1);
    }
    if let Some(inner) = strip_call_ci(trimmed, "var") {
        let (name, fallback) = parse_var_inner(full_src, inner, span, depth + 1)?;
        return Ok(CssColorExpr::Var { name, fallback });
    }
    if let Some(canonical) = canonical_named_color(trimmed) {
        return Ok(CssColorExpr::Named(canonical.to_owned()));
    }
    Err(make_err(
        full_src,
        span,
        format!("unsupported or malformed CSS color `{trimmed}`"),
    ))
}

/// Decodes a `#rgb`, `#rgba`, `#rrggbb`, or `#rrggbbaa` hex string (without the leading `#`).
pub(crate) fn parse_hex(digits: &str) -> Option<Rgba8> {
    let b = digits.as_bytes();
    match b.len() {
        3 => {
            let r = hex_nibble(b[0])?;
            let g = hex_nibble(b[1])?;
            let bl = hex_nibble(b[2])?;
            Some(Rgba8::new(r * 17, g * 17, bl * 17, 255))
        }
        4 => {
            let r = hex_nibble(b[0])?;
            let g = hex_nibble(b[1])?;
            let bl = hex_nibble(b[2])?;
            let a = hex_nibble(b[3])?;
            Some(Rgba8::new(r * 17, g * 17, bl * 17, a * 17))
        }
        6 => {
            let r = hex_byte(b[0], b[1])?;
            let g = hex_byte(b[2], b[3])?;
            let bl = hex_byte(b[4], b[5])?;
            Some(Rgba8::new(r, g, bl, 255))
        }
        8 => {
            let r = hex_byte(b[0], b[1])?;
            let g = hex_byte(b[2], b[3])?;
            let bl = hex_byte(b[4], b[5])?;
            let a = hex_byte(b[6], b[7])?;
            Some(Rgba8::new(r, g, bl, a))
        }
        _ => None,
    }
}

use nativeview_abi::hex_nibble;
use nativeview_abi::num::parse_hex_byte as hex_byte;

fn parse_rgb(full_src: &str, inner: &str, span: ByteSpan) -> Result<CssColorExpr, CssParseError> {
    let (channels, alpha_raw) = split_channels_and_alpha(inner, full_src, span)?;
    if channels.len() != 3 {
        return Err(make_err(
            full_src,
            span,
            format!("`rgb()` expects 3 color channels, found {}", channels.len()),
        ));
    }
    let r = parse_rgb_channel(channels[0]).ok_or_else(|| {
        make_err(full_src, span, format!("invalid rgb red channel `{}`", channels[0]))
    })?;
    let g = parse_rgb_channel(channels[1]).ok_or_else(|| {
        make_err(full_src, span, format!("invalid rgb green channel `{}`", channels[1]))
    })?;
    let b = parse_rgb_channel(channels[2]).ok_or_else(|| {
        make_err(full_src, span, format!("invalid rgb blue channel `{}`", channels[2]))
    })?;
    let alpha = match alpha_raw {
        Some(a) => Some(
            parse_alpha(a)
                .ok_or_else(|| make_err(full_src, span, format!("invalid rgb alpha `{a}`")))?,
        ),
        None => None,
    };
    Ok(CssColorExpr::Rgb { r, g, b, alpha })
}

fn parse_hsl(full_src: &str, inner: &str, span: ByteSpan) -> Result<CssColorExpr, CssParseError> {
    let (channels, alpha_raw) = split_channels_and_alpha(inner, full_src, span)?;
    if channels.len() != 3 {
        return Err(make_err(
            full_src,
            span,
            format!("`hsl()` expects 3 channels, found {}", channels.len()),
        ));
    }
    let h = parse_angle_deg(channels[0])
        .ok_or_else(|| make_err(full_src, span, format!("invalid hsl hue `{}`", channels[0])))?;
    let s = parse_percent_or_number(channels[1]).ok_or_else(|| {
        make_err(full_src, span, format!("invalid hsl saturation `{}`", channels[1]))
    })?;
    let l = parse_percent_or_number(channels[2]).ok_or_else(|| {
        make_err(full_src, span, format!("invalid hsl lightness `{}`", channels[2]))
    })?;
    let alpha = match alpha_raw {
        Some(a) => Some(
            parse_alpha(a)
                .ok_or_else(|| make_err(full_src, span, format!("invalid hsl alpha `{a}`")))?,
        ),
        None => None,
    };
    Ok(CssColorExpr::Hsl { h, s, l, alpha })
}

fn parse_oklch(
    full_src: &str,
    inner: &str,
    span: ByteSpan,
    depth: usize,
) -> Result<CssColorExpr, CssParseError> {
    let (channels, alpha_raw) = split_space_channels_and_alpha(inner, full_src, span)?;
    if channels
        .first()
        .is_some_and(|tok| tok.eq_ignore_ascii_case("from"))
    {
        return parse_relative_oklch(full_src, &channels, alpha_raw, span, depth);
    }
    if channels.len() != 3 {
        return Err(make_err(
            full_src,
            span,
            format!("`oklch()` expects 3 channels (L C H), found {}", channels.len()),
        ));
    }
    let l = parse_unit_interval(channels[0]).ok_or_else(|| {
        make_err(full_src, span, format!("invalid oklch lightness `{}`", channels[0]))
    })?;
    let c = parse_oklch_chroma(channels[1]).ok_or_else(|| {
        make_err(full_src, span, format!("invalid oklch chroma `{}`", channels[1]))
    })?;
    let h = parse_angle_deg(channels[2])
        .ok_or_else(|| make_err(full_src, span, format!("invalid oklch hue `{}`", channels[2])))?;
    let alpha = match alpha_raw {
        Some(a) => Some(
            parse_alpha(a)
                .ok_or_else(|| make_err(full_src, span, format!("invalid oklch alpha `{a}`")))?,
        ),
        None => None,
    };
    Ok(CssColorExpr::Oklch { l, c, h, alpha })
}

fn parse_oklab(full_src: &str, inner: &str, span: ByteSpan) -> Result<CssColorExpr, CssParseError> {
    let (channels, alpha_raw) = split_space_channels_and_alpha(inner, full_src, span)?;
    if channels.len() != 3 {
        return Err(make_err(
            full_src,
            span,
            format!("`oklab()` expects 3 channels (L a b), found {}", channels.len()),
        ));
    }
    let l = parse_unit_interval(channels[0]).ok_or_else(|| {
        make_err(full_src, span, format!("invalid oklab lightness `{}`", channels[0]))
    })?;
    let a = parse_oklab_axis(channels[1]).ok_or_else(|| {
        make_err(full_src, span, format!("invalid oklab `a` axis `{}`", channels[1]))
    })?;
    let b = parse_oklab_axis(channels[2]).ok_or_else(|| {
        make_err(full_src, span, format!("invalid oklab `b` axis `{}`", channels[2]))
    })?;
    let alpha = match alpha_raw {
        Some(a_tok) => Some(
            parse_alpha(a_tok)
                .ok_or_else(|| make_err(full_src, span, format!("invalid oklab alpha `{a_tok}`")))?,
        ),
        None => None,
    };
    Ok(CssColorExpr::Oklab { l, a, b, alpha })
}

fn parse_light_dark(
    full_src: &str,
    inner: &str,
    span: ByteSpan,
    depth: usize,
) -> Result<CssColorExpr, CssParseError> {
    let args = split_top_level_commas(inner);
    if args.len() != 2 {
        return Err(make_err(
            full_src,
            span,
            format!("`light-dark()` expects exactly 2 color arguments, found {}", args.len()),
        ));
    }
    let light = parse_color_expr_in(full_src, args[0].trim(), span, depth)?;
    let dark = parse_color_expr_in(full_src, args[1].trim(), span, depth)?;
    Ok(CssColorExpr::LightDark {
        light: Box::new(light),
        dark: Box::new(dark),
    })
}

fn parse_color_mix(
    full_src: &str,
    inner: &str,
    span: ByteSpan,
    depth: usize,
) -> Result<CssColorExpr, CssParseError> {
    let args = split_top_level_commas(inner);
    if args.len() != 3 {
        return Err(make_err(
            full_src,
            span,
            format!(
                "`color-mix()` expects 3 comma-separated arguments (in <space>, color1, color2), found {}",
                args.len()
            ),
        ));
    }
    let (space, hue) = parse_color_mix_space(full_src, args[0].trim(), span)?;
    let first = parse_color_mix_stop(full_src, args[1].trim(), span, depth)?;
    let second = parse_color_mix_stop(full_src, args[2].trim(), span, depth)?;
    Ok(CssColorExpr::ColorMix {
        space,
        hue,
        first,
        second,
    })
}

fn parse_color_mix_space(
    full_src: &str,
    raw: &str,
    span: ByteSpan,
) -> Result<(CssColorMixSpace, Option<HueInterpolation>), CssParseError> {
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if parts.len() < 2 || !parts[0].eq_ignore_ascii_case("in") {
        return Err(make_err(
            full_src,
            span,
            format!("`color-mix()` first argument must begin with `in <colorspace>`, got `{raw}`"),
        ));
    }
    let space = if parts[1].eq_ignore_ascii_case("oklch") {
        CssColorMixSpace::Oklch
    } else if parts[1].eq_ignore_ascii_case("oklab") {
        CssColorMixSpace::Oklab
    } else if parts[1].eq_ignore_ascii_case("srgb") {
        CssColorMixSpace::Srgb
    } else if parts[1].eq_ignore_ascii_case("srgb-linear") {
        CssColorMixSpace::SrgbLinear
    } else if parts[1].eq_ignore_ascii_case("display-p3") {
        CssColorMixSpace::DisplayP3
    } else if parts[1].eq_ignore_ascii_case("hsl") {
        CssColorMixSpace::Hsl
    } else {
        return Err(make_err(
            full_src,
            span,
            format!("unsupported `color-mix()` color space `{}`", parts[1]),
        ));
    };
    let hue = match parts.len() {
        2 => None,
        4 if parts[3].eq_ignore_ascii_case("hue") => {
            if parts[2].eq_ignore_ascii_case("shorter") {
                Some(HueInterpolation::Shorter)
            } else if parts[2].eq_ignore_ascii_case("longer") {
                Some(HueInterpolation::Longer)
            } else if parts[2].eq_ignore_ascii_case("increasing") {
                Some(HueInterpolation::Increasing)
            } else if parts[2].eq_ignore_ascii_case("decreasing") {
                Some(HueInterpolation::Decreasing)
            } else {
                return Err(make_err(
                    full_src,
                    span,
                    format!("invalid hue interpolation method `{}`", parts[2]),
                ));
            }
        }
        _ => {
            return Err(make_err(
                full_src,
                span,
                format!("malformed `color-mix()` color space clause `{raw}`"),
            ));
        }
    };
    Ok((space, hue))
}

fn parse_color_mix_stop(
    full_src: &str,
    raw: &str,
    span: ByteSpan,
    depth: usize,
) -> Result<ColorMixStop, CssParseError> {
    let tokens = split_top_level_whitespace(raw);
    match tokens.len() {
        0 => Err(make_err(full_src, span, "empty `color-mix()` color stop")),
        1 => {
            let color = parse_color_expr_in(full_src, tokens[0], span, depth)?;
            Ok(ColorMixStop {
                color: Box::new(color),
                percent: None,
            })
        }
        2 => {
            if let Some(pct) = parse_percent_strict(tokens[1]) {
                let color = parse_color_expr_in(full_src, tokens[0], span, depth)?;
                Ok(ColorMixStop {
                    color: Box::new(color),
                    percent: Some(pct),
                })
            } else if let Some(pct) = parse_percent_strict(tokens[0]) {
                let color = parse_color_expr_in(full_src, tokens[1], span, depth)?;
                Ok(ColorMixStop {
                    color: Box::new(color),
                    percent: Some(pct),
                })
            } else {
                Err(make_err(
                    full_src,
                    span,
                    format!("invalid `color-mix()` stop `{raw}` (expected `<color> [percent%]`)"),
                ))
            }
        }
        _ => Err(make_err(
            full_src,
            span,
            format!("unexpected extra tokens in `color-mix()` stop `{raw}`"),
        )),
    }
}

fn split_channels_and_alpha<'a>(
    inner: &'a str,
    full_src: &str,
    span: ByteSpan,
) -> Result<(Vec<&'a str>, Option<&'a str>), CssParseError> {
    if inner.contains(',') {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.iter().any(|s| s.is_empty()) {
            return Err(make_err(
                full_src,
                span,
                format!("empty comma-separated channel in `{inner}`"),
            ));
        }
        if parts.len() == 4 {
            return Ok((parts[..3].to_vec(), Some(parts[3])));
        }
        return Ok((parts, None));
    }
    split_space_channels_and_alpha(inner, full_src, span)
}

fn split_space_channels_and_alpha<'a>(
    inner: &'a str,
    full_src: &str,
    span: ByteSpan,
) -> Result<(Vec<&'a str>, Option<&'a str>), CssParseError> {
    if let Some((left, right)) = split_top_level_slash(inner, full_src, span)? {
        let channels = split_top_level_whitespace(left);
        let alpha = right.trim();
        if alpha.is_empty() {
            return Err(make_err(
                full_src,
                span,
                format!("malformed alpha separator in `{inner}`"),
            ));
        }
        Ok((channels, Some(alpha)))
    } else {
        Ok((split_top_level_whitespace(inner), None))
    }
}

fn parse_rgb_channel(tok: &str) -> Option<f32> {
    if tok.eq_ignore_ascii_case("none") {
        return Some(0.0);
    }
    if let Some(pct) = tok.strip_suffix('%') {
        let v: f32 = pct.parse().ok()?;
        return v.is_finite().then_some((v / 100.0) * 255.0);
    }
    let v: f32 = tok.parse().ok()?;
    v.is_finite().then_some(v)
}

fn parse_percent_or_number(tok: &str) -> Option<f32> {
    if tok.eq_ignore_ascii_case("none") {
        return Some(0.0);
    }
    let raw = tok.strip_suffix('%').unwrap_or(tok);
    let v: f32 = raw.parse().ok()?;
    v.is_finite().then_some(v)
}

fn parse_percent_strict(tok: &str) -> Option<f32> {
    let raw = tok.strip_suffix('%')?;
    let v: f32 = raw.parse().ok()?;
    (v.is_finite() && (0.0..=100.0).contains(&v)).then_some(v)
}

pub(crate) fn parse_unit_interval(tok: &str) -> Option<f32> {
    if tok.eq_ignore_ascii_case("none") {
        return Some(0.0);
    }
    if let Some(pct) = tok.strip_suffix('%') {
        let v: f32 = pct.parse().ok()?;
        return v.is_finite().then_some(v / 100.0);
    }
    let v: f32 = tok.parse().ok()?;
    v.is_finite().then_some(v)
}

pub(crate) fn parse_oklch_chroma(tok: &str) -> Option<f32> {
    if tok.eq_ignore_ascii_case("none") {
        return Some(0.0);
    }
    if let Some(pct) = tok.strip_suffix('%') {
        let v: f32 = pct.parse().ok()?;
        return (v.is_finite() && v >= 0.0).then_some((v / 100.0) * 0.4);
    }
    let v: f32 = tok.parse().ok()?;
    (v.is_finite() && v >= 0.0).then_some(v)
}

fn parse_oklab_axis(tok: &str) -> Option<f32> {
    if tok.eq_ignore_ascii_case("none") {
        return Some(0.0);
    }
    if let Some(pct) = tok.strip_suffix('%') {
        let v: f32 = pct.parse().ok()?;
        return v.is_finite().then_some((v / 100.0) * 0.4);
    }
    let v: f32 = tok.parse().ok()?;
    v.is_finite().then_some(v)
}

pub(crate) fn strip_suffix_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    if s.len() < suffix.len() {
        return None;
    }
    let split = s.len() - suffix.len();
    if !s.is_char_boundary(split) {
        return None;
    }
    s[split..].eq_ignore_ascii_case(suffix).then_some(&s[..split])
}

pub(crate) fn parse_angle_deg(tok: &str) -> Option<f32> {
    let tok = tok.trim();
    if tok.eq_ignore_ascii_case("none") {
        return Some(0.0);
    }
    if let Some(raw) = strip_suffix_ci(tok, "deg") {
        let v: f32 = raw.parse().ok()?;
        return v.is_finite().then_some(if v == 0.0 { 0.0 } else { v });
    }
    if let Some(raw) = strip_suffix_ci(tok, "turn") {
        let v: f32 = raw.parse().ok()?;
        return v.is_finite().then_some(if v == 0.0 { 0.0 } else { v * 360.0 });
    }
    if let Some(raw) = strip_suffix_ci(tok, "grad") {
        let v: f32 = raw.parse().ok()?;
        return v.is_finite().then_some(if v == 0.0 { 0.0 } else { v * 0.9 });
    }
    if let Some(raw) = strip_suffix_ci(tok, "rad") {
        let v: f32 = raw.parse().ok()?;
        return v
            .is_finite()
            .then_some(if v == 0.0 { 0.0 } else { v.to_degrees() });
    }
    let v: f32 = tok.parse().ok()?;
    v.is_finite().then_some(if v == 0.0 { 0.0 } else { v })
}

pub(crate) fn parse_alpha(tok: &str) -> Option<f32> {
    if tok.eq_ignore_ascii_case("none") {
        return Some(0.0);
    }
    if let Some(pct) = tok.strip_suffix('%') {
        let v: f32 = pct.parse().ok()?;
        return (v.is_finite() && (0.0..=100.0).contains(&v)).then_some(v / 100.0);
    }
    let v: f32 = tok.parse().ok()?;
    (v.is_finite() && (0.0..=1.0).contains(&v)).then_some(v)
}

pub(crate) fn canonical_named_color(s: &str) -> Option<&'static str> {
    const NAMED: &[&str] = &[
        "transparent",
        "currentcolor",
        "white",
        "black",
        "red",
        "green",
        "blue",
        "yellow",
        "cyan",
        "magenta",
        "gray",
        "grey",
        "orange",
        "purple",
        "pink",
        "rebeccapurple",
        "inherit",
    ];
    NAMED.iter().copied().find(|c| s.eq_ignore_ascii_case(c))
}
