//! Cuts highlighted lines at code-reference byte ranges, so each reference renders as one link
//! around the syntax-colored pieces it covers.

use std::ops::Range;

use crate::highlight::{HighlightLine, HighlightSpan};

/// Source text of highlighted `lines` (token texts joined with `\n`), the coordinate space of
/// [`overlay_code_refs`] ranges.
#[must_use]
pub fn highlighted_source(lines: &[HighlightLine]) -> String {
    let mut out = String::new();
    for (n, line) in lines.iter().enumerate() {
        if n > 0 {
            out.push('\n');
        }
        for span in &line.tokens {
            out.push_str(&span.text);
        }
    }
    out
}

/// Consecutive token pieces of a highlighted line: one unlinked piece, or every piece of one
/// reference range (an identifier the highlighter split into several tokens stays one link).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedRun {
    /// Syntax token pieces, each keeping its token kind.
    pub spans: Vec<HighlightSpan>,
    /// Index into the `ranges` passed to [`overlay_code_refs`].
    pub link: Option<usize>,
}

/// Cuts each line's tokens at the (sorted, non-overlapping) byte `ranges` of
/// [`highlighted_source`]: pieces covered by one range form one [`LinkedRun`].
#[must_use]
pub fn overlay_code_refs(lines: &[HighlightLine], ranges: &[Range<usize>]) -> Vec<Vec<LinkedRun>> {
    let mut offset = 0usize;
    let mut r = 0usize;
    lines
        .iter()
        .map(|line| {
            let mut out: Vec<LinkedRun> = Vec::with_capacity(line.tokens.len());
            for token in &line.tokens {
                let (start, end) = (offset, offset + token.text.len());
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
                    let span = HighlightSpan {
                        kind: token.kind,
                        text: token
                            .text
                            .get(pos - start..piece_end - start)
                            .unwrap_or_default()
                            .to_owned(),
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
