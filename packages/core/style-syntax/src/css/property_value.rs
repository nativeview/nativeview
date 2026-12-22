//! Security sanitization and CSS Properties & Values API Level 1 validation for `@property`
//! `initial-value` descriptors.

use crate::css::color_expr::{parse_angle_deg, strip_suffix_ci};
use crate::css::scanner::CssScanner;
use crate::css::value::parse_value;
use crate::css::{
    CssColorExpr, CssLength, CssPropertySyntax, CssValue, LengthUnit, ThemePropKind,
};
use crate::error::CssParseError;
use crate::span::ByteSpan;

/// Validates and parses a `@property` `initial-value` against `syntax` per CSS Properties &
/// Values API Level 1 (computational independence + CSS injection safety).
pub(crate) fn validate_property_initial_value(
    sc: &CssScanner<'_>,
    prop_name: &str,
    syntax: CssPropertySyntax,
    raw: &str,
    span: ByteSpan,
) -> Result<CssValue, CssParseError> {
    if let Err(reason) = validate_safe_initial_value(raw) {
        return Err(sc.err_at(
            span.start,
            span.end,
            format!("`@property {prop_name}` `initial-value` rejected: {reason}"),
        ));
    }
    let t = raw.trim();
    match syntax {
        CssPropertySyntax::Universal => parse_value(sc.src(), raw, span, ThemePropKind::Custom, 0),
        CssPropertySyntax::Color => {
            if is_css_wide_keyword(t) || t.eq_ignore_ascii_case("currentcolor") {
                return Err(sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` is not computationally independent for syntax `\"<color>\"`"
                    ),
                ));
            }
            let val = parse_value(sc.src(), raw, span, ThemePropKind::Color, 0)?;
            match val {
                CssValue::Color(ref expr) => {
                    if let Err(reason) = check_color_expr_independent(expr) {
                        return Err(sc.err_at(
                            span.start,
                            span.end,
                            format!(
                                "`@property {prop_name}` `initial-value` `{raw}` rejected for `\"<color>\"`: {reason}"
                            ),
                        ));
                    }
                    Ok(val)
                }
                _ => Err(sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<color>\"`"
                    ),
                )),
            }
        }
        CssPropertySyntax::Length => parse_absolute_length(t).map(CssValue::Length).ok_or_else(|| {
            sc.err_at(
                span.start,
                span.end,
                format!(
                    "`@property {prop_name}` `initial-value` `{raw}` must be a computationally independent absolute `<length>` (`px`, `cm`, `mm`, `in`, `pt`, `pc`, `Q`, or `0`)"
                ),
            )
        }),
        CssPropertySyntax::Percentage => {
            parse_percentage(t).map(CssValue::Length).ok_or_else(|| {
                sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<percentage>\"`"
                    ),
                )
            })
        }
        CssPropertySyntax::LengthPercentage => parse_absolute_length(t)
            .or_else(|| parse_percentage(t))
            .map(CssValue::Length)
            .ok_or_else(|| {
                sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` must be an absolute `<length>` or `<percentage>` for syntax `\"<length-percentage>\"`"
                    ),
                )
            }),
        CssPropertySyntax::Number => {
            let n: f32 = t.parse().map_err(|_| {
                sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<number>\"`"
                    ),
                )
            })?;
            if !n.is_finite() {
                return Err(sc.err_at(
                    span.start,
                    span.end,
                    format!("`@property {prop_name}` `initial-value` `{raw}` must be finite"),
                ));
            }
            Ok(CssValue::Length(CssLength::new(
                if n == 0.0 { 0.0 } else { n },
                LengthUnit::Unitless,
            )))
        }
        CssPropertySyntax::Integer => {
            let n: i64 = t.parse().map_err(|_| {
                sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<integer>\"`"
                    ),
                )
            })?;
            Ok(CssValue::Length(CssLength::new(n as f32, LengthUnit::Unitless)))
        }
        CssPropertySyntax::Angle => {
            let has_unit = strip_suffix_ci(t, "deg").is_some()
                || strip_suffix_ci(t, "rad").is_some()
                || strip_suffix_ci(t, "grad").is_some()
                || strip_suffix_ci(t, "turn").is_some();
            if !has_unit && !is_zero_literal(t) {
                return Err(sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` requires an angle unit (`deg`, `rad`, `grad`, `turn`)"
                    ),
                ));
            }
            let deg = parse_angle_deg(t).ok_or_else(|| {
                sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<angle>\"`"
                    ),
                )
            })?;
            Ok(CssValue::Length(CssLength::new(deg, LengthUnit::Unitless)))
        }
        CssPropertySyntax::Time => {
            let ms = if is_zero_literal(t) {
                Some(0.0f32)
            } else if let Some(v) = strip_suffix_ci(t, "ms") {
                v.parse::<f32>()
                    .ok()
                    .filter(|x| x.is_finite())
                    .map(|x| if x == 0.0 { 0.0 } else { x })
            } else if let Some(v) = strip_suffix_ci(t, "s") {
                v.parse::<f32>()
                    .ok()
                    .filter(|x| x.is_finite())
                    .map(|s| if s == 0.0 { 0.0 } else { s * 1000.0 })
            } else {
                None
            };
            let ms = ms.ok_or_else(|| {
                sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<time>\"`"
                    ),
                )
            })?;
            Ok(CssValue::Length(CssLength::new(ms, LengthUnit::Unitless)))
        }
        CssPropertySyntax::CustomIdent => {
            if !is_valid_custom_ident_value(t) {
                return Err(sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<custom-ident>\"`"
                    ),
                ));
            }
            Ok(CssValue::Raw(t.to_owned()))
        }
    }
}

