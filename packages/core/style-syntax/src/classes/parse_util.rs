//! Shared low-level parsing helpers for Tailwind CSS v4 / Uniwind utility and variant tokens.

/// Maximum nesting depth permitted for `[...]` and `(...)` inside a single utility token.
pub(crate) const MAX_DELIM_DEPTH: usize = 64;

/// Returns `true` when `s` is a valid CSS custom property identifier body (ASCII alnum, `-`, `_`).
#[inline]
pub(crate) fn is_custom_var_ident(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Parses an unbracketed non-negative decimal number (`0`, `4`, `2.5`, `0.5`).
///
/// Rejects leading `+`/`-`, scientific notation (`1e2`), `NaN`, and `inf`.
pub(crate) fn parse_strict_non_neg_f32(s: &str) -> Option<f32> {
    if !is_plain_unsigned_decimal(s) {
        return None;
    }
    let v: f32 = s.parse().ok()?;
    (v.is_finite() && v >= 0.0).then_some(v)
}

/// Reuse the CSS parser, except that utility angles cannot be a missing color channel
/// (`none`). Reject overflow after conversion to degrees, too.
pub(super) fn css_angle_deg(token: &str) -> Option<f32> {
    let token = token.trim();
    if token.eq_ignore_ascii_case("none") {
        return None;
    }
    crate::css::color_expr::parse_angle_deg(token).filter(|v| v.is_finite())
}

/// Bare scale steps are unsigned decimal degrees. Arbitrary values can carry their own sign.
pub(super) fn parse_angle_deg(
    rest: &str,
    negative: bool,
    kind: &str,
    full: &str,
    span: crate::span::ByteSpan,
) -> Result<f32, crate::error::StyleSyntaxError> {
    let angle = match strip_bracket_prefix(rest, "") {
        Some(inner) => css_angle_deg(inner),
        None => parse_strict_non_neg_f32(rest),
    };
    angle
        .map(|deg| if negative { -deg } else { deg })
        .ok_or_else(|| crate::error::StyleSyntaxError::new(span, format!("invalid {kind} `{rest}` in `{full}`")))
}

/// Extracts the inner slice of `<prefix>[<inner>]` when both prefix and brackets match.
#[inline]
pub(crate) fn strip_bracket_prefix<'a>(raw: &'a str, prefix: &str) -> Option<&'a str> {
    raw.strip_prefix(prefix)?
        .strip_prefix('[')?
        .strip_suffix(']')
}

/// Parses an unbracketed unsigned integer consisting strictly of ASCII digits (rejects `+1`, `-1`).
#[inline]
fn parse_strict_ascii_int<T: core::str::FromStr>(s: &str) -> Option<T> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// Parses an unbracketed unsigned `u16` consisting strictly of ASCII digits (rejects `+1`).
#[inline]
pub(crate) fn parse_strict_u16(s: &str) -> Option<u16> {
    parse_strict_ascii_int(s)
}

/// Parses an unbracketed unsigned `i16` consisting strictly of ASCII digits (rejects `+1`, `-1`).
#[inline]
pub(crate) fn parse_strict_pos_i16(s: &str) -> Option<i16> {
    parse_strict_ascii_int(s)
}

/// Parses an unbracketed non-negative `i32` consisting strictly of ASCII digits (rejects `+1`, `-1`).
#[inline]
pub(crate) fn parse_strict_non_neg_i32(s: &str) -> Option<i32> {
    parse_strict_ascii_int(s)
}

/// Returns `true` when `s` is digits with an optional single decimal point (`4`, `2.5`, `.5`).
pub(crate) fn is_plain_unsigned_decimal(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let mut saw_digit = false;
    let mut saw_dot = false;
    for &b in bytes {
        if b.is_ascii_digit() {
            saw_digit = true;
        } else if b == b'.' && !saw_dot {
            saw_dot = true;
        } else {
            return false;
        }
    }
    saw_digit
}

