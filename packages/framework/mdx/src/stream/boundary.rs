//! Safe commit-boundary scanner for [`super::StreamingMarkdownParser`].

use std::borrow::Cow;

use crate::directive::{is_directive_close, parse_directive_open};
use crate::parser::{
    MathBlockOpen, is_math_block_close, is_table_header_and_sep, is_thematic_break,
    leading_indent_cols, looks_like_table_row, parse_atx_heading, parse_code_fence_open,
    parse_link_ref_def, parse_list_marker, parse_math_block_open, parse_setext_underline,
    strip_blockquote_prefix, strip_indent_cols,
};
use crate::tag::starts_with_component_tag;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenBlock {
    None,
    FencedCode { ch: u8, len: usize },
    Math,
    Directive {
        min_colons: usize,
        depth: usize,
        in_fence: Option<(u8, usize)>,
        in_math: bool,
    },
    Component,
    IndentedCode,
    List {
        saw_blank: bool,
        content_indent: usize,
        fence_indent: usize,
        in_fence: Option<(u8, usize)>,
        in_math: bool,
    },
    Blockquote,
    Table,
    Paragraph,
}

/// Scans complete `\n`-terminated lines in `pending` and returns the largest byte offset
/// `<= pending.len()` that ends an unambiguously finalized top-level block sequence.
/// Returns `0` when no safe boundary exists yet.
pub(super) fn find_safe_commit_byte_len(pending: &str) -> usize {
    let Some(last_nl) = pending.rfind('\n') else {
        return 0;
    };
    let complete = &pending[..=last_nl];
    let mut line_spans: Vec<(usize, usize, &str)> = Vec::new();
    let mut offset = 0usize;
    for chunk in complete.split_inclusive('\n') {
        let end = offset + chunk.len();
        let no_lf = chunk.strip_suffix('\n').unwrap_or(chunk);
        let text = no_lf.strip_suffix('\r').unwrap_or(no_lf);
        line_spans.push((offset, end, text));
        offset = end;
    }

    let mut state = OpenBlock::None;
    let mut safe_end = 0usize;
    let mut i = 0usize;

    while i < line_spans.len() {
        let (line_start, line_end, line) = line_spans[i];
        let trimmed = line.trim();

        match state {
            OpenBlock::FencedCode { ch, len } => {
                if leading_indent_cols(line) < 4 {
                    let run = trimmed.bytes().take_while(|&b| b == ch).count();
                    if run >= len && trimmed[run..].trim().is_empty() {
                        safe_end = line_end;
                        state = OpenBlock::None;
                    }
                }
                i += 1;
            }
            OpenBlock::Math => {
                if is_math_block_close(line) {
                    safe_end = line_end;
                    state = OpenBlock::None;
                }
                i += 1;
            }
            OpenBlock::Directive {
                min_colons,
                depth,
                mut in_fence,
                mut in_math,
            } => {
                if in_math {
                    if is_math_block_close(line) {
                        in_math = false;
                    }
                    state = OpenBlock::Directive {
                        min_colons,
                        depth,
                        in_fence,
                        in_math,
                    };
                } else if let Some((fch, flen)) = in_fence {
                    let run = trimmed.bytes().take_while(|&b| b == fch).count();
                    if run >= flen && trimmed[run..].trim().is_empty() {
                        in_fence = None;
                    }
                    state = OpenBlock::Directive {
                        min_colons,
                        depth,
                        in_fence,
                        in_math,
                    };
                } else if let Some((_, fch, flen, _)) = parse_code_fence_open(trimmed) {
                    state = OpenBlock::Directive {
                        min_colons,
                        depth,
                        in_fence: Some((fch, flen)),
                        in_math: false,
                    };
                } else if matches!(
                    parse_math_block_open(line),
                    Some(MathBlockOpen::MultiLine { .. })
                ) {
                    state = OpenBlock::Directive {
                        min_colons,
                        depth,
                        in_fence: None,
                        in_math: true,
                    };
                } else if parse_directive_open(trimmed, 3).is_some() {
                    state = OpenBlock::Directive {
                        min_colons,
                        depth: depth + 1,
                        in_fence: None,
                        in_math: false,
                    };
                } else if is_directive_close(trimmed, min_colons) {
                    if depth <= 1 {
                        safe_end = line_end;
                        state = OpenBlock::None;
                    } else {
                        state = OpenBlock::Directive {
                            min_colons,
                            depth: depth - 1,
                            in_fence: None,
                            in_math: false,
                        };
                    }
                }
                i += 1;
            }
            OpenBlock::Component => {
                if trimmed.is_empty() {
                    safe_end = line_end;
                    state = OpenBlock::None;
                }
                i += 1;
            }
            OpenBlock::IndentedCode => {
                if trimmed.is_empty() || leading_indent_cols(line) >= 4 {
                    i += 1;
                } else {
                    safe_end = line_start;
                    state = OpenBlock::None;
                }
            }
            OpenBlock::List {
                saw_blank,
                content_indent,
                fence_indent,
                mut in_fence,
                mut in_math,
            } => {
                if in_math {
                    let stripped = strip_indent_cols(line, fence_indent);
                    if is_math_block_close(stripped.as_ref()) {
                        in_math = false;
                    }
                    state = OpenBlock::List {
                        saw_blank: false,
                        content_indent,
                        fence_indent,
                        in_fence,
                        in_math,
                    };
                    i += 1;
                } else if let Some((fch, flen)) = in_fence {
                    let stripped = strip_indent_cols(line, fence_indent);
                    if leading_indent_cols(stripped.as_ref()) < 4 {
                        let t = stripped.trim();
                        let run = t.bytes().take_while(|&b| b == fch).count();
                        if run >= flen && t[run..].trim().is_empty() {
                            in_fence = None;
                        }
                    }
                    state = OpenBlock::List {
                        saw_blank: false,
                        content_indent,
                        fence_indent,
                        in_fence,
                        in_math,
                    };
                    i += 1;
                } else if trimmed.is_empty() {
                    state = OpenBlock::List {
                        saw_blank: true,
                        content_indent,
                        fence_indent,
                        in_fence: None,
                        in_math: false,
                    };
                    i += 1;
                } else if saw_blank
                    && leading_indent_cols(line) < 2
                    && parse_list_marker(line).is_none()
                {
                    safe_end = line_start;
                    state = OpenBlock::None;
                } else if leading_indent_cols(line) >= content_indent {
                    let stripped = strip_indent_cols(line, content_indent);
                    let mut next_fence_indent = content_indent;
                    let mut rem = stripped;
                    while let Some(nested) = parse_list_marker(rem.as_ref()) {
                        next_fence_indent += nested.content_indent;
                        rem = Cow::Owned(nested.rest.into_owned());
                    }
                    let next_fence =
                        parse_code_fence_open(rem.as_ref()).map(|(_, ch, len, _)| (ch, len));
                    let next_math = next_fence.is_none()
                        && matches!(
                            parse_math_block_open(rem.as_ref()),
                            Some(MathBlockOpen::MultiLine { .. })
                        );
                    state = OpenBlock::List {
                        saw_blank: false,
                        content_indent,
                        fence_indent: next_fence_indent,
                        in_fence: next_fence,
                        in_math: next_math,
                    };
                    i += 1;
                } else if let Some(marker) = parse_list_marker(line) {
                    let next_fence = parse_code_fence_open(marker.rest.as_ref())
                        .map(|(_, ch, len, _)| (ch, len));
                    let next_math = next_fence.is_none()
                        && matches!(
                            parse_math_block_open(marker.rest.as_ref()),
                            Some(MathBlockOpen::MultiLine { .. })
                        );
                    state = OpenBlock::List {
                        saw_blank: false,
                        content_indent: marker.content_indent,
                        fence_indent: marker.content_indent,
                        in_fence: next_fence,
                        in_math: next_math,
                    };
                    i += 1;
                } else {
                    state = OpenBlock::List {
                        saw_blank: false,
                        content_indent,
                        fence_indent,
                        in_fence: None,
                        in_math: false,
                    };
                    i += 1;
                }
            }
            OpenBlock::Blockquote => {
                if trimmed.is_empty() {
                    safe_end = line_end;
                    state = OpenBlock::None;
                    i += 1;
                } else if strip_blockquote_prefix(line).is_some() {
                    i += 1;
                } else if parse_code_fence_open(line).is_some()
                    || parse_math_block_open(line).is_some()
                    || parse_directive_open(trimmed, 3).is_some()
                    || parse_atx_heading(line).is_some()
                    || is_thematic_break(line)
                    || parse_list_marker(line).is_some()
                {
                    safe_end = line_start;
                    state = OpenBlock::None;
                } else {
                    i += 1;
                }
            }
            OpenBlock::Table => {
                if trimmed.is_empty() {
                    safe_end = line_end;
                    state = OpenBlock::None;
                    i += 1;
                } else if looks_like_table_row(line) {
                    i += 1;
                } else {
                    safe_end = line_start;
                    state = OpenBlock::None;
                }
            }
            OpenBlock::Paragraph => {
                if trimmed.is_empty() || parse_setext_underline(line).is_some() {
                    safe_end = line_end;
                    state = OpenBlock::None;
                    i += 1;
                } else if parse_code_fence_open(line).is_some()
                    || parse_math_block_open(line).is_some()
                    || parse_directive_open(trimmed, 3).is_some()
                    || parse_atx_heading(line).is_some()
                    || is_thematic_break(line)
                    || strip_blockquote_prefix(line).is_some()
                    || parse_list_marker(line).is_some()
                {
                    safe_end = line_start;
                    state = OpenBlock::None;
                } else {
                    i += 1;
                }
            }
            OpenBlock::None => {
                if trimmed.is_empty() {
                    safe_end = line_end;
                    i += 1;
                } else if leading_indent_cols(line) >= 4 {
                    state = OpenBlock::IndentedCode;
                    i += 1;
                } else if let Some((_, fence_ch, fence_len, _)) = parse_code_fence_open(line) {
                    state = OpenBlock::FencedCode {
                        ch: fence_ch,
                        len: fence_len,
                    };
                    i += 1;
                } else if let Some(math_open) = parse_math_block_open(line) {
                    match math_open {
                        MathBlockOpen::SingleLine(_) => {
                            safe_end = line_end;
                        }
                        MathBlockOpen::MultiLine { .. } => {
                            state = OpenBlock::Math;
                        }
                    }
                    i += 1;
                } else if let Some(header) = parse_directive_open(trimmed, 3) {
                    state = OpenBlock::Directive {
                        min_colons: header.colons,
                        depth: 1,
                        in_fence: None,
                        in_math: false,
                    };
                    i += 1;
                } else if parse_atx_heading(line).is_some() || is_thematic_break(line) {
                    safe_end = line_end;
                    i += 1;
                } else if strip_blockquote_prefix(line).is_some() {
                    state = OpenBlock::Blockquote;
                    i += 1;
                } else if starts_with_component_tag(trimmed) {
                    if trimmed.ends_with("/>") {
                        safe_end = line_end;
                    } else {
                        state = OpenBlock::Component;
                    }
                    i += 1;
                } else if let Some(marker) = parse_list_marker(line) {
                    let in_fence = parse_code_fence_open(marker.rest.as_ref())
                        .map(|(_, ch, len, _)| (ch, len));
                    let in_math = in_fence.is_none()
                        && matches!(
                            parse_math_block_open(marker.rest.as_ref()),
                            Some(MathBlockOpen::MultiLine { .. })
                        );
                    state = OpenBlock::List {
                        saw_blank: false,
                        content_indent: marker.content_indent,
                        fence_indent: marker.content_indent,
                        in_fence,
                        in_math,
                    };
                    i += 1;
                } else if line_spans
                    .get(i + 1)
                    .is_some_and(|(_, _, next)| is_table_header_and_sep(line, next).is_some())
                {
                    state = OpenBlock::Table;
                    i += 2;
                } else {
                    let rem_lines: Vec<&str> = line_spans[i..].iter().map(|(_, _, t)| *t).collect();
                    if let Some((_, _, consumed)) = parse_link_ref_def(&rem_lines, 0) {
                        let end_idx = i + consumed;
                        safe_end = line_spans[end_idx - 1].1;
                        i = end_idx;
                    } else {
                        state = OpenBlock::Paragraph;
                        i += 1;
                    }
                }
            }
        }
    }

    safe_end
}
