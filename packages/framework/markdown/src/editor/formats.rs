//! Zero-allocation active-format detection ([`active_markdown_formats`]) at the caret /
//! selection, backed by a bounded single-line inline span scanner shared with the inline
//! toggle operations.

use nativeview_text_input::TextSelection;

use super::actions::MarkdownFormatAction;
use super::edit::{line_end, line_start, sel_range};
use super::lines::{ListMarker, in_code_fence, parse_line_prefix};

/// Markdown formats active at the caret or selection, as reported by
/// [`active_markdown_formats`] and reflected on [`super::MarkdownInput`] toolbar buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct ActiveMarkdownFormats {
    /// Inside `**strong**` / `__strong__`.
    pub bold: bool,
    /// Inside `*emphasis*` / `_emphasis_`.
    pub italic: bool,
    /// Inside `~~strikethrough~~`.
    pub strikethrough: bool,
    /// Inside `` `inline code` ``.
    pub inline_code: bool,
    /// Inside `[label](url)` (label or destination).
    pub link: bool,
    /// ATX heading level of the caret line (`0` when not a heading).
    pub heading_level: u8,
    /// Caret line is a `-` / `*` / `+` bullet item (not a task item).
    pub bullet_list: bool,
    /// Caret line is an `N.` / `N)` ordered item.
    pub ordered_list: bool,
    /// Caret line is a `- [ ]` / `- [x]` task item.
    pub task_list: bool,
    /// Caret line is inside a `>` blockquote.
    pub blockquote: bool,
    /// Caret line is a fence line or inside a fenced code block.
    pub code_fence: bool,
}

impl ActiveMarkdownFormats {
    /// Returns `true` when `action` is currently applied at the caret / selection.
    #[must_use]
    pub const fn is_active(self, action: MarkdownFormatAction) -> bool {
        match action {
            MarkdownFormatAction::Bold => self.bold,
            MarkdownFormatAction::Italic => self.italic,
            MarkdownFormatAction::Strikethrough => self.strikethrough,
            MarkdownFormatAction::InlineCode => self.inline_code,
            MarkdownFormatAction::Link => self.link,
            MarkdownFormatAction::CodeBlock => self.code_fence,
            MarkdownFormatAction::Heading(level) => self.heading_level == level,
            MarkdownFormatAction::HeadingCycle => self.heading_level != 0,
            MarkdownFormatAction::Blockquote => self.blockquote,
            MarkdownFormatAction::BulletList => self.bullet_list,
            MarkdownFormatAction::OrderedList => self.ordered_list,
            MarkdownFormatAction::TaskList => self.task_list,
            MarkdownFormatAction::Mention => false,
        }
    }
}

/// Inline construct kinds recognized by the span scanner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InlineKind {
    Bold,
    Italic,
    Strike,
    Code,
    Link,
}

/// One matched inline construct with absolute byte offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InlineSpan {
    pub kind: InlineKind,
    pub open_start: usize,
    pub inner_start: usize,
    pub inner_end: usize,
    pub close_end: usize,
}

impl InlineSpan {
    /// Whether `s..e` lies inside this span: inside the inner text (or the whole link), and not
    /// purely on the delimiters.
    #[inline]
    pub(crate) fn contains(self, s: usize, e: usize) -> bool {
        if self.kind == InlineKind::Link {
            return self.open_start < s && e < self.close_end
                || (self.open_start <= s && e <= self.close_end && s < e);
        }
        self.open_start <= s && e <= self.close_end && s <= self.inner_end && e >= self.inner_start
    }
}

const MAX_NESTING: usize = 16;