/// Extracts a validated `--custom-prop` name from Tailwind bracket (`[--x]`, `[var(--x)]`) or
/// shorthand paren (`(--x)`) syntax.
///
/// Returns:
/// - `Ok(Some(name))` when `raw` is a valid custom property reference.
/// - `Ok(None)` when `raw` does not look like a custom property reference.
/// - `Err(msg)` when `raw` targets `--` / `var(...)` / `(...)` syntax but the identifier is invalid.
pub(crate) fn try_parse_custom_var_ref(raw: &str) -> Result<Option<String>, String> {
    if let Some(inner) = raw.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        let name = inner.trim();
        if !name.starts_with("--") || name.len() <= 2 || !is_custom_var_ident(name) {
            return Err(format!(
                "invalid custom property reference `({inner})` (expected `(--name)`)"
            ));
        }
        return Ok(Some(name.to_owned()));
    }
    if let Some(inner) = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let t = inner.trim();
        if t.starts_with("--") {
            if t.len() <= 2 || !is_custom_var_ident(t) {
                return Err(format!("invalid custom property reference `[{inner}]`"));
            }
            return Ok(Some(t.to_owned()));
        }
        if let Some(var_inner) = t.strip_prefix("var(").and_then(|s| s.strip_suffix(')')) {
            let name = var_inner.trim();
            if !name.starts_with("--") || name.len() <= 2 || !is_custom_var_ident(name) {
                return Err(format!("invalid `var(...)` reference `[{inner}]`"));
            }
            return Ok(Some(name.to_owned()));
        }
    }
    Ok(None)
}

/// Decodes Tailwind arbitrary-value whitespace encoding: unescaped `_` becomes `' '`, while `\_`
/// produces a literal `'_'`.
pub(crate) fn decode_tailwind_underscores(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'_') {
            chars.next();
            out.push('_');
        } else if ch == '_' {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out
}

/// Returns the byte length of the UTF-8 character starting at `offset` in `src` (at least 1,
/// clamped to remaining bytes).
#[inline]
pub(crate) fn char_len_at(src: &str, offset: usize) -> usize {
    src.get(offset..)
        .and_then(|rest| rest.chars().next())
        .map_or(0, char::len_utf8)
}

#[cfg(test)]
mod tests {
    use crate::classes::{parse_class_token, utility::UtilityDecl};
    use nativeview_tables::filter::Filter;

    fn angle(token: &str) -> f32 {
        match parse_class_token(token, 0).expect(token).utility {
            UtilityDecl::MaskLinearAngle(d) | UtilityDecl::MaskConicAngle(d)
            | UtilityDecl::Rotate(d) | UtilityDecl::SkewX(d)
            | UtilityDecl::Filter { func: Some(Filter::HueRotate(d)), .. } => d,
            UtilityDecl::BgConic(gradient) => gradient.start_angle_deg,
            other => panic!("expected an angle in {token}, got {other:?}"),
        }
    }

    fn check_angles(prefixes: &[&str]) {
        for prefix in prefixes {
            for value in ["45deg", "50grad", "0.7853981634rad", ".125turn", "50GRAD"] {
                for (sign, expected) in [("", 45.0), ("-", -45.0)] {
                    let token = if *prefix == "bg-conic" {
                        format!("bg-conic-[from_{sign}{value},red,blue]")
                    } else {
                        format!("{prefix}-[{sign}{value}]")
                    };
                    assert!((angle(&token) - expected).abs() < 0.0001, "{token}");
                }
            }
        }
    }

    #[test]
    fn signed_mask_angles() {
        check_angles(&["mask-linear", "mask-conic"]);
        assert_eq!(angle("-mask-conic-[50grad]"), -45.0);
        assert!(parse_class_token("-mask-linear-from-50%", 0).is_err());
        assert!(parse_class_token("-mask-radial", 0).is_err());
    }

    #[test]
    fn signed_hue_angles() {
        check_angles(&["hue-rotate", "backdrop-hue-rotate"]);
        assert_eq!(angle("-hue-rotate-[50grad]"), -45.0);
        assert_eq!(angle("-hue-rotate-45"), -45.0);
        assert_eq!(angle("-backdrop-hue-rotate-[50grad]"), -45.0);
        assert!(parse_class_token("-blur-sm", 0).is_err());
    }

    #[test]
    fn signed_transform_and_gradient_angles() {
        check_angles(&["rotate", "skew-x", "bg-conic"]);
        assert_eq!(angle("bg-conic-[from_0,red,blue]"), 0.0);
        assert!(parse_class_token("bg-conic-[from_45,red,blue]", 0).is_err());
    }

    #[test]
    fn utility_angles_reject_invalid_units_and_overflow() {
        for prefix in ["mask-conic", "mask-linear", "rotate", "skew-x", "hue-rotate"] {
            for value in ["[none]", "[1foo]", "[NaN]", "[infdeg]", "[1e38turn]", "-2", "2deg"] {
                let token = format!("{prefix}-{value}");
                assert!(parse_class_token(&token, 0).is_err(), "{token}");
            }
        }
    }
}
