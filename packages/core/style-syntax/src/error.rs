//! Diagnostic error types and zero-allocation bounded Damerau-Levenshtein suggestions.

use core::fmt;

use crate::span::{ByteSpan, LineCol};

/// Parse error produced by [`crate::parse_classes`] or [`crate::parse_class_token`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleSyntaxError {
    /// Exact byte span of the offending token or variant segment in the input.
    pub span: ByteSpan,
    /// Human-readable error message.
    pub message: String,
    /// Optional suggestion text (for example `"Did you mean 'items-center'?"`).
    pub suggestion: Option<String>,
}

impl StyleSyntaxError {
    const START: &'static str = "Did you mean '";
    const END: &'static str = "'?";

    /// The replacement for the offending span, without surrounding diagnostic prose.
    pub fn replacement(&self) -> Option<&str> {
        self.suggestion.as_deref()?.strip_prefix(Self::START)?.strip_suffix(Self::END)
    }

    /// Creates a new [`StyleSyntaxError`] without a suggestion.
    #[inline]
    pub fn new(span: ByteSpan, message: impl Into<String>) -> Self {
        Self {
            span,
            message: message.into(),
            suggestion: None,
        }
    }

    /// Creates a new [`StyleSyntaxError`] with an optional suggested replacement token.
    pub fn with_candidate(
        span: ByteSpan,
        message: impl Into<String>,
        candidate: Option<String>,
    ) -> Self {
        Self {
            span,
            message: message.into(),
            suggestion: candidate.map(|c| format!("{}{c}{}", Self::START, Self::END)),
        }
    }
}

impl fmt::Display for StyleSyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.suggestion {
            Some(sug) => write!(f, "style syntax error at {}: {}. {}", self.span, self.message, sug),
            None => write!(f, "style syntax error at {}: {}", self.span, self.message),
        }
    }
}

impl std::error::Error for StyleSyntaxError {}

/// Parse error produced by [`crate::parse_css_theme`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CssParseError {
    /// Exact byte span where the CSS error occurred.
    pub span: ByteSpan,
    /// 1-based line and column of `span.start`.
    pub location: LineCol,
    /// Human-readable error message.
    pub message: String,
}

impl CssParseError {
    /// Creates a new [`CssParseError`] at `span` and `location`.
    #[inline]
    pub fn new(span: ByteSpan, location: LineCol, message: impl Into<String>) -> Self {
        Self {
            span,
            location,
            message: message.into(),
        }
    }
}

impl fmt::Display for CssParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CSS theme parse error at {}: {}", self.location, self.message)
    }
}

impl std::error::Error for CssParseError {}

/// Maximum ASCII byte length handled by the stack-allocated edit-distance matrix.
const MAX_EDIT_LEN: usize = 64;

/// Computes the bounded Optimal String Alignment (Damerau-Levenshtein) distance between ASCII
/// tokens `a` and `b`, returning `None` if the distance exceeds `max_dist` or either string
/// exceeds 64 bytes.
///
/// Adjacent transpositions (such as `hovre` -> `hover`) count as a single edit, and the
/// calculation performs zero heap allocations.
pub fn bounded_edit_distance(a: &str, b: &str, max_dist: usize) -> Option<usize> {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let m = ab.len();
    let n = bb.len();
    if m.abs_diff(n) > max_dist || m > MAX_EDIT_LEN || n > MAX_EDIT_LEN {
        return None;
    }
    if m == 0 {
        return (n <= max_dist).then_some(n);
    }
    if n == 0 {
        return (m <= max_dist).then_some(m);
    }

    let mut prev2 = [0usize; MAX_EDIT_LEN + 1];
    let mut prev1 = [0usize; MAX_EDIT_LEN + 1];
    let mut curr = [0usize; MAX_EDIT_LEN + 1];

    for (j, slot) in prev1.iter_mut().take(n + 1).enumerate() {
        *slot = j;
    }

    for i in 1..=m {
        curr[0] = i;
        let mut row_min = curr[0];
        let ai = ab[i - 1];
        for j in 1..=n {
            let bj = bb[j - 1];
            let cost = usize::from(ai != bj);
            let del = prev1[j] + 1;
            let ins = curr[j - 1] + 1;
            let sub = prev1[j - 1] + cost;
            let mut best = del.min(ins).min(sub);
            if i > 1 && j > 1 && ai == bb[j - 2] && ab[i - 2] == bj {
                best = best.min(prev2[j - 2] + 1);
            }
            curr[j] = best;
            if best < row_min {
                row_min = best;
            }
        }
        if row_min > max_dist {
            return None;
        }
        prev2[..=n].copy_from_slice(&prev1[..=n]);
        prev1[..=n].copy_from_slice(&curr[..=n]);
    }

    let dist = prev1[n];
    (dist <= max_dist).then_some(dist)
}

/// Picks the closest string from `candidates` within an adaptive edit-distance budget.
///
/// Returns `None` when no candidate is close enough.
pub fn closest_match<'a>(input: &str, candidates: &[&'a str]) -> Option<&'a str> {
    let max_dist = adaptive_max_distance(input.len());
    if max_dist == 0 {
        return None;
    }
    let mut best: Option<(&'a str, usize)> = None;
    for &cand in candidates {
        if let Some(dist) = bounded_edit_distance(input, cand, max_dist) {
            let replace = match best {
                None => true,
                Some((prev_cand, prev_dist)) => {
                    dist < prev_dist
                        || (dist == prev_dist && cand.len().abs_diff(input.len()) < prev_cand.len().abs_diff(input.len()))
                }
            };
            if replace {
                best = Some((cand, dist));
                if dist == 1 && cand.len() == input.len() {
                    // Single substitution or transposition of identical length is optimal.
                    return Some(cand);
                }
            }
        }
    }
    best.map(|(c, _)| c)
}

#[inline]
const fn adaptive_max_distance(len: usize) -> usize {
    match len {
        0..=1 => 0,
        2..=3 => 1,
        4..=8 => 2,
        _ => 3,
    }
}
