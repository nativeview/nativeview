//! Cuts highlighted lines at code-reference byte ranges, so each reference renders as one link
//! around the syntax-colored pieces it covers.

use std::borrow::Cow;
use std::ops::Range;

use crate::highlight::{HighlightSpan, HighlightedCode};

/// Source text of `highlighted` (token texts joined with `\n`), the coordinate space of
/// [`overlay_code_refs`] ranges.
///
/// Borrows `code` directly with zero allocations when `code` contains no `\r\n` line endings and
/// `highlighted` covers `code` contiguously (the common case).
#[must_use]
pub fn highlighted_source<'a>(highlighted: &HighlightedCode, code: &'a str) -> Cow<'a, str> {
    if !code.as_bytes().contains(&b'\r') && !highlighted.is_empty() {
        return Cow::Borrowed(code);
    }
    let mut out = String::with_capacity(code.len());
    for (n, (_, spans)) in highlighted.iter_lines().enumerate() {
        if n > 0 {
            out.push('\n');
        }
        for span in spans {
            out.push_str(span.text(code));
        }
    }
    Cow::Owned(out)
}

/// Consecutive token pieces of a highlighted line: one unlinked piece, or every piece of one
/// reference range (an identifier the highlighter split into several tokens stays one link).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedRun {
    /// Syntax token pieces referencing byte ranges in the source string, each keeping its kind.
    pub spans: Vec<HighlightSpan>,
    /// Index into the `ranges` passed to [`overlay_code_refs`].
    pub link: Option<usize>,
}

/// Cuts each line's tokens at the (sorted, non-overlapping) byte `ranges` of
/// [`highlighted_source`]: pieces covered by one range form one [`LinkedRun`].
#[must_use]
pub fn overlay_code_refs(
    highlighted: &HighlightedCode,
    ranges: &[Range<usize>],
) -> Vec<Vec<LinkedRun>> {
    let mut offset = 0usize;
    let mut r = 0usize;
    highlighted
        .iter_lines()
        .map(|(_, line_spans)| {
            let mut out: Vec<LinkedRun> = Vec::with_capacity(line_spans.len());
            for token in line_spans {
                let tok_len = token.len();
                let (start, end) = (offset, offset + tok_len);
                let mut pos = start;
                while pos < end {
                    while r < ranges.len() && ranges[r].end <= pos {
                        r += 1;
                    }
                    let (piece_end, link) = match ranges.get(r) {
                        Some(range) if range.start <= pos => (range.end.min(end), Some(r)),
                        Some(range) => (range.start.min(end), None),
                        None => (end, None),
                    };
                    let rel_start = (pos - start) as u32;
                    let rel_end = (piece_end - start) as u32;
                    let span = HighlightSpan {
                        kind: token.kind,
                        start: token.start + rel_start,
                        end: token.start + rel_end,
                    };
                    match out.last_mut() {
                        Some(run) if link.is_some() && run.link == link => run.spans.push(span),
                        _ => out.push(LinkedRun {
                            spans: vec![span],
                            link,
                        }),
                    }
                    pos = piece_end;
                }
                offset = end;
            }
            offset += 1; // '\n'
            out
        })
        .collect()
}
