//! CSS Easing Functions Level 2 §2.2.1–§2.2.2 `linear(...)` parser and stop canonicalizer.
//!
//! Tokenizes per CSS Syntax Level 3 §4.2–§4.3 (strict ASCII whitespace `U+0009/000A/000C/000D/0020`,
//! `/* ... */` comments, adjacent `<number>`/`<percentage>` tokens such as `50%0.25` and
//! `0.5-50%`), enforces [`MAX_LINEAR_STOPS`] in O(1) memory during scanning, and slices exclusively
//! on verified ASCII boundaries so arbitrary multi-byte UTF-8 inputs never panic.

use core::fmt;

use super::{normalize_zero, LinearStop, MAX_LINEAR_STOPS};

/// Parse error returned by [`parse_css_linear_easing`] and [`super::LinearCurve::parse_css`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinearEasingParseError {
    message: String,
}

impl LinearEasingParseError {
    #[inline]
    fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }
}

impl fmt::Display for LinearEasingParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LinearEasingParseError {}

#[derive(Clone, Copy)]
enum StopToken {
    Number(f64),
    Percent(f64),
}

/// CSS Syntax Level 3 §4.2 whitespace (`U+0009`, `U+000A`, `U+000C`, `U+000D`, `U+0020`;
/// excludes `\x0B` vertical tab and Unicode non-ASCII spaces such as `\u{00A0}`).
#[inline]
const fn is_css_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0C)
}

fn skip_ws_and_comments(b: &[u8], pos: &mut usize) -> Result<(), LinearEasingParseError> {
    loop {
        while *pos < b.len() && is_css_ws(b[*pos]) {
            *pos += 1;
        }
        if b.get(*pos..*pos + 2) == Some(b"/*") {
            *pos += 2;
            let mut closed = false;
            while *pos + 1 < b.len() {
                if b[*pos] == b'*' && b[*pos + 1] == b'/' {
                    *pos += 2;
                    closed = true;
                    break;
                }
                *pos += 1;
            }
            if !closed {
                return Err(LinearEasingParseError::new("unterminated comment in `linear()`"));
            }
        } else {
            return Ok(());
        }
    }
}

/// CSS Syntax Level 3 §4.3.3 `starts with a number`.
#[inline]
fn starts_with_number(b: &[u8], pos: usize) -> bool {
    let Some(&c0) = b.get(pos) else {
        return false;
    };
    if c0.is_ascii_digit() {
        return true;
    }
    if c0 == b'.' {
        return b.get(pos + 1).is_some_and(u8::is_ascii_digit);
    }
    if matches!(c0, b'+' | b'-') {
        return match b.get(pos + 1) {
            Some(&c1) if c1.is_ascii_digit() => true,
            Some(b'.') => b.get(pos + 2).is_some_and(u8::is_ascii_digit),
            _ => false,
        };
    }
    false
}

/// CSS Syntax Level 3 §4.3.9 `would start an ident sequence` (used to detect disallowed dimension
/// units like `25px` or `1em` attached to a number, while permitting adjacent `-50%` or `+50%`).
#[inline]
fn starts_ident_after_number(b: &[u8], pos: usize) -> bool {
    let Some(&c0) = b.get(pos) else {
        return false;
    };
    if c0.is_ascii_alphabetic() || c0 == b'_' || c0 >= 0x80 || c0 == b'\\' {
        return true;
    }
    if c0 == b'-' {
        return matches!(
            b.get(pos + 1),
            Some(&c1) if c1.is_ascii_alphabetic() || c1 == b'_' || c1 == b'-' || c1 >= 0x80 || c1 == b'\\'
        );
    }
    false
}