/// Scans one line of inline Markdown (`line` starting at absolute offset `base`) and reports
/// every matched code span, link, and `**` / `*` / `_` / `~~` emphasis span to `on_span`.
///
/// Zero allocations; O(line) with per-delimiter "no closer ahead" memoization, so unclosed
/// delimiter floods stay linear. Nested emphasis is reported (`**a *b* c**` yields both spans).
pub(crate) fn scan_inline(line: &str, base: usize, mut on_span: impl FnMut(InlineSpan)) {
    let bytes = line.as_bytes();
    let len = bytes.len();
    // Pending closer runs `(position, length)` to skip once reached (innermost last).
    let mut closers = [(0usize, 0usize); MAX_NESTING];
    let mut depth = 0usize;
    // Per-delimiter `(search_from, result)` of the last closer search: the first valid closer
    // after `search_from` is also the first one after any later start before it.
    let mut memo = [(usize::MAX, None); 3];
    let mut no_tick_len: u64 = 0;
    let mut i = 0usize;
    while i < len {
        while depth > 0 && closers[depth - 1].0 < i {
            depth -= 1;
        }
        if depth > 0 && closers[depth - 1].0 == i {
            i += closers[depth - 1].1;
            depth -= 1;
            continue;
        }
        let b = bytes[i];
        match b {
            b'\\' => i += 2,
            b'`' => {
                let n = run_len(bytes, i, b'`');
                let known_open = n < 64 && no_tick_len & (1u64 << n) != 0;
                match (!known_open)
                    .then(|| find_tick_closer(bytes, i + n, n))
                    .flatten()
                {
                    Some(c) => {
                        on_span(span(InlineKind::Code, base, i, i + n, c, c + n));
                        i = c + n;
                    }
                    None => {
                        if n < 64 {
                            no_tick_len |= 1u64 << n;
                        }
                        i += n;
                    }
                }
            }
            b'[' | b'!' if b == b'[' || bytes.get(i + 1) == Some(&b'[') => {
                let open = if b == b'!' { i + 1 } else { i };
                if let Some((cb, cp)) = find_link(bytes, open) {
                    on_span(span(InlineKind::Link, base, i, open + 1, cb, cp + 1));
                    if depth < MAX_NESTING {
                        closers[depth] = (cb, cp + 1 - cb);
                        depth += 1;
                    }
                }
                i = open + 1;
            }
            b'*' | b'_' | b'~' => {
                let n = run_len(bytes, i, b);
                let opens = i + n < len
                    && !bytes[i + n].is_ascii_whitespace()
                    && (b != b'_' || i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
                    && (b != b'~' || n >= 2);
                let slot = &mut memo[usize::from(b != b'*') + usize::from(b == b'~')];
                let closer = if !opens {
                    None
                } else if slot.0 <= i + n && slot.1.is_none_or(|(c, _)| i + n < c) {
                    slot.1
                } else {
                    let found = find_delim_closer(bytes, i + n, b);
                    *slot = (i + n, found);
                    found
                };
                if let Some((c, cn)) = closer {
                    let m = n.min(cn).min(if b == b'~' { 2 } else { 3 });
                    let os = i + n - m;
                    match (b, m) {
                        (b'~', _) => on_span(span(InlineKind::Strike, base, os, i + n, c, c + m)),
                        (_, 1) => on_span(span(InlineKind::Italic, base, os, i + n, c, c + 1)),
                        (_, 2) => on_span(span(InlineKind::Bold, base, os, i + n, c, c + 2)),
                        // `***x***` is `<em><strong>x</strong></em>`.
                        _ => {
                            on_span(span(InlineKind::Italic, base, os, os + 1, c + 2, c + 3));
                            on_span(span(InlineKind::Bold, base, os + 1, i + n, c, c + 2));
                        }
                    }
                    if depth < MAX_NESTING {
                        closers[depth] = (c, cn);
                        depth += 1;
                    }
                }
                i += n;
            }
            _ => i += 1,
        }
    }
}

#[inline]
fn span(kind: InlineKind, base: usize, a: usize, b: usize, c: usize, d: usize) -> InlineSpan {
    InlineSpan {
        kind,
        open_start: base + a,
        inner_start: base + b,
        inner_end: base + c,
        close_end: base + d,
    }
}

#[inline]
fn run_len(bytes: &[u8], at: usize, ch: u8) -> usize {
    bytes[at..].iter().take_while(|&&b| b == ch).count()
}

fn find_tick_closer(bytes: &[u8], from: usize, n: usize) -> Option<usize> {
    let mut j = from;
    while j < bytes.len() {
        if bytes[j] == b'`' {
            let m = run_len(bytes, j, b'`');
            if m == n {
                return Some(j);
            }
            j += m;
        } else {
            j += 1;
        }
    }
    None
}

/// Finds the next closing run of `ch` after `from`: preceded by non-whitespace and (for `_`)
/// not followed by an alphanumeric. Returns `(position, run_len)`.
fn find_delim_closer(bytes: &[u8], from: usize, ch: u8) -> Option<(usize, usize)> {
    let len = bytes.len();
    let mut j = from;
    while j < len {
        match bytes[j] {
            b'\\' => j += 2,
            b'`' => {
                let n = run_len(bytes, j, b'`');
                j = find_tick_closer(bytes, j + n, n).map_or(j + n, |c| c + n);
            }
            b if b == ch => {
                let m = run_len(bytes, j, ch);
                let after_ok = ch != b'_' || j + m >= len || !bytes[j + m].is_ascii_alphanumeric();
                if j > from
                    && !bytes[j - 1].is_ascii_whitespace()
                    && after_ok
                    && (ch != b'~' || m >= 2)
                {
                    return Some((j, m));
                }
                j += m;
            }
            _ => j += 1,
        }
    }
    None
}

fn find_link(bytes: &[u8], open: usize) -> Option<(usize, usize)> {
    let len = bytes.len();
    let mut j = open + 1;
    while j < len && bytes[j] != b']' {
        if bytes[j] == b'[' {
            return None;
        }
        j += 1;
    }
    if j + 1 >= len || bytes[j + 1] != b'(' {
        return None;
    }
    let close = bytes[j + 2..]
        .iter()
        .position(|&b| b == b')' || b == b'\n')?;
    (bytes[j + 2 + close] == b')').then_some((j, j + 2 + close))
}

/// Returns the innermost inline span of `kind` containing `selection` on its line, if any.
pub(crate) fn enclosing_span(
    text: &str,
    s: usize,
    e: usize,
    kind: InlineKind,
) -> Option<InlineSpan> {
    let ls = line_start(text, s);
    let le = line_end(text, s);
    if e > le {
        return None;
    }
    let start = ls + parse_line_prefix(&text[ls..le]).content_start;
    let mut best: Option<InlineSpan> = None;
    scan_inline(&text[start..le], start, |sp| {
        if sp.kind == kind && sp.contains(s, e) {
            best = Some(sp);
        }
    });
    best
}

/// Detects which Markdown formats are active at `selection` in `text` with zero allocations.
///
/// Line-level formats (heading, lists, blockquote, fenced code) come from the line holding the
/// selection start; inline formats are reported when the selection lies on one line inside the
/// matching construct. Inline formats are never reported inside fenced code.
#[must_use]
pub fn active_markdown_formats(text: &str, selection: TextSelection) -> ActiveMarkdownFormats {
    let (s, e) = sel_range(text, selection);
    let ls = line_start(text, s);
    let mut out = ActiveMarkdownFormats::default();
    if in_code_fence(text, ls) {
        out.code_fence = true;
        return out;
    }
    let le = line_end(text, s);
    let prefix = parse_line_prefix(&text[ls..le]);
    out.heading_level = prefix.heading;
    out.blockquote = prefix.quote_depth > 0;
    match prefix.marker {
        ListMarker::Bullet(_) => out.bullet_list = true,
        ListMarker::Ordered { .. } => out.ordered_list = true,
        ListMarker::Task { .. } => out.task_list = true,
        ListMarker::None => {}
    }
    if e > le {
        return out;
    }
    let start = ls + prefix.content_start;
    scan_inline(&text[start..le], start, |sp| {
        if sp.contains(s, e) {
            match sp.kind {
                InlineKind::Bold => out.bold = true,
                InlineKind::Italic => out.italic = true,
                InlineKind::Strike => out.strikethrough = true,
                InlineKind::Code => out.inline_code = true,
                InlineKind::Link => out.link = true,
            }
        }
    });
    out
}
