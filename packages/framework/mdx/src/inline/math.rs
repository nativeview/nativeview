//! Linear-time Pandoc/KaTeX-compatible inline LaTeX math (`$...$` and inline `$$...$$`) scanner.

use super::ScanLimits;

/// Parse an inline math span starting at byte `0` of `rest` without cross-call failure limits.
pub(crate) fn parse_inline_math(rest: &str) -> Option<(String, usize)> {
    let mut limits = ScanLimits::default();
    parse_inline_math_with_limits(rest, &mut limits)
}

/// Parse an inline math span starting at byte `0` of `rest`, updating `limits` on EOF misses so
/// unclosed `$` / `$$` characters never trigger quadratic backtracking.
///
/// Rules for single-dollar `$...$` spans (Pandoc/KaTeX standard):
/// - Opening `$` must not be followed by ASCII whitespace (`$ 5` is literal currency).
/// - Closing `$` must not be preceded by ASCII whitespace (`5 $` is literal) and must not be
///   followed by an ASCII digit (`$5 and $10` is literal currency).
/// - Backslash escapes are respected: `\$` does not close the span, whereas `\\$` has an escaped
///   backslash followed by a valid closing `$`.
///
/// Rules for inline double-dollar `$$...$$` spans inside a paragraph:
/// - Matches until the next unescaped `$$` with non-empty trimmed content; unclosed `$$` or `$$$`
///   runs return `None` so callers emit the entire `$` run verbatim without splitting `$$` into
///   empty `$` + `$`.
pub(crate) fn parse_inline_math_with_limits(
    rest: &str,
    limits: &mut ScanLimits,
) -> Option<(String, usize)> {
    let bytes = rest.as_bytes();
    let run = bytes.iter().take_while(|&&b| b == b'$').count();
    match run {
        1 => scan_single_dollar(rest, limits),
        2 => scan_double_dollar(rest, limits),
        _ => None,
    }
}

fn scan_single_dollar(rest: &str, limits: &mut ScanLimits) -> Option<(String, usize)> {
    if limits.no_close_dollar {
        return None;
    }
    let after = &rest[1..];
    let bytes = after.as_bytes();
    if bytes.is_empty() || bytes[0].is_ascii_whitespace() {
        return None;
    }

    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            let bs = bytes[i..].iter().take_while(|&&b| b == b'\\').count();
            if bs % 2 == 1 && bytes.get(i + bs) == Some(&b'$') {
                // Escaped `\$` inside math does not close the span.
                i += bs + 1;
            } else {
                // Even backslash run (e.g. `\\$`) leaves any following `$` unescaped.
                i += bs;
            }
            continue;
        }
        if bytes[i] == b'$' {
            let inner = &after[..i];
            let valid_close = !inner.is_empty()
                && !inner.as_bytes()[inner.len() - 1].is_ascii_whitespace()
                && !bytes.get(i + 1).is_some_and(u8::is_ascii_digit);
            if valid_close {
                return Some((inner.to_string(), 1 + i + 1));
            }
            // Valid LaTeX inline math never contains an unescaped `$`; bail on this opener in O(1)
            // amortized time without poisoning later valid `$...$` spans in the same paragraph.
            return None;
        }
        i += 1;
    }

    limits.no_close_dollar = true;
    None
}

fn scan_double_dollar(rest: &str, limits: &mut ScanLimits) -> Option<(String, usize)> {
    if limits.no_close_double_dollar {
        return None;
    }
    let after = &rest[2..];
    let bytes = after.as_bytes();
    if bytes.is_empty() {
        return None;
    }

    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            let bs = bytes[i..].iter().take_while(|&&b| b == b'\\').count();
            if bs % 2 == 1 && bytes.get(i + bs) == Some(&b'$') {
                i += bs + 1;
            } else {
                i += bs;
            }
            continue;
        }
        if bytes[i] == b'$' && bytes.get(i + 1) == Some(&b'$') {
            let inner = after[..i].trim();
            if !inner.is_empty() {
                return Some((inner.to_string(), 2 + i + 2));
            }
            return None;
        }
        i += 1;
    }

    limits.no_close_double_dollar = true;
    None
}