/// Scans one CSS Syntax Level 3 `<number>` or `<percentage>` token at `*pos`.
fn scan_stop_token(b: &[u8], pos: &mut usize) -> Result<StopToken, LinearEasingParseError> {
    if !starts_with_number(b, *pos) {
        return Err(LinearEasingParseError::new(
            "expected `<number>` or `<percentage>` token in `linear()` stop",
        ));
    }
    let start = *pos;
    if matches!(b[*pos], b'+' | b'-') {
        *pos += 1;
    }
    while *pos < b.len() && b[*pos].is_ascii_digit() {
        *pos += 1;
    }
    if b.get(*pos) == Some(&b'.') && b.get(*pos + 1).is_some_and(u8::is_ascii_digit) {
        *pos += 1;
        while *pos < b.len() && b[*pos].is_ascii_digit() {
            *pos += 1;
        }
    }
    // Optional exponent (`e`/`E` followed by optional sign and at least one ASCII digit).
    if b.get(*pos).is_some_and(|&c| c == b'e' || c == b'E') {
        let mut exp_i = *pos + 1;
        if b.get(exp_i).is_some_and(|&c| c == b'+' || c == b'-') {
            exp_i += 1;
        }
        if b.get(exp_i).is_some_and(u8::is_ascii_digit) {
            *pos = exp_i;
            while *pos < b.len() && b[*pos].is_ascii_digit() {
                *pos += 1;
            }
        }
    }
    let num_str = core::str::from_utf8(&b[start..*pos])
        .map_err(|_| LinearEasingParseError::new("invalid UTF-8 in `linear()` number"))?;
    let val: f64 = num_str
        .parse()
        .map_err(|_| LinearEasingParseError::new(format!("invalid number `{num_str}`")))?;
    if !val.is_finite() {
        return Err(LinearEasingParseError::new(format!("non-finite number `{num_str}`")));
    }

    if b.get(*pos) == Some(&b'%') {
        *pos += 1;
        let input = val / 100.0;
        if !input.is_finite() || !(input as f32).is_finite() {
            return Err(LinearEasingParseError::new(format!("non-finite percentage `{num_str}%`")));
        }
        return Ok(StopToken::Percent(val));
    }
    if !(val as f32).is_finite() {
        return Err(LinearEasingParseError::new(format!("non-finite number `{num_str}`")));
    }
    if starts_ident_after_number(b, *pos) {
        return Err(LinearEasingParseError::new(format!(
            "unsupported unit on `{num_str}` in `linear()` (only `<number>` and `<percentage>` are valid)"
        )));
    }
    Ok(StopToken::Number(val))
}