/// Token-aware CSS injection & substitution scanner for `@property` `initial-value`.
///
/// Rejects control characters, HTML/CSS breakout characters (`<`, `>`, `;`, `{`, `}`), unbalanced
/// quotes/parentheses/brackets, and top-level `var(`, `env(`, or `url(` calls (ignoring text
/// safely enclosed inside quoted string literals except breakout/control chars).
fn validate_safe_initial_value(raw: &str) -> Result<(), &'static str> {
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    let mut quote: Option<u8> = None;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if (b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r')) || b == 0x7f {
            return Err("control character is forbidden in `initial-value`");
        }
        if matches!(b, b'<' | b'>' | b';' | b'}') {
            return Err("unsafe CSS/HTML breakout character (`<`, `>`, `;`, or `}`) in `initial-value`");
        }
        if let Some(q) = quote {
            if b == b'\\' {
                if i + 1 >= bytes.len() {
                    return Err("trailing backslash escape in quoted string");
                }
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
            }
            b'{' => return Err("unsafe `{` token in `initial-value`"),
            b'(' => {
                paren_depth += 1;
                i += 1;
            }
            b')' => {
                if paren_depth == 0 {
                    return Err("unbalanced `)` in `initial-value`");
                }
                paren_depth -= 1;
                i += 1;
            }
            b'[' => {
                bracket_depth += 1;
                i += 1;
            }
            b']' => {
                if bracket_depth == 0 {
                    return Err("unbalanced `]` in `initial-value`");
                }
                bracket_depth -= 1;
                i += 1;
            }
            _ => {
                let prev_ident = i > 0 && is_ident_byte(bytes[i - 1]);
                if !prev_ident && b.is_ascii_alphabetic() {
                    let rest = &raw[i..];
                    if starts_with_ci(rest, "var(") {
                        return Err("`var(...)` is not allowed in `@property` `initial-value`");
                    }
                    if starts_with_ci(rest, "env(") {
                        return Err("`env(...)` is not allowed in `@property` `initial-value`");
                    }
                    if starts_with_ci(rest, "url(") {
                        return Err("`url(...)` is not allowed in `@property` `initial-value`");
                    }
                }
                i += 1;
            }
        }
    }

    if quote.is_some() {
        return Err("unbalanced quote in `initial-value`");
    }
    if paren_depth != 0 {
        return Err("unbalanced `(` in `initial-value`");
    }
    if bracket_depth != 0 {
        return Err("unbalanced `[` in `initial-value`");
    }
    Ok(())
}

