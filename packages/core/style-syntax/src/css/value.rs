//! CSS declaration value parser (`var()`, `calc()`, lengths, font stacks, and shared helpers).

use crate::css::color_expr::{canonical_named_color, is_color_start, parse_color_expr_in};
use crate::css::{
    CssColorExpr, CssLength, CssValue, LengthUnit, MAX_CSS_NESTING_DEPTH, ThemePropKind,
};
use crate::error::CssParseError;
use crate::span::{ByteSpan, line_col_at};

/// Parses a CSS declaration value (`raw` trimmed, with `span` pointing into `full_src`).
pub(crate) fn parse_value(
    full_src: &str,
    raw: &str,
    span: ByteSpan,
    prop_kind: ThemePropKind,
    depth: usize,
) -> Result<CssValue, CssParseError> {
    if depth >= MAX_CSS_NESTING_DEPTH {
        return Err(make_err(
            full_src,
            span,
            format!("CSS value nesting depth exceeds maximum ({MAX_CSS_NESTING_DEPTH})"),
        ));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(make_err(full_src, span, "empty CSS property value"));
    }

    if prop_kind != ThemePropKind::Shadow && is_color_start(trimmed) {
        let expr = parse_color_expr_in(full_src, trimmed, span, depth)?;
        return Ok(CssValue::Color(expr));
    }

    if let Some(inner) = strip_call_ci(trimmed, "var") {
        let (name, fallback) = parse_var_inner(full_src, inner, span, depth + 1)?;
        return Ok(CssValue::Var { name, fallback });
    }

    for math_fn in ["calc", "min", "max", "clamp", "sqrt"] {
        if let Some(inner) = strip_call_ci(trimmed, math_fn) {
            if inner.trim().is_empty() {
                return Err(make_err(
                    full_src,
                    span,
                    format!("empty `{math_fn}()` expression"),
                ));
            }
            return Ok(CssValue::Calc(trimmed.to_owned()));
        }
    }

    if let Some(len) = parse_css_length(trimmed) {
        return Ok(CssValue::Length(len));
    }

    if matches!(prop_kind, ThemePropKind::Color | ThemePropKind::Custom)
        && let Some(named) = canonical_named_color(trimmed)
        && (prop_kind == ThemePropKind::Color || named != "inherit")
    {
        return Ok(CssValue::Color(CssColorExpr::Named(named.to_owned())));
    }

    if prop_kind == ThemePropKind::Font
        || (prop_kind != ThemePropKind::Shadow && looks_like_font_stack(trimmed))
    {
        let families = parse_font_stack(full_src, trimmed, span)?;
        if !families.is_empty() {
            return Ok(CssValue::FontStack(families));
        }
    }

    Ok(CssValue::Raw(trimmed.to_owned()))
}

pub(crate) fn parse_var_inner(
    full_src: &str,
    inner: &str,
    span: ByteSpan,
    depth: usize,
) -> Result<(String, Option<Box<CssValue>>), CssParseError> {
    if depth >= MAX_CSS_NESTING_DEPTH {
        return Err(make_err(
            full_src,
            span,
            format!("CSS `var()` nesting depth exceeds maximum ({MAX_CSS_NESTING_DEPTH})"),
        ));
    }
    let trimmed = inner.trim();
    if trimmed.is_empty() {
        return Err(make_err(full_src, span, "empty `var()` reference"));
    }
    let (name_raw, fallback_raw) = split_first_top_level_comma(trimmed);
    let name = name_raw.trim();
    if !name.starts_with("--") || name.len() <= 2 || !is_valid_custom_ident(name) {
        return Err(make_err(
            full_src,
            span,
            format!("`var()` property name must start with `--`, got `{name}`"),
        ));
    }
    let fallback = match fallback_raw {
        Some(fb) => {
            let parsed = parse_value(full_src, fb, span, ThemePropKind::Custom, depth + 1)?;
            Some(Box::new(parsed))
        }
        None => None,
    };
    Ok((name.to_owned(), fallback))
}

/// Parses a single CSS numeric length (`16px`, `0.625rem`, `1.5em`, `50%`, `0`).
pub(crate) fn parse_css_length(raw: &str) -> Option<CssLength> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let num_end = scan_number_prefix(s)?;
    let num: f32 = s[..num_end].parse().ok()?;
    if !num.is_finite() {
        return None;
    }
    let suffix = &s[num_end..];
    let unit = match suffix {
        "" if num == 0.0 => LengthUnit::Unitless,
        "px" => LengthUnit::Px,
        "rem" => LengthUnit::Rem,
        "em" => LengthUnit::Em,
        "ch" => LengthUnit::Ch,
        "%" => LengthUnit::Percent,
        "vw" => LengthUnit::Vw,
        "vh" => LengthUnit::Vh,
        "svw" => LengthUnit::Svw,
        "svh" => LengthUnit::Svh,
        "lvw" => LengthUnit::Lvw,
        "lvh" => LengthUnit::Lvh,
        "dvw" => LengthUnit::Dvw,
        "dvh" => LengthUnit::Dvh,
        "vmin" => LengthUnit::Vmin,
        "vmax" => LengthUnit::Vmax,
        "cqw" => LengthUnit::Cqw,
        "cqh" => LengthUnit::Cqh,
        "cqi" => LengthUnit::Cqi,
        "cqb" => LengthUnit::Cqb,
        _ => return None,
    };
    Some(CssLength::new(num, unit))
}

