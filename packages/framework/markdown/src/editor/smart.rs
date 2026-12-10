//! Smart `Enter` list / task / blockquote continuation ([`apply_smart_enter`]) and detection of
//! single native text insertions ([`locate_insertion`]) used by [`super::MarkdownInput`] to turn
//! host-inserted `\n` / `\t` into smart edits on every platform (hardware keyboards, soft
//! keyboards, and IMEs that never emit key events alike).

use std::fmt::Write as _;

use nativeview_text_input::TextSelection;

use super::edit::{MarkdownEdit, line_end, line_start, sel_range};
use super::lines::{ListMarker, in_code_fence, parse_line_prefix};

/// Computes the edit for pressing `Enter` with `selection` in `text`, or `None` when a plain
/// newline is correct.
///
/// - Non-empty bullet / ordered / task / blockquote line: continues the prefix on the new line
///   (ordered numbers increment, task boxes reset to `[ ]`, indentation and `>` nesting kept).
/// - Empty list / task / blockquote item (`- `, `  3. `, `- [ ] `, `> `): clears that prefix,
///   exiting the list or quote.
/// - Inside a fenced code block: keeps the line's leading indentation.
///
/// Line endings follow the caret line (`\r\n` lines continue with `\r\n`; a final unterminated
/// line follows the line before it).
#[must_use]
pub fn apply_smart_enter(text: &str, selection: TextSelection) -> Option<MarkdownEdit> {
    let (s, e) = sel_range(text, selection);
    let ls = line_start(text, s);
    let le = line_end(text, s);
    if e > le {
        return None;
    }
    // The last line has no terminator of its own: follow the preceding line's.
    let bytes = text.as_bytes();
    let crlf = match bytes.get(le) {
        Some(&b) => b == b'\r',
        None => ls >= 2 && bytes[ls - 2] == b'\r',
    };
    let newline = if crlf { "\r\n" } else { "\n" };
    let line = &text[ls..le];
    if in_code_fence(text, ls) {
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        let indent = indent.min(s - ls);
        if indent == 0 {
            return None;
        }
        let mut insert = String::with_capacity(newline.len() + indent);
        insert.push_str(newline);
        insert.push_str(&line[..indent]);
        return Some(replace(text, s, e, &insert));
    }
    let p = parse_line_prefix(line);
    let has_marker = p.marker != ListMarker::None;
    if !has_marker && p.quote_depth == 0 {
        return None;
    }
    let content_start = ls + p.marker_end;
    if s < content_start {
        return None;
    }
    let rest_empty = text[content_start..s].trim().is_empty() && text[e..le].trim().is_empty();
    if rest_empty {
        // Exit: an empty list item inside a quote keeps the quote; otherwise the line clears.
        let cut = if has_marker && p.quote_depth > 0 {
            ls + p.marker_start
        } else {
            ls
        };
        let mut out = String::with_capacity(text.len());
        out.push_str(&text[..cut]);
        out.push_str(&text[le..]);
        return Some(MarkdownEdit::caret(out, cut));
    }
    let mut insert = String::with_capacity(newline.len() + p.marker_end + 4);
    insert.push_str(newline);
    insert.push_str(&line[..p.marker_start]);
    match p.marker {
        ListMarker::None => {}
        ListMarker::Bullet(b) => {
            insert.push(char::from(b));
            insert.push(' ');
        }
        ListMarker::Task { bullet, .. } => {
            insert.push(char::from(bullet));
            insert.push_str(" [ ] ");
        }
        ListMarker::Ordered { num, delim } => {
            let _ = write!(insert, "{}{} ", num.saturating_add(1), char::from(delim));
        }
    }
    Some(replace(text, s, e, &insert))
}

fn replace(text: &str, s: usize, e: usize, insert: &str) -> MarkdownEdit {
    let mut out = String::with_capacity(text.len() + insert.len());
    out.push_str(&text[..s]);
    out.push_str(insert);
    let caret = out.len();
    out.push_str(&text[e..]);
    MarkdownEdit::caret(out, caret)
}

/// Detects whether `next` equals `prev` with one range `s..e` replaced by exactly `inserted`,
/// returning `(s, e)` in `prev`.
///
/// `caret_hints` are candidate post-insertion caret offsets in `next` (the host-reported caret,
/// and the pre-edit selection start + `inserted.len()`); they disambiguate repeated characters
/// (`"a\n|\n"`). Falls back to a common prefix / suffix diff. Zero allocations.
#[must_use]
pub fn locate_insertion(
    prev: &str,
    next: &str,
    inserted: &str,
    caret_hints: [usize; 2],
) -> Option<(usize, usize)> {
    let n = inserted.len();
    if next.len() < n || next.len() > prev.len() + n {
        return None;
    }
    let removed = prev.len() + n - next.len();
    let check = |c: usize| -> Option<(usize, usize)> {
        let s = c.checked_sub(n)?;
        (c <= next.len()
            && s + removed <= prev.len()
            && next.as_bytes()[s..c] == *inserted.as_bytes()
            && prev.as_bytes()[..s] == next.as_bytes()[..s]
            && prev.as_bytes()[s + removed..] == next.as_bytes()[c..])
            .then_some((s, s + removed))
    };
    if let Some(found) = caret_hints.into_iter().find_map(check) {
        return Some(found);
    }
    let prefix = prev
        .bytes()
        .zip(next.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    check(prefix + n)
}
