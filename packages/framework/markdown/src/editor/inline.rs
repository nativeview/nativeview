//! Inline toggles (`**bold**`, `*italic*`, `~~strike~~`, `` `code` ``), links, fenced code
//! blocks, and `@mention` prefixing — all UTF-8 char-boundary safe.

use super::edit::{MarkdownEdit, line_end, line_start, splice};
use super::formats::{InlineKind, InlineSpan, enclosing_span};
use super::lines::{fenced_block_at, in_code_fence};

fn marker(kind: InlineKind) -> &'static str {
    match kind {
        InlineKind::Bold => "**",
        InlineKind::Italic => "*",
        InlineKind::Strike => "~~",
        InlineKind::Code | InlineKind::Link => "`",
    }
}

/// Removes `span`'s delimiters and maps `s..e` into the unwrapped text.
fn unwrap_span(text: &str, sp: InlineSpan, s: usize, e: usize) -> MarkdownEdit {
    let open = sp.inner_start - sp.open_start;
    let close = sp.close_end - sp.inner_end;
    let map = |p: usize| {
        if p <= sp.open_start {
            p
        } else if p <= sp.inner_start {
            sp.open_start
        } else if p <= sp.inner_end {
            p - open
        } else if p <= sp.close_end {
            sp.inner_end - open
        } else {
            p - open - close
        }
    };
    let mut out = String::with_capacity(text.len() - open - close);
    out.push_str(&text[..sp.open_start]);
    out.push_str(&text[sp.inner_start..sp.inner_end]);
    out.push_str(&text[sp.close_end..]);
    MarkdownEdit::range(out, map(s), map(e))
}

/// Toggles an inline `kind` at `s..e`: unwraps the enclosing span when present, otherwise wraps
/// the whitespace-trimmed selection (or inserts a selected `placeholder` at a caret).
pub(crate) fn toggle_inline(
    text: &str,
    s: usize,
    e: usize,
    kind: InlineKind,
    placeholder: &str,
) -> MarkdownEdit {
    if let Some(sp) = enclosing_span(text, s, e, kind) {
        return unwrap_span(text, sp, s, e);
    }
    let m = marker(kind);
    let selected = &text[s..e];
    let trimmed = selected.trim();
    if trimmed.is_empty() {
        let body = if s == e { placeholder } else { selected };
        let mut out = String::with_capacity(text.len() + 2 * m.len() + body.len());
        out.push_str(&text[..s]);
        out.push_str(m);
        out.push_str(body);
        out.push_str(m);
        out.push_str(&text[e..]);
        return MarkdownEdit::range(out, s + m.len(), s + m.len() + body.len());
    }
    let ts = s + (selected.len() - selected.trim_start().len());
    let te = ts + trimmed.len();
    let mut out = String::with_capacity(text.len() + 2 * m.len());
    out.push_str(&text[..ts]);
    out.push_str(m);
    out.push_str(trimmed);
    out.push_str(m);
    out.push_str(&text[te..]);
    MarkdownEdit::range(out, ts + m.len(), te + m.len())
}

/// Unwraps the enclosing link to its label, wraps a selected URL as `[link](url)` (selecting
/// `link`), or wraps selected text / inserts `[link](https://)` (selecting the URL).
pub(crate) fn apply_link(text: &str, s: usize, e: usize) -> MarkdownEdit {
    if let Some(sp) = enclosing_span(text, s, e, InlineKind::Link) {
        return unwrap_span(text, sp, s, e);
    }
    let selected = &text[s..e];
    let mut out = String::with_capacity(text.len() + 24);
    out.push_str(&text[..s]);
    out.push('[');
    if selected.starts_with("https://") || selected.starts_with("http://") {
        let label_start = out.len();
        out.push_str("link](");
        out.push_str(selected);
        out.push(')');
        out.push_str(&text[e..]);
        return MarkdownEdit::range(out, label_start, label_start + 4);
    }
    out.push_str(if selected.is_empty() {
        "link"
    } else {
        selected
    });
    out.push_str("](");
    let url_start = out.len();
    out.push_str("https://");
    let url_end = out.len();
    out.push(')');
    out.push_str(&text[e..]);
    MarkdownEdit::range(out, url_start, url_end)
}

/// Removes the fences around the caret's fenced code block, or wraps the selection (or a
/// `code` placeholder) in a new ```` ``` ```` block on its own lines.
pub(crate) fn apply_code_block(text: &str, s: usize, e: usize) -> MarkdownEdit {
    let ls = line_start(text, s);
    if in_code_fence(text, ls)
        && let Some((open, close)) = fenced_block_at(text, ls)
    {
        return remove_fences(text, open, close, s, e);
    }
    let body = if s == e { "code" } else { &text[s..e] };
    let mut out = String::with_capacity(text.len() + body.len() + 10);
    out.push_str(&text[..s]);
    if s > 0 && !text[..s].ends_with('\n') {
        out.push('\n');
    }
    out.push_str("```\n");
    let body_start = out.len();
    out.push_str(body);
    let body_end = out.len();
    if !body.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("```");
    if e < text.len() && !text[e..].starts_with('\n') {
        out.push('\n');
    }
    out.push_str(&text[e..]);
    MarkdownEdit::range(out, body_start, body_end)
}

/// Deletes the opening fence line at `open` and the closing fence line at `close` (if any).
fn remove_fences(
    text: &str,
    open: usize,
    close: Option<usize>,
    s: usize,
    e: usize,
) -> MarkdownEdit {
    let open_end = text[open..].find('\n').map_or(text.len(), |i| open + i + 1);
    // The closing fence line goes together with the newline that precedes it.
    let close_range = close.map(|c| (c.saturating_sub(1).max(open_end), line_end(text, c)));
    let removed_open = open_end - open;
    let map = |p: usize| {
        let p = if p <= open {
            p
        } else if p < open_end {
            open
        } else {
            p - removed_open
        };
        match close_range {
            Some((a, b)) => {
                let (a, b2) = (a - removed_open, b - removed_open);
                if p <= a {
                    p
                } else if p < b2 {
                    a
                } else {
                    p - (b2 - a)
                }
            }
            None => p,
        }
    };
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..open]);
    match close_range {
        Some((a, b)) => {
            out.push_str(&text[open_end..a]);
            out.push_str(&text[b..]);
        }
        None => out.push_str(&text[open_end..]),
    }
    MarkdownEdit::range(out, map(s), map(e))
}

/// Prefixes the selection with `@` (a no-op when it already starts with `@`).
pub(crate) fn apply_mention(text: &str, s: usize, e: usize) -> MarkdownEdit {
    if text[s..e].starts_with('@') {
        return MarkdownEdit::range(text.to_owned(), s, e);
    }
    MarkdownEdit::range(splice(text, s, s, "@"), s + 1, e + 1)
}
