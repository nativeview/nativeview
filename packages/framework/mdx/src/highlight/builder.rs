//! Flat [`HighlightedCode`] line/span table builder shared by batch (`highlight_code`) and
//! checkpoint-based incremental (`IncrementalHighlighter`) highlighters.

use super::{HighlightLine, HighlightSpan, HighlightTokenRef, HighlightedCode, MdxTokenKind};

/// Builds a flat [`HighlightedCode`] table from either a contiguous or sparse token stream
/// (such as `limn-hl`, `tree-sitter`, or LSP semantic tokens).
///
/// Tracks a byte cursor against `code` via `tok.start..tok.end`:
/// - Auto-fills unstyled leading, intermediate, and trailing gaps as [`MdxTokenKind::Plain`].
/// - Skips non-monotonic, overlapping, out-of-bounds, or non-UTF-8-boundary spans safely without
///   panicking or duplicating text.
/// - Splits `\n` and `\r\n` (including `\r\n` split across token boundaries) while preserving bare
///   `\r` characters not followed by `\n`.
/// - Coalesces adjacent contiguous spans of the same [`MdxTokenKind`] within each line and flags
///   1-based `highlight_lines`.
pub fn highlight_lines_from_tokens<'a>(
    code: &'a str,
    highlight_lines: &[usize],
    stream: impl FnOnce(&mut dyn FnMut(HighlightTokenRef<'a>)),
) -> HighlightedCode {
    let mut out = HighlightedCode::new();
    highlight_lines_from_tokens_into(code, highlight_lines, &mut out, stream);
    out
}

/// Reuses `out`'s buffers to build a flat [`HighlightedCode`] table from a token stream with zero
/// steady-state heap allocations once `out` has sufficient capacity.
pub fn highlight_lines_from_tokens_into<'a>(
    code: &'a str,
    highlight_lines: &[usize],
    out: &mut HighlightedCode,
    stream: impl FnOnce(&mut dyn FnMut(HighlightTokenRef<'a>)),
) {
    out.clear();
    if code.is_empty() {
        return;
    }

    let line_count = code.as_bytes().iter().filter(|&&b| b == b'\n').count() + 1;
    if out.lines.capacity() < line_count {
        out.lines.reserve(line_count - out.lines.len());
    }
    let est_spans = (code.len() / 8 + line_count).min(8192);
    if out.spans.capacity() < est_spans {
        out.spans.reserve(est_spans - out.spans.len());
    }

    let mut builder = LineTokenBuilder::resume(out, 1, highlight_lines);
    let mut cursor = 0usize;

    let mut emit = |tok: HighlightTokenRef<'a>| {
        if tok.start >= tok.end || tok.start < cursor || tok.end > code.len() {
            return;
        }
        let Some(slice) = code.get(tok.start..tok.end) else {
            return;
        };
        if tok.start > cursor {
            builder.push_slice(MdxTokenKind::Plain, cursor, &code[cursor..tok.start]);
        }
        builder.push_slice(tok.kind, tok.start, slice);
        cursor = tok.end;
    };
    stream(&mut emit);

    if cursor < code.len() {
        builder.push_slice(MdxTokenKind::Plain, cursor, &code[cursor..]);
    }
    builder.finish();
}

pub(super) struct LineTokenBuilder<'o, 'h> {
    out: &'o mut HighlightedCode,
    cur_line_no: usize,
    cur_span_start: usize,
    pending_cr: Option<(MdxTokenKind, usize)>,
    highlight_lines: &'h [usize],
}

impl<'o, 'h> LineTokenBuilder<'o, 'h> {
    pub(super) fn resume(
        out: &'o mut HighlightedCode,
        start_line_no: usize,
        highlight_lines: &'h [usize],
    ) -> Self {
        let cur_span_start = out.spans.len();
        Self {
            out,
            cur_line_no: start_line_no,
            cur_span_start,
            pending_cr: None,
            highlight_lines,
        }
    }

    #[inline]
    pub(super) fn lines_len(&self) -> usize {
        self.out.lines.len()
    }

    #[inline]
    pub(super) fn spans_len(&self) -> usize {
        self.out.spans.len()
    }

    #[cfg(feature = "highlight-core")]
    #[inline]
    pub(super) fn is_at_clean_line_start(&self) -> bool {
        self.pending_cr.is_none() && self.cur_span_start == self.out.spans.len()
    }

    fn finish_line(&mut self) {
        let span_start = u32::try_from(self.cur_span_start).unwrap_or(u32::MAX);
        let span_end = u32::try_from(self.out.spans.len()).unwrap_or(u32::MAX);
        self.out.lines.push(HighlightLine {
            line_no: u32::try_from(self.cur_line_no).unwrap_or(u32::MAX),
            highlighted: self.highlight_lines.contains(&self.cur_line_no),
            span_start,
            span_end,
        });
        self.cur_line_no += 1;
        self.cur_span_start = self.out.spans.len();
    }

    pub(super) fn push_slice(&mut self, kind: MdxTokenKind, mut abs_start: usize, mut slice: &str) {
        if slice.is_empty() {
            return;
        }
        if let Some((cr_kind, cr_pos)) = self.pending_cr.take() {
            if let Some(after_nl) = slice.strip_prefix('\n') {
                self.finish_line();
                abs_start += 1;
                slice = after_nl;
            } else {
                push_span(
                    &mut self.out.spans,
                    self.cur_span_start,
                    cr_kind,
                    cr_pos,
                    cr_pos + 1,
                );
            }
        }

        let mut rest = slice;
        let mut pos = abs_start;
        while let Some(nl) = rest.find('\n') {
            let before = &rest[..nl];
            let seg = before.strip_suffix('\r').unwrap_or(before);
            push_span(
                &mut self.out.spans,
                self.cur_span_start,
                kind,
                pos,
                pos + seg.len(),
            );
            self.finish_line();
            pos += nl + 1;
            rest = &rest[nl + 1..];
        }

        if let Some(before_cr) = rest.strip_suffix('\r') {
            push_span(
                &mut self.out.spans,
                self.cur_span_start,
                kind,
                pos,
                pos + before_cr.len(),
            );
            self.pending_cr = Some((kind, pos + before_cr.len()));
        } else {
            push_span(
                &mut self.out.spans,
                self.cur_span_start,
                kind,
                pos,
                pos + rest.len(),
            );
        }
    }

    pub(super) fn finish(mut self) {
        if let Some((cr_kind, cr_pos)) = self.pending_cr.take() {
            push_span(
                &mut self.out.spans,
                self.cur_span_start,
                cr_kind,
                cr_pos,
                cr_pos + 1,
            );
        }
        self.finish_line();
    }
}

fn push_span(
    out: &mut Vec<HighlightSpan>,
    line_span_start: usize,
    kind: MdxTokenKind,
    start: usize,
    end: usize,
) {
    if start >= end {
        return;
    }
    let start_u32 = u32::try_from(start).unwrap_or(u32::MAX);
    let end_u32 = u32::try_from(end).unwrap_or(u32::MAX);
    if out.len() > line_span_start
        && let Some(last) = out.last_mut()
        && last.kind == kind
        && last.end == start_u32
    {
        last.end = end_u32;
        return;
    }
    out.push(HighlightSpan {
        kind,
        start: start_u32,
        end: end_u32,
    });
}
