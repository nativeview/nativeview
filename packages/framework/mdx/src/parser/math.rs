//! Display LaTeX math block (`$$...$$`) detection helpers.

use super::blocks::leading_indent_cols;

/// Parsed opening line of a display math block (`$$...$$`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MathBlockOpen<'a> {
    /// Standalone single-line display math (`$$ E = mc^2 $$`).
    SingleLine(&'a str),
    /// Multi-line display math opener (`$$` with optional whitespace).
    MultiLine {
        /// Leading indentation columns (`0..=3`) of the opening `$$` fence.
        indent: usize,
    },
}

/// Parse a display math block opener (`0..=3` leading indentation columns).
///
/// Matches either:
/// - Multi-line opener: `$$` followed only by spaces/tabs (`$$\n...\n$$`).
/// - Single-line block: `$$ <latex> $$` on its own line with non-empty content and no earlier
///   unescaped `$$` delimiter.
pub(crate) fn parse_math_block_open(line: &str) -> Option<MathBlockOpen<'_>> {
    let indent = leading_indent_cols(line);
    if indent >= 4 {
        return None;
    }
    let trimmed_start = line.trim_start_matches([' ', '\t']);
    if !trimmed_start.starts_with("$$") {
        return None;
    }
    let trimmed = trimmed_start.trim_end_matches([' ', '\t']);
    let after = &trimmed[2..];
    if after.is_empty() {
        return Some(MathBlockOpen::MultiLine { indent });
    }
    // Reject `$$$` or `$$$$` runs.
    if after.starts_with('$') {
        return None;
    }
    let inner = after.strip_suffix("$$")?;
    // Ensure closing `$$` is not preceded by an odd number of backslashes (`\$$`).
    if !trailing_backslashes(inner).is_multiple_of(2) {
        return None;
    }
    // Reject unescaped trailing `$` so `$$a$$$` is not misparsed as `Block::Math { latex: "a$" }`.
    if let Some(before_dollar) = inner.strip_suffix('$')
        && trailing_backslashes(before_dollar).is_multiple_of(2)
    {
        return None;
    }
    // Reject multiple `$$...$$` spans on the same line (e.g. `$$a$$ and $$b$$`), which belong to
    // inline paragraph parsing instead of a single display block.
    if contains_unescaped_double_dollar(inner) {
        return None;
    }
    let latex = inner.trim();
    if latex.is_empty() {
        return None;
    }
    Some(MathBlockOpen::SingleLine(latex))
}

/// Check whether `line` closes a multi-line `$$` display math block (`0..=3` leading cols,
/// literal `$$` plus optional trailing whitespace).
pub(crate) fn is_math_block_close(line: &str) -> bool {
    if leading_indent_cols(line) >= 4 {
        return false;
    }
    line.trim_matches([' ', '\t']) == "$$"
}

fn trailing_backslashes(s: &str) -> usize {
    s.bytes().rev().take_while(|&b| b == b'\\').count()
}

fn contains_unescaped_double_dollar(s: &str) -> bool {
    let bytes = s.as_bytes();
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
            return true;
        }
        i += 1;
    }
    false
}
