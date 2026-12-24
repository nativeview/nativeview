//! Line-prefix parsing (indent, blockquotes, list / task markers, ATX headings), fenced-code
//! state, and the generic selection-preserving line rewriter behind block formatting and
//! [`apply_indent`].

use nativeview_text_input::TextSelection;

use super::highlight::parse_fence_line;
use nativeview_ui::text_editing::{TextSnapshot, selected_range};

/// List marker parsed from the start of a Markdown line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ListMarker {
    /// No list marker.
    None,
    /// Unordered `-` / `*` / `+` item.
    Bullet(u8),
    /// Ordered `N.` / `N)` item.
    Ordered { num: u32, delim: u8 },
    /// GFM task item `- [ ]` / `- [x]`.
    Task { bullet: u8, checked: bool },
}

/// Byte offsets (relative to the line start) of every Markdown block prefix on one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LinePrefix {
    /// End of leading whitespace before any blockquote marker.
    pub indent: usize,
    /// Number of `>` blockquote markers.
    pub quote_depth: u8,
    /// End of the first `>` marker (and its optional following space).
    pub first_quote_end: usize,
    /// Start of the list marker (after quotes and list indentation).
    pub marker_start: usize,
    /// Parsed list marker.
    pub marker: ListMarker,
    /// End of the list marker including its trailing space (== `marker_start` without one).
    pub marker_end: usize,
    /// ATX heading level (`0` when not a heading).
    pub heading: u8,
    /// Start of the line's inline content.
    pub content_start: usize,
}

#[inline]
fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    i
}

/// Parses the block prefix of a single line (without its line terminator).
pub(crate) fn parse_line_prefix(line: &str) -> LinePrefix {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let indent = skip_ws(bytes, 0);
    let mut i = indent;
    let mut quote_depth = 0u8;
    let mut first_quote_end = indent;
    loop {
        let j = if quote_depth == 0 {
            i
        } else {
            skip_ws(bytes, i)
        };
        if j >= len || bytes[j] != b'>' {
            break;
        }
        i = j + 1;
        if i < len && bytes[i] == b' ' {
            i += 1;
        }
        quote_depth = quote_depth.saturating_add(1);
        if quote_depth == 1 {
            first_quote_end = i;
        }
    }
    let marker_start = skip_ws(bytes, i);
    let (marker, marker_end) = parse_list_marker(bytes, marker_start);
    let mut heading = 0u8;
    let mut content_start = marker_end;
    let hashes = bytes[marker_end..]
        .iter()
        .take_while(|&&b| b == b'#')
        .count();
    if (1..=6).contains(&hashes) {
        let after = marker_end + hashes;
        if after == len || bytes[after] == b' ' {
            heading = hashes as u8;
            content_start = (after + 1).min(len);
        }
    }
    LinePrefix {
        indent,
        quote_depth,
        first_quote_end,
        marker_start,
        marker,
        marker_end,
        heading,
        content_start,
    }
}

