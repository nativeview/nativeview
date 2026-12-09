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