fn looks_like_font_stack(s: &str) -> bool {
    if !s.contains(',') || s.contains('(') {
        return false;
    }
    let first = s.trim_start();
    if first.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.') {
        return first.starts_with("-apple-system");
    }
    if first.starts_with("inset ") {
        return false;
    }
    true
}

fn parse_font_stack(
    full_src: &str,
    raw: &str,
    span: ByteSpan,
) -> Result<Vec<String>, CssParseError> {
    let parts = split_top_level_commas(raw);
    let mut out = Vec::with_capacity(parts.len());
    for part in parts {
        let p = part.trim();
        if p.is_empty() {
            return Err(make_err(full_src, span, "empty entry in CSS font stack"));
        }
        let unquoted = if (p.starts_with('"') && p.ends_with('"') && p.len() >= 2)
            || (p.starts_with('\'') && p.ends_with('\'') && p.len() >= 2)
        {
            &p[1..p.len() - 1]
        } else {
            p
        };
        out.push(unquoted.to_owned());
    }
    Ok(out)
}

fn is_valid_custom_ident(s: &str) -> bool {
    s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(crate) fn strip_call_ci<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    if s.len() < name.len() + 2 {
        return None;
    }
    let prefix = s.get(..name.len())?;
    if !prefix.eq_ignore_ascii_case(name) {
        return None;
    }
    let rest = s.get(name.len()..)?.strip_prefix('(')?;
    let inner = rest.strip_suffix(')')?;
    has_balanced_outer_parens(inner).then_some(inner)
}

pub(crate) fn has_balanced_outer_parens(inner: &str) -> bool {
    let mut depth = 0isize;
    let mut quote: Option<u8> = None;
    let bytes = inner.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                let next_len = inner
                    .get(i + 1..)
                    .and_then(|r| r.chars().next())
                    .map_or(0, char::len_utf8);
                i += 1 + next_len;
                continue;
            }
            if b == q {
                quote = None;
            }
        } else {
            match b {
                b'"' | b'\'' => quote = Some(b),
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth < 0 {
                        return false;
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    depth == 0 && quote.is_none()
}

pub(crate) fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut start = 0usize;
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                let next_len = s
                    .get(i + 1..)
                    .and_then(|r| r.chars().next())
                    .map_or(0, char::len_utf8);
                i += 1 + next_len;
                continue;
            }
            if b == q {
                quote = None;
            }
        } else {
            match b {
                b'"' | b'\'' => quote = Some(b),
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                b',' if depth == 0 => {
                    parts.push(&s[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    parts.push(&s[start..]);
    parts
}

fn split_first_top_level_comma(s: &str) -> (&str, Option<&str>) {
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                let next_len = s
                    .get(i + 1..)
                    .and_then(|r| r.chars().next())
                    .map_or(0, char::len_utf8);
                i += 1 + next_len;
                continue;
            }
            if b == q {
                quote = None;
            }
        } else {
            match b {
                b'"' | b'\'' => quote = Some(b),
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                b',' if depth == 0 => return (&s[..i], Some(&s[i + 1..])),
                _ => {}
            }
        }
        i += 1;
    }
    (s, None)
}

pub(crate) fn for_each_top_level_whitespace<'a>(s: &'a str, mut f: impl FnMut(&'a str)) {
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut start: Option<usize> = None;
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                let next_len = s
                    .get(i + 1..)
                    .and_then(|r| r.chars().next())
                    .map_or(0, char::len_utf8);
                i += 1 + next_len;
                continue;
            }
            if b == q {
                quote = None;
            }
        } else {
            match b {
                b'"' | b'\'' => {
                    if start.is_none() {
                        start = Some(i);
                    }
                    quote = Some(b);
                }
                b'(' | b'[' => {
                    if start.is_none() {
                        start = Some(i);
                    }
                    depth += 1;
                }
                b')' | b']' => {
                    depth = depth.saturating_sub(1);
                }
                c if c.is_ascii_whitespace() && depth == 0 => {
                    if let Some(st) = start.take() {
                        f(&s[st..i]);
                    }
                }
                _ => {
                    if start.is_none() {
                        start = Some(i);
                    }
                }
            }
        }
        i += 1;
    }
    if let Some(st) = start {
        f(&s[st..]);
    }
}

pub(crate) fn split_top_level_whitespace(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    for_each_top_level_whitespace(s, |tok| parts.push(tok));
    parts
}

fn scan_number_prefix(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    if matches!(bytes.get(i), Some(b'+' | b'-')) {
        i += 1;
    }
    let mut saw_digit = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        saw_digit = true;
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            saw_digit = true;
            i += 1;
        }
    }
    saw_digit.then_some(i)
}

#[inline]
pub(crate) fn make_err(full_src: &str, span: ByteSpan, msg: impl Into<String>) -> CssParseError {
    CssParseError::new(span, line_col_at(full_src, span.start), msg)
}