/// Parses and canonicalizes a CSS Easing Functions Level 2 `linear(...)` timing function per
/// W3C CSS Easing Functions Level 2 §2.2.1–§2.2.2 and CSS Syntax Level 3 tokenization.
///
/// Supports case-insensitive `linear(...)`, strict CSS ASCII whitespace, `/* ... */` comments,
/// adjacent `<number>`/`<percentage>` tokens (such as `50%0.25`, `25%75%0.5`, `0.5-50%`,
/// `0.5+50%`, `0.5 25%75%`), `<number> && <percentage>{1,2}` stop lengths (including `< 0%` and
/// `> 100%`), default `0%`/`100%` endpoints, monotonic input clamping, and linear interpolation of
/// omitted interior inputs. Enforces [`MAX_LINEAR_STOPS`] in O(1) memory while scanning.
pub fn parse_css_linear_easing(raw: &str) -> Result<Vec<LinearStop>, LinearEasingParseError> {
    let bytes = raw.as_bytes();
    let mut pos = 0usize;
    skip_ws_and_comments(bytes, &mut pos)?;
    if !bytes
        .get(pos..pos + 6)
        .is_some_and(|b| b.eq_ignore_ascii_case(b"linear"))
        || bytes.get(pos + 6) != Some(&b'(')
    {
        return Err(LinearEasingParseError::new("expected `linear(<stop>, <stop>, ...)`"));
    }
    pos += 7;
    skip_ws_and_comments(bytes, &mut pos)?;
    if pos == bytes.len() {
        return Err(LinearEasingParseError::new("unclosed `linear(` parenthesis"));
    }
    if bytes[pos] == b')' {
        return Err(LinearEasingParseError::new("empty `linear()` stop list"));
    }

    let mut raw_stops: Vec<(f64, Option<f64>, Option<f64>)> = Vec::new();
    let mut total_points = 0usize;

    loop {
        skip_ws_and_comments(bytes, &mut pos)?;
        if pos == bytes.len() {
            return Err(LinearEasingParseError::new("unclosed `linear(` parenthesis"));
        }
        if bytes[pos] == b',' || bytes[pos] == b')' {
            return Err(LinearEasingParseError::new(
                "empty stop entry in `linear()` (leading, trailing, or consecutive comma)",
            ));
        }

        let mut toks = [None; 3];
        let mut tok_count = 0usize;
        while pos < bytes.len() && bytes[pos] != b',' && bytes[pos] != b')' {
            if tok_count >= 3 {
                return Err(LinearEasingParseError::new(
                    "too many tokens in `linear()` stop (expected `<number>` with at most two `<percentage>` values)",
                ));
            }
            toks[tok_count] = Some(scan_stop_token(bytes, &mut pos)?);
            tok_count += 1;
            skip_ws_and_comments(bytes, &mut pos)?;
        }

        let entry = match (toks[0], toks[1], toks[2]) {
            (Some(StopToken::Number(y)), None, None) => (y, None, None),
            (Some(StopToken::Number(y)), Some(StopToken::Percent(p1)), None)
            | (Some(StopToken::Percent(p1)), Some(StopToken::Number(y)), None) => {
                (y, Some(p1), None)
            }
            (
                Some(StopToken::Number(y)),
                Some(StopToken::Percent(p1)),
                Some(StopToken::Percent(p2)),
            )
            | (
                Some(StopToken::Percent(p1)),
                Some(StopToken::Percent(p2)),
                Some(StopToken::Number(y)),
            ) => (y, Some(p1), Some(p2)),
            _ => {
                return Err(LinearEasingParseError::new(
                    "invalid `linear()` stop: expected `<number>` optionally paired with 1 or 2 contiguous `<percentage>` positions",
                ));
            }
        };

        total_points += 1 + usize::from(entry.2.is_some());
        if total_points > MAX_LINEAR_STOPS {
            return Err(LinearEasingParseError::new(format!(
                "`linear()` exceeds maximum of {MAX_LINEAR_STOPS} stops"
            )));
        }
        raw_stops.push(entry);

        if pos == bytes.len() {
            return Err(LinearEasingParseError::new("unclosed `linear(` parenthesis"));
        }
        if bytes[pos] == b')' {
            pos += 1;
            break;
        }
        // Must be `,` here; consume it and verify another stop follows before `)`.
        pos += 1;
        skip_ws_and_comments(bytes, &mut pos)?;
        if pos == bytes.len() {
            return Err(LinearEasingParseError::new("unclosed `linear(` parenthesis"));
        }
        if bytes[pos] == b')' {
            return Err(LinearEasingParseError::new("trailing comma in `linear()` stop list"));
        }
    }

    skip_ws_and_comments(bytes, &mut pos)?;
    if pos != bytes.len() {
        return Err(LinearEasingParseError::new(
            "unexpected trailing characters after `linear()`",
        ));
    }

    if raw_stops.len() < 2 {
        return Err(LinearEasingParseError::new(
            "`linear()` requires at least 2 comma-separated stops",
        ));
    }

    let mut points: Vec<(Option<f64>, f64)> = Vec::with_capacity(total_points);
    let mut largest_input = f64::NEG_INFINITY;
    let last_idx = raw_stops.len() - 1;

    for (idx, &(output, p1, p2)) in raw_stops.iter().enumerate() {
        let first_input = if let Some(pct1) = p1 {
            let v = (pct1 / 100.0).max(largest_input);
            largest_input = v;
            Some(v)
        } else if idx == 0 {
            largest_input = 0.0;
            Some(0.0)
        } else if idx == last_idx {
            let v = 1.0_f64.max(largest_input);
            largest_input = v;
            Some(v)
        } else {
            None
        };
        points.push((first_input, output));
        if let Some(pct2) = p2 {
            let v2 = (pct2 / 100.0).max(largest_input);
            largest_input = v2;
            points.push((Some(v2), output));
        }
    }

    let mut i = 0usize;
    while i < points.len() {
        if points[i].0.is_none() {
            let run_start = i;
            while i < points.len() && points[i].0.is_none() {
                i += 1;
            }
            let run_end = i;
            let (Some(a), Some(b)) = (
                run_start.checked_sub(1).and_then(|k| points[k].0),
                points.get(run_end).and_then(|p| p.0),
            ) else {
                return Err(LinearEasingParseError::new(
                    "unbounded omitted stop position in `linear()`",
                ));
            };
            let segments = (run_end - run_start + 1) as f64;
            for (k, slot) in points[run_start..run_end].iter_mut().enumerate() {
                slot.0 = Some(a + (b - a) * ((k + 1) as f64 / segments));
            }
        } else {
            i += 1;
        }
    }

    let mut out = Vec::with_capacity(points.len());
    let mut prev_f32 = f32::NEG_INFINITY;
    for (input_opt, output_f64) in points {
        let input_f64 = input_opt.unwrap_or(0.0);
        let input = normalize_zero((input_f64 as f32).max(prev_f32));
        let output = normalize_zero(output_f64 as f32);
        if !input.is_finite() || !output.is_finite() {
            return Err(LinearEasingParseError::new(
                "non-finite stop value after `linear()` canonicalization",
            ));
        }
        prev_f32 = input;
        out.push(LinearStop::new(input, output));
    }

    Ok(out)
}