fn parse_list_marker(bytes: &[u8], at: usize) -> (ListMarker, usize) {
    let len = bytes.len();
    if at + 1 < len && matches!(bytes[at], b'-' | b'*' | b'+') && bytes[at + 1] == b' ' {
        let k = at + 2;
        if k + 3 <= len
            && bytes[k] == b'['
            && matches!(bytes[k + 1], b' ' | b'x' | b'X')
            && bytes[k + 2] == b']'
            && (k + 3 == len || bytes[k + 3] == b' ')
        {
            let marker = ListMarker::Task {
                bullet: bytes[at],
                checked: bytes[k + 1] != b' ',
            };
            return (marker, (k + 4).min(len));
        }
        return (ListMarker::Bullet(bytes[at]), k);
    }
    let digits = bytes[at..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if (1..=9).contains(&digits) {
        let d = at + digits;
        if d + 1 < len && matches!(bytes[d], b'.' | b')') && bytes[d + 1] == b' ' {
            let num = bytes[at..d]
                .iter()
                .fold(0u32, |n, &b| n * 10 + u32::from(b - b'0'));
            let marker = ListMarker::Ordered {
                num,
                delim: bytes[d],
            };
            return (marker, d + 2);
        }
    }
    (ListMarker::None, at)
}

/// Returns `true` when the line starting at `ls` is a fence line or lies inside a fenced code
/// block. Scans line starts from the beginning of `text` with zero allocations.
pub(crate) fn in_code_fence(text: &str, ls: usize) -> bool {
    let mut open: Option<(u8, usize)> = None;
    let mut pos = 0usize;
    loop {
        let le = line_end(text, pos);
        let fence = parse_fence_line(&text[pos..le]);
        if pos >= ls {
            return open.is_some() || fence.is_some();
        }
        match (open, fence) {
            (Some((ch, n)), Some((c2, n2, rest)))
                if c2 == ch && n2 >= n && rest.trim().is_empty() =>
            {
                open = None;
            }
            (None, Some((ch, n, _))) => open = Some((ch, n)),
            _ => {}
        }
        match text.as_bytes()[le..].iter().position(|&b| b == b'\n') {
            Some(nl) => pos = le + nl + 1,
            None => return false,
        }
    }
}

/// Byte range `(first_line_start, last_line_end)` of all lines touched by `s..e`.
///
/// A non-empty selection ending exactly at a line start does not include that line.
pub(crate) fn selected_lines(text: &str, s: usize, e: usize) -> (usize, usize) {
    let last = if e > s && text.as_bytes()[e - 1] == b'\n' {
        e - 1
    } else {
        e
    };
    (line_start(text, s), line_end(text, last.max(s)))
}

/// Iterates `(line_start, line)` for every line in `ls..le` (lines exclude `\r\n` / `\n`).
pub(crate) fn lines_in(text: &str, ls: usize, le: usize) -> impl Iterator<Item = (usize, &str)> {
    let mut pos = Some(ls);
    std::iter::from_fn(move || {
        let start = pos?;
        let end = line_end(text, start).min(le);
        pos = text.as_bytes()[end..le.max(end)]
            .iter()
            .position(|&b| b == b'\n')
            .map(|nl| end + nl + 1);
        Some((start, &text[start..end]))
    })
}

/// Returns `true` when `line` holds only whitespace.
#[inline]
pub(crate) fn is_blank(line: &str) -> bool {
    line.bytes().all(|b| b.is_ascii_whitespace())
}

/// Rewrites at most one byte range per selected line while mapping the selection's anchor and
/// focus through every edit.
///
/// `edit(index, line, insert)` receives each line (blank lines skipped inside a multi-line
/// selection, so a caret on a blank line or an empty document is still edited), writes
/// the replacement into `insert`, and returns the replaced range relative to the line start, or
/// `None` to leave the line untouched.
pub(crate) fn rewrite_lines(
    text: &str,
    selection: TextSelection,
    mut edit: impl FnMut(usize, &str, &mut String) -> Option<(usize, usize)>,
) -> TextSnapshot {
    let clamped = selection.clamp(text);
    let (s, e) = selected_range(text, clamped);
    let (ls, le) = selected_lines(text, s, e);
    let skip_blank = text.as_bytes()[ls..le].contains(&b'\n');
    let (anchor, focus) = (clamped.anchor as usize, clamped.focus as usize);
    let (mut new_anchor, mut new_focus) = (anchor, focus);
    let mut out = String::with_capacity(text.len() + 16);
    let mut copied = 0usize;
    let mut insert = String::new();
    let mut index = 0usize;
    for (start, line) in lines_in(text, ls, le) {
        if skip_blank && is_blank(line) {
            continue;
        }
        insert.clear();
        let replaced = edit(index, line, &mut insert);
        index += 1;
        let Some((a, b)) = replaced else {
            continue;
        };
        let (abs_a, abs_b) = (start + a, start + b);
        out.push_str(&text[copied..abs_a]);
        let new_a = out.len();
        out.push_str(&insert);
        copied = abs_b;
        let ins = insert.len();
        for (old, mapped) in [(anchor, &mut new_anchor), (focus, &mut new_focus)] {
            if old >= abs_b {
                *mapped = *mapped + ins - (abs_b - abs_a);
            } else if old >= abs_a {
                *mapped = new_a + (old - abs_a).min(ins);
            }
        }
    }
    out.push_str(&text[copied..]);
    TextSnapshot::new(out, span(new_anchor, new_focus))
}

/// Indents (two spaces) or outdents (up to two leading spaces or one tab) every line spanned by
/// `selection` (the caret line when collapsed), preserving the selection relative to the text.
///
/// Blank lines inside a multi-line selection are left untouched.
#[must_use]
pub fn apply_indent(text: &str, selection: TextSelection, outdent: bool) -> TextSnapshot {
    rewrite_lines(text, selection, |_, line, insert| {
        if !outdent {
            insert.push_str("  ");
            return Some((0, 0));
        }
        let bytes = line.as_bytes();
        let n = if bytes.first() == Some(&b'\t') {
            1
        } else {
            bytes.iter().take(2).take_while(|&&b| b == b' ').count()
        };
        (n > 0).then_some((0, n))
    })
}

/// Returns `(open_fence_line_start, close_fence_line_start)` of the fenced code block that
/// contains the line starting at `ls` (`None` close when the block runs to the end of `text`).
pub(crate) fn fenced_block_at(text: &str, ls: usize) -> Option<(usize, Option<usize>)> {
    let mut open: Option<(u8, usize, usize)> = None;
    let mut pos = 0usize;
    loop {
        let le = line_end(text, pos);
        match (open, parse_fence_line(&text[pos..le])) {
            (Some((ch, n, start)), Some((c2, n2, rest)))
                if c2 == ch && n2 >= n && rest.trim().is_empty() =>
            {
                if start <= ls && ls <= pos {
                    return Some((start, Some(pos)));
                }
                open = None;
            }
            (None, Some((ch, n, _))) => open = Some((ch, n, pos)),
            _ => {}
        }
        if pos >= ls && open.is_none() {
            return None;
        }
        match text.as_bytes()[le..].iter().position(|&b| b == b'\n') {
            Some(nl) => pos = le + nl + 1,
            None => return open.map(|(_, _, start)| (start, None)),
        }
    }
}

/// Returns `text[..start] + insert + text[end..]` with a single allocation.
pub(super) fn splice(text: &str, start: usize, end: usize, insert: &str) -> String {
    let mut out = String::with_capacity(text.len() - (end - start) + insert.len());
    out.push_str(&text[..start]);
    out.push_str(insert);
    out.push_str(&text[end..]);
    out
}

/// Byte offset of the start of the line containing `pos`.
#[inline]
pub(super) fn line_start(text: &str, pos: usize) -> usize {
    text.as_bytes()[..pos]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1)
}

/// Byte offset of the end of the line containing `pos` (excluding `\n` and a trailing `\r`).
#[inline]
pub(super) fn line_end(text: &str, pos: usize) -> usize {
    let bytes = text.as_bytes();
    let nl = bytes[pos..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(text.len(), |i| pos + i);
    if nl > pos && bytes[nl - 1] == b'\r' {
        nl - 1
    } else {
        nl
    }
}

/// Selection between two byte offsets.
pub(super) fn span(anchor: usize, focus: usize) -> TextSelection {
    let offset = |at: usize| u32::try_from(at).unwrap_or(u32::MAX);
    TextSelection::new(offset(anchor), offset(focus))
}
