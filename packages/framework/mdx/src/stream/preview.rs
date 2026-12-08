//! Zero-alloc speculative inline delimiter closer for [`super::StreamingMarkdownParser`].

use std::borrow::Cow;

use crate::inline::{ScanLimits, parse_inline_math_with_limits};
use crate::parser::{
    MathBlockOpen, is_math_block_close, leading_indent_cols, parse_code_fence_open,
    parse_list_marker, parse_math_block_open, strip_blockquote_prefix, strip_indent_cols,
};

/// Speculatively closes unclosed inline code/math/emphasis/strikethrough delimiters on the trailing
/// non-code line of an active streaming tail so UI renders cleanly without raw delimiter flicker.
/// Returns `Cow::Borrowed(tail)` with zero heap allocation whenever delimiters are already balanced
/// or the tail is inside an open code fence, indented code block, or display math block.
pub(super) fn close_unclosed_inline_preview(tail: &str) -> Cow<'_, str> {
    if tail_ends_in_open_code_or_math_block(tail) {
        return Cow::Borrowed(tail);
    }

    let bytes = tail.as_bytes();
    let mut limits = ScanLimits::default();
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
            if let Some((_, span)) = parse_inline_math_with_limits(&tail[i..], &mut limits) {
                i += span;
                continue;
            }
            let run = bytes[i..].iter().take_while(|&&c| c == b'$').count();
            if run == 1 {
                if i + 1 < bytes.len()
                    && !bytes[i + 1].is_ascii_whitespace()
                    && !looks_like_currency_prefix(&tail[i + 1..])
                {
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
            if !body.is_empty() && !looks_like_currency_prefix(body) && trailing_bs % 2 == 0 {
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

    let mut out =
        String::with_capacity(tail.len() + code_ticks + usize::from(close_math_dollars) + 6);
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

/// Detects whether `tail` currently ends inside an open fenced code block, indented code block, or
/// multi-line `$$` display math block — stripping blockquote prefixes, list markers, and nested
/// list indentations so container math blocks never get stray speculative `$$` appended.
fn tail_ends_in_open_code_or_math_block(tail: &str) -> bool {
    let mut in_fence: Option<(u8, usize)> = None;
    let mut in_math_block = false;
    let mut in_indented_code = false;
    let mut in_paragraph = false;
    let mut list_indents: Vec<usize> = Vec::new();

    for raw in tail.lines() {
        let mut cur: Cow<'_, str> = Cow::Borrowed(raw);
        while let Some(stripped) = strip_blockquote_prefix(cur.as_ref()) {
            cur = Cow::Owned(stripped.into_owned());
        }

        if !cur.trim().is_empty() && in_fence.is_none() && !in_math_block {
            let ind = leading_indent_cols(cur.as_ref());
            while list_indents.last().is_some_and(|&ci| ind < ci) {
                list_indents.pop();
            }
        }

        if let Some(&ci) = list_indents.last() {
            cur = Cow::Owned(strip_indent_cols(cur.as_ref(), ci).into_owned());
        }

        if in_math_block {
            if is_math_block_close(cur.as_ref()) {
                in_math_block = false;
            }
            continue;
        }
        if let Some((ch, len)) = in_fence {
            if leading_indent_cols(cur.as_ref()) < 4 {
                let t = cur.trim();
                let run = t.bytes().take_while(|&b| b == ch).count();
                if run >= len && t[run..].trim().is_empty() {
                    in_fence = None;
                }
            }
            continue;
        }

        if cur.trim().is_empty() {
            in_paragraph = false;
            continue;
        }

        let mut base_indent = list_indents.last().copied().unwrap_or(0);
        while let Some(marker) = parse_list_marker(cur.as_ref()) {
            base_indent += marker.content_indent;
            list_indents.push(base_indent);
            cur = Cow::Owned(marker.rest.into_owned());
            in_paragraph = false;
            in_indented_code = false;
        }

        if cur.trim().is_empty() {
            continue;
        }

        if !in_paragraph && leading_indent_cols(cur.as_ref()) >= 4 {
            in_indented_code = true;
            continue;
        }
        in_indented_code = false;

        if let Some((_, ch, len, _)) = parse_code_fence_open(cur.as_ref()) {
            in_fence = Some((ch, len));
            in_paragraph = false;
        } else if matches!(
            parse_math_block_open(cur.as_ref()),
            Some(MathBlockOpen::MultiLine { .. })
        ) {
            in_math_block = true;
            in_paragraph = false;
        } else {
            in_paragraph = true;
        }
    }

    in_fence.is_some() || in_math_block || in_indented_code
}

/// Returns `true` when `after_dollar` starts with a currency-like amount (`\d+([.,]\d+)*`)
/// followed by EOF, whitespace, punctuation, or prose/unit suffixes (e.g. `"5 today"`,
/// `"20/mo and **fast"`, `"1,200"`, `"5k"`), while preserving unclosed math like `"2x + 1"`,
/// `"10^2"`, `"5\\pi"`, and `"1/2"`.
fn looks_like_currency_prefix(after_dollar: &str) -> bool {
    let bytes = after_dollar.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_digit) {
        return false;
    }
    let mut p = 0usize;
    while p < bytes.len() && bytes[p].is_ascii_digit() {
        p += 1;
    }
    while p + 1 < bytes.len()
        && matches!(bytes[p], b'.' | b',')
        && bytes[p + 1].is_ascii_digit()
    {
        p += 1;
        while p < bytes.len() && bytes[p].is_ascii_digit() {
            p += 1;
        }
    }
    let Some(&next) = bytes.get(p) else {
        return true;
    };
    if next.is_ascii_whitespace()
        || matches!(
            next,
            b'.' | b',' | b';' | b':' | b'!' | b'?' | b')' | b']' | b'}' | b'"' | b'\''
        )
    {
        return true;
    }
    if next == b'/' {
        return bytes.get(p + 1).is_some_and(u8::is_ascii_alphabetic);
    }
    if next == b'+' {
        return bytes
            .get(p + 1)
            .is_none_or(|b| b.is_ascii_whitespace() || matches!(b, b'.' | b',' | b')'));
    }
    if next.is_ascii_alphabetic() {
        let alpha_len = bytes[p..]
            .iter()
            .take_while(|b| b.is_ascii_alphabetic())
            .count();
        if alpha_len >= 2 {
            return true;
        }
        return matches!(next, b'k' | b'K' | b'm' | b'M' | b'b' | b'B' | b't' | b'T')
            && bytes.get(p + 1).is_none_or(|b| {
                b.is_ascii_whitespace()
                    || matches!(
                        b,
                        b'.' | b',' | b';' | b':' | b'!' | b'?' | b')' | b']' | b'/' | b'-'
                    )
            });
    }
    false
}