fn check_color_expr_independent(expr: &CssColorExpr) -> Result<(), &'static str> {
    match expr {
        CssColorExpr::LightDark { .. } => {
            Err("`light-dark(...)` is not computationally independent")
        }
        CssColorExpr::Var { .. } => Err("`var(...)` is not allowed"),
        CssColorExpr::Named(name) => {
            if name.eq_ignore_ascii_case("currentcolor") || is_css_wide_keyword(name) {
                Err("`currentcolor` and CSS-wide keywords are not computationally independent")
            } else {
                Ok(())
            }
        }
        CssColorExpr::ColorMix { first, second, .. } => {
            check_color_expr_independent(&first.color)?;
            check_color_expr_independent(&second.color)
        }
        CssColorExpr::RelativeOklch { origin, .. } => check_color_expr_independent(origin),
        CssColorExpr::Hex(_)
        | CssColorExpr::Rgb { .. }
        | CssColorExpr::Hsl { .. }
        | CssColorExpr::Oklch { .. }
        | CssColorExpr::Oklab { .. } => Ok(()),
    }
}

fn parse_absolute_length(t: &str) -> Option<CssLength> {
    if is_zero_literal(t) {
        return Some(CssLength::new(0.0, LengthUnit::Unitless));
    }
    const UNITS: [(&str, f32); 7] = [
        ("px", 1.0),
        ("in", 96.0),
        ("cm", 96.0 / 2.54),
        ("mm", 96.0 / 25.4),
        ("pt", 96.0 / 72.0),
        ("pc", 16.0),
        ("q", 96.0 / 101.6),
    ];
    for (suffix, scale) in UNITS {
        if let Some(num_raw) = strip_suffix_ci(t, suffix) {
            let v: f32 = num_raw.parse().ok()?;
            if v.is_finite() {
                let px = v * scale;
                return Some(CssLength::new(
                    if px == 0.0 { 0.0 } else { px },
                    LengthUnit::Px,
                ));
            }
        }
    }
    None
}

fn parse_percentage(t: &str) -> Option<CssLength> {
    let num_raw = t.strip_suffix('%')?;
    let v: f32 = num_raw.parse().ok()?;
    v.is_finite()
        .then_some(CssLength::new(if v == 0.0 { 0.0 } else { v }, LengthUnit::Percent))
}

fn is_zero_literal(t: &str) -> bool {
    t.parse::<f32>().is_ok_and(|v| v.is_finite() && v == 0.0)
}

fn is_css_wide_keyword(t: &str) -> bool {
    t.eq_ignore_ascii_case("initial")
        || t.eq_ignore_ascii_case("inherit")
        || t.eq_ignore_ascii_case("unset")
        || t.eq_ignore_ascii_case("revert")
        || t.eq_ignore_ascii_case("revert-layer")
        || t.eq_ignore_ascii_case("default")
}

fn is_valid_custom_ident_value(t: &str) -> bool {
    let bytes = t.as_bytes();
    if bytes.is_empty() || is_css_wide_keyword(t) {
        return false;
    }
    if bytes[0].is_ascii_digit() {
        return false;
    }
    if bytes[0] == b'-' {
        if bytes.len() == 1 || bytes[1].is_ascii_digit() || bytes[1] == b'-' {
            return false;
        }
    }
    bytes
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[inline]
fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

#[inline]
fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len()
        && s.is_char_boundary(prefix.len())
        && s[..prefix.len()].eq_ignore_ascii_case(prefix)
}
