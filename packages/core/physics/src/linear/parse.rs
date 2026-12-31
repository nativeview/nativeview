//! CSS Easing Functions Level 2 §2.2.1–§2.2.2 `linear(...)` parser and stop canonicalizer.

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

/// Strictly validates a CSS Syntax Level 3 `<number>` token (`[+-]?(\d+(\.\d+)?|\.\d+)([eE][+-]?\d+)?`).
fn parse_css_number(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    if b.is_empty() {
        return None;
    }
    let mut i = 0;
    if matches!(b[i], b'+' | b'-') {
        i += 1;
    }
    let mut saw_int = false;
    while i < b.len() && b[i].is_ascii_digit() {
        saw_int = true;
        i += 1;
    }
    let mut saw_frac = false;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return None;
        }
        saw_frac = true;
    }
    if !saw_int && !saw_frac {
        return None;
    }
    if i < b.len() && matches!(b[i], b'e' | b'E') {
        i += 1;
        if i < b.len() && matches!(b[i], b'+' | b'-') {
            i += 1;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    let v: f64 = s.parse().ok()?;
    (v.is_finite() && (v as f32).is_finite()).then_some(v)
}

fn parse_stop_token(tok: &str) -> Result<StopToken, LinearEasingParseError> {
    if let Some(num) = tok.strip_suffix('%') {
        let pct = parse_css_number(num)
            .ok_or_else(|| LinearEasingParseError::new(format!("invalid percentage `{tok}`")))?;
        let input = pct / 100.0;
        if !input.is_finite() || !(input as f32).is_finite() {
            return Err(LinearEasingParseError::new(format!("non-finite percentage `{tok}`")));
        }
        Ok(StopToken::Percent(pct))
    } else {
        let num = parse_css_number(tok)
            .ok_or_else(|| LinearEasingParseError::new(format!("invalid stop token `{tok}`")))?;
        Ok(StopToken::Number(num))
    }
}

/// Parses and canonicalizes a CSS Easing Functions Level 2 `linear(...)` timing function per
/// W3C CSS Easing Functions Level 2 §2.2.1–§2.2.2.
///
/// Supports case-insensitive `linear(...)`, arbitrary ASCII whitespace, CSS `<number>` (including
/// signs, leading `.5`, and scientific notation), `<number> && <percentage>{1,2}` stop lengths
/// (1 or 2 percentages before or after the output value, including `< 0%` and `> 100%`), default
/// `0%`/`100%` endpoints, monotonic input clamping, and linear interpolation of omitted interior
/// inputs.
pub fn parse_css_linear_easing(raw: &str) -> Result<Vec<LinearStop>, LinearEasingParseError> {
    let trimmed = raw.trim();
    if trimmed.len() < 8
        || !trimmed[..6].eq_ignore_ascii_case("linear")
        || trimmed.as_bytes()[6] != b'('
        || !trimmed.ends_with(')')
    {
        return Err(LinearEasingParseError::new("expected `linear(<stop>, <stop>, ...)`"));
    }
    let inner = trimmed[7..trimmed.len() - 1].trim();
    if inner.is_empty() {
        return Err(LinearEasingParseError::new("empty `linear()` stop list"));
    }

    let mut raw_stops: Vec<(f64, Option<f64>, Option<f64>)> = Vec::new();
    for segment in inner.split(',') {
        let seg = segment.trim();
        if seg.is_empty() {
            return Err(LinearEasingParseError::new(
                "empty stop entry in `linear()` (leading, trailing, or consecutive comma)",
            ));
        }
        let mut toks = [None; 3];
        for (count, part) in seg.split_ascii_whitespace().enumerate() {
            if count >= 3 {
                return Err(LinearEasingParseError::new(format!(
                    "too many tokens in stop `{seg}` (expected `<number>` with at most two `<percentage>` values)"
                )));
            }
            toks[count] = Some(parse_stop_token(part)?);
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
                return Err(LinearEasingParseError::new(format!(
                    "invalid stop `{seg}`: expected `<number>` optionally paired with 1 or 2 contiguous `<percentage>` positions"
                )));
            }
        };
        raw_stops.push(entry);
    }

    if raw_stops.len() < 2 {
        return Err(LinearEasingParseError::new(
            "`linear()` requires at least 2 comma-separated stops",
        ));
    }

    let mut points: Vec<(Option<f64>, f64)> = Vec::with_capacity(raw_stops.len() * 2);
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
        if points.len() > MAX_LINEAR_STOPS {
            return Err(LinearEasingParseError::new(format!(
                "`linear()` exceeds maximum of {MAX_LINEAR_STOPS} stops"
            )));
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
