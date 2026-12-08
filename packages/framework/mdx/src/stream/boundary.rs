//! Safe commit-boundary scanner and zero-alloc speculative inline delimiter closer for
//! [`super::StreamingMarkdownParser`].

use std::borrow::Cow;

use crate::directive::{is_directive_close, parse_directive_open};
use crate::parser::{
    MathBlockOpen, is_math_block_close, is_table_header_and_sep, is_thematic_break,
    leading_indent_cols, looks_like_table_row, parse_atx_heading, parse_code_fence_open,
    parse_link_ref_def, parse_list_marker, parse_math_block_open, parse_setext_underline,
    strip_blockquote_prefix,
};
use crate::tag::starts_with_component_tag;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenBlock {
    None,
    FencedCode { ch: u8, len: usize },
    Math,
    Directive { min_colons: usize, depth: usize },
    Component,
    IndentedCode,
    List { saw_blank: bool },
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
            OpenBlock::Directive { min_colons, depth } => {
                if parse_directive_open(trimmed, min_colons).is_some() {
                    state = OpenBlock::Directive {
                        min_colons,
                        depth: depth + 1,
                    };
                } else if is_directive_close(trimmed, min_colons) {
                    if depth <= 1 {
                        safe_end = line_end;
                        state = OpenBlock::None;
                    } else {
                        state = OpenBlock::Directive {
                            min_colons,
                            depth: depth - 1,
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
            OpenBlock::List { saw_blank } => {
                if trimmed.is_empty() {
                    state = OpenBlock::List { saw_blank: true };
                    i += 1;
                } else if saw_blank
                    && leading_indent_cols(line) < 2
                    && parse_list_marker(line).is_none()
                {
                    safe_end = line_start;
                    state = OpenBlock::None;
                } else {
                    state = OpenBlock::List { saw_blank: false };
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
                } else if parse_list_marker(line).is_some() {
                    state = OpenBlock::List { saw_blank: false };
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

/// Speculatively closes unclosed inline code/math/emphasis/strikethrough delimiters on the trailing
/// non-code line of an active streaming tail so UI renders cleanly without raw delimiter flicker.
/// Returns `Cow::Borrowed(tail)` with zero heap allocation whenever delimiters are already balanced
/// or the tail is inside an open code fence or display math block.
pub(super) fn close_unclosed_inline_preview(tail: &str) -> Cow<'_, str> {
    let mut in_fence: Option<(u8, usize)> = None;
    let mut in_math_block = false;
    for line in tail.lines() {
        if in_math_block {
            if is_math_block_close(line) {
                in_math_block = false;
            }
        } else if let Some((ch, len)) = in_fence {
            if leading_indent_cols(line) < 4 {
                let t = line.trim();
                let run = t.bytes().take_while(|&b| b == ch).count();
                if run >= len && t[run..].trim().is_empty() {
                    in_fence = None;
                }
            }
        } else if let Some((_, ch, len, _)) = parse_code_fence_open(line) {
            in_fence = Some((ch, len));
        } else if matches!(
            parse_math_block_open(line),
            Some(MathBlockOpen::MultiLine { .. })
        ) {
            in_math_block = true;
        }
    }
    if in_fence.is_some() || in_math_block {
        return Cow::Borrowed(tail);
    }

    let bytes = tail.as_bytes();
    let mut code_ticks: usize = 0;
    let mut math_open: Option<(u8, usize)> = None;
    let mut bold_star = false;
    let mut italic_star = false;
    let mut strike_tilde = false;
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if code_ticks > 0 {
            if b == b'`' {
                let mut run = 0usize;
                while i + run < bytes.len() && bytes[i + run] == b'`' {
                    run += 1;
                }
                if run == code_ticks {
                    code_ticks = 0;
                }
                i += run;
                continue;
            }
            i += 1;
            continue;
        }

        if let Some((dollars, body_start)) = math_open {
            if b == b'\\' {
                let bs = bytes[i..].iter().take_while(|&&c| c == b'\\').count();
                if bs % 2 == 1 && bytes.get(i + bs) == Some(&b'$') {
                    i += bs + 1;
                } else {
                    i += bs;
                }
                continue;
            }
            if dollars == 1 && b == b'$' {
                let valid_close = i > body_start
                    && !bytes[i - 1].is_ascii_whitespace()
                    && !bytes.get(i + 1).is_some_and(u8::is_ascii_digit);
                math_open = None;
                if valid_close {
                    i += 1;
                }
                continue;
            }
            if dollars == 2 && b == b'$' && bytes.get(i + 1) == Some(&b'$') {
                math_open = None;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }

        if b == b'\\' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_punctuation() {
            i += 2;
            continue;
        }

        if b == b'`' {
            let mut run = 0usize;
            while i + run < bytes.len() && bytes[i + run] == b'`' {
                run += 1;
            }
            code_ticks = run;
            i += run;
            continue;
        }

        if b == b'$' {
            let run = bytes[i..].iter().take_while(|&&c| c == b'$').count();
            if run == 1 {
                if i + 1 < bytes.len() && !bytes[i + 1].is_ascii_whitespace() {
                    math_open = Some((1, i + 1));
                }
                i += 1;
                continue;
            }
            if run == 2 {
                math_open = Some((2, i + 2));
                i += 2;
                continue;
            }
            i += run;
            continue;
        }

        if b == b'*' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                bold_star = !bold_star;
                i += 2;
                continue;
            }
            let at_line_start = i == 0 || bytes[i - 1] == b'\n';
            let followed_by_space = i + 1 < bytes.len() && bytes[i + 1] == b' ';
            if !(at_line_start && followed_by_space) {
                italic_star = !italic_star;
            }
            i += 1;
            continue;
        }

        if b == b'~' && i + 1 < bytes.len() && bytes[i + 1] == b'~' {
            strike_tilde = !strike_tilde;
            i += 2;
            continue;
        }

        i += 1;
    }

    let close_math_dollars: u8 = match math_open {
        Some((1, start)) => {
            let body = tail[start..].trim_end();
            let trailing_bs = body.bytes().rev().take_while(|&c| c == b'\\').count();
            let looks_like_currency = body
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_digit)
                && body
                    .bytes()
                    .all(|c| c.is_ascii_digit() || matches!(c, b'.' | b','));
            if !body.is_empty() && !looks_like_currency && trailing_bs % 2 == 0 {
                1
            } else {
                0
            }
        }
        Some((2, start)) => {
            let body = tail[start..].trim_end();
            let trailing_bs = body.bytes().rev().take_while(|&c| c == b'\\').count();
            if !body.is_empty() && trailing_bs % 2 == 0 {
                2
            } else {
                0
            }
        }
        _ => 0,
    };

    if code_ticks == 0 && close_math_dollars == 0 && !bold_star && !italic_star && !strike_tilde {
        return Cow::Borrowed(tail);
    }

    let mut out = String::with_capacity(tail.len() + code_ticks + usize::from(close_math_dollars) + 6);
    if close_math_dollars > 0 {
        out.push_str(tail.trim_end());
    } else {
        out.push_str(tail);
    }
    for _ in 0..code_ticks {
        out.push('`');
    }
    for _ in 0..close_math_dollars {
        out.push('$');
    }
    if italic_star {
        out.push('*');
    }
    if bold_star {
        out.push_str("**");
    }
    if strike_tilde {
        out.push_str("~~");
    }
    Cow::Owned(out)
}
