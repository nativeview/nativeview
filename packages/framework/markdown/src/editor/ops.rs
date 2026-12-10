//! Pure UTF-8-safe Markdown formatting, `@mention` completion, and bounded Undo/Redo history for
//! [`super::MarkdownInput`].

/// Default maximum Undo/Redo snapshots retained by [`MarkdownEditorHistory`].
pub const DEFAULT_MAX_HISTORY: usize = 128;

/// Byte-offset selection range inside a Markdown buffer (`start <= end` after normalization).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MarkdownSelection {
    /// Start byte offset (inclusive).
    pub start: usize,
    /// End byte offset (exclusive).
    pub end: usize,
}

impl MarkdownSelection {
    /// Creates a collapsed caret selection at `offset`.
    #[must_use]
    #[inline]
    pub const fn collapsed(offset: usize) -> Self {
        Self {
            start: offset,
            end: offset,
        }
    }

    /// Creates a range selection from `start` to `end`.
    #[must_use]
    #[inline]
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    /// Clamps and orders `(start, end)` to valid UTF-8 character boundaries within `text`.
    #[must_use]
    pub fn clamp(self, text: &str) -> Self {
        let a = text.floor_char_boundary(self.start.min(text.len()));
        let b = text.floor_char_boundary(self.end.min(text.len()));
        if a <= b {
            Self { start: a, end: b }
        } else {
            Self { start: b, end: a }
        }
    }

    /// Returns `true` when `start == end`.
    #[must_use]
    #[inline]
    pub const fn is_collapsed(self) -> bool {
        self.start == self.end
    }
}

/// Formatting actions supported by [`apply_markdown_format`] and [`super::MarkdownInput`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkdownFormatAction {
    /// Toggle `**bold**` emphasis.
    Bold,
    /// Toggle `*italic*` emphasis.
    Italic,
    /// Toggle `~~strikethrough~~`.
    Strikethrough,
    /// Toggle `` `inline code` ``.
    InlineCode,
    /// Wrap selection in a fenced code block (```` ``` ````).
    CodeBlock,
    /// Set or toggle an ATX heading level (`1..=6`).
    Heading(u8),
    /// Toggle blockquote prefix (`> `) across selected lines.
    Blockquote,
    /// Toggle unordered list prefix (`- `) across selected lines.
    BulletList,
    /// Toggle ordered list prefix (`1. `, `2. `, ...) across selected lines.
    OrderedList,
    /// Toggle GFM task-list prefix (`- [ ] `) across selected lines.
    TaskList,
    /// Insert or wrap a Markdown link `[label](url)`.
    Link,
    /// Insert or prefix an `@mention` handle.
    Mention,
}

/// Applies `action` to `text` at `selection`, returning the updated Markdown text and new selection.
#[must_use]
pub fn apply_markdown_format(
    text: &str,
    selection: MarkdownSelection,
    action: MarkdownFormatAction,
) -> (String, MarkdownSelection) {
    let sel = selection.clamp(text);
    match action {
        MarkdownFormatAction::Bold => toggle_inline_wrap(text, sel, "**", "bold text"),
        MarkdownFormatAction::Italic => toggle_inline_wrap(text, sel, "*", "italic text"),
        MarkdownFormatAction::Strikethrough => toggle_inline_wrap(text, sel, "~~", "strikethrough"),
        MarkdownFormatAction::InlineCode => toggle_inline_wrap(text, sel, "`", "code"),
        MarkdownFormatAction::CodeBlock => apply_code_block(text, sel),
        MarkdownFormatAction::Heading(level) => apply_heading(text, sel, level.clamp(1, 6)),
        MarkdownFormatAction::Blockquote => toggle_line_prefix(text, sel, "> "),
        MarkdownFormatAction::BulletList => toggle_line_prefix(text, sel, "- "),
        MarkdownFormatAction::OrderedList => toggle_ordered_list(text, sel),
        MarkdownFormatAction::TaskList => toggle_line_prefix(text, sel, "- [ ] "),
        MarkdownFormatAction::Link => apply_link(text, sel),
        MarkdownFormatAction::Mention => apply_mention(text, sel),
    }
}

fn toggle_inline_wrap(
    text: &str,
    sel: MarkdownSelection,
    marker: &str,
    placeholder: &str,
) -> (String, MarkdownSelection) {
    let mlen = marker.len();
    let selected = &text[sel.start..sel.end];

    // Case 1: surrounding markers immediately outside selection -> unwrap cleanly.
    let has_outer_before = sel.start >= mlen && text[..sel.start].ends_with(marker);
    let has_outer_after = text[sel.end..].starts_with(marker);
    if !sel.is_collapsed() && has_outer_before && has_outer_after {
        let mut out = String::with_capacity(text.len().saturating_sub(mlen * 2));
        out.push_str(&text[..sel.start - mlen]);
        out.push_str(selected);
        out.push_str(&text[sel.end + mlen..]);
        let new_start = sel.start - mlen;
        return (out, MarkdownSelection::new(new_start, new_start + selected.len()));
    }

    // Case 2: selection itself starts and ends with marker -> unwrap cleanly.
    if selected.len() >= mlen * 2 && selected.starts_with(marker) && selected.ends_with(marker) {
        let inner = &selected[mlen..selected.len() - mlen];
        let mut out = String::with_capacity(text.len().saturating_sub(mlen * 2));
        out.push_str(&text[..sel.start]);
        out.push_str(inner);
        out.push_str(&text[sel.end..]);
        return (out, MarkdownSelection::new(sel.start, sel.start + inner.len()));
    }

    // Case 3: wrap selected span (or insert placeholder when collapsed).
    let body = if sel.is_collapsed() { placeholder } else { selected };
    let mut out = String::with_capacity(text.len() + mlen * 2 + body.len());
    out.push_str(&text[..sel.start]);
    out.push_str(marker);
    out.push_str(body);
    out.push_str(marker);
    out.push_str(&text[sel.end..]);
    let inner_start = sel.start + mlen;
    (out, MarkdownSelection::new(inner_start, inner_start + body.len()))
}

fn apply_code_block(text: &str, sel: MarkdownSelection) -> (String, MarkdownSelection) {
    let body = if sel.is_collapsed() {
        "code"
    } else {
        &text[sel.start..sel.end]
    };
    let need_leading_nl = sel.start > 0 && !text[..sel.start].ends_with('\n');
    let need_trailing_nl = sel.end < text.len() && !text[sel.end..].starts_with('\n');

    let mut out = String::with_capacity(text.len() + body.len() + 12);
    out.push_str(&text[..sel.start]);
    if need_leading_nl {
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
    if need_trailing_nl {
        out.push('\n');
    }
    out.push_str(&text[sel.end..]);
    (out, MarkdownSelection::new(body_start, body_end))
}

fn line_range(text: &str, sel: MarkdownSelection) -> (usize, usize) {
    let start = text[..sel.start].rfind('\n').map_or(0, |i| i + 1);
    let end = text[sel.end..].find('\n').map_or(text.len(), |i| sel.end + i);
    (start, end)
}

fn strip_heading_prefix(line: &str) -> (u8, &str) {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &line[hashes..];
        if let Some(stripped) = rest.strip_prefix(' ') {
            return (hashes as u8, stripped);
        }
    }
    (0, line)
}

fn apply_heading(text: &str, sel: MarkdownSelection, level: u8) -> (String, MarkdownSelection) {
    let (ls, le) = line_range(text, sel);
    let block = &text[ls..le];
    let mut prefix = String::with_capacity(usize::from(level) + 1);
    for _ in 0..level {
        prefix.push('#');
    }
    prefix.push(' ');

    let lines: Vec<&str> = block.split('\n').collect();
    let all_same_level = lines.iter().all(|l| strip_heading_prefix(l).0 == level);

    let mut replaced = String::with_capacity(block.len() + lines.len() * prefix.len());
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            replaced.push('\n');
        }
        let (_, body) = strip_heading_prefix(line);
        if all_same_level {
            replaced.push_str(body);
        } else {
            replaced.push_str(&prefix);
            replaced.push_str(body);
        }
    }

    let mut out = String::with_capacity(text.len() + replaced.len());
    out.push_str(&text[..ls]);
    out.push_str(&replaced);
    out.push_str(&text[le..]);
    (out, MarkdownSelection::new(ls, ls + replaced.len()))
}

fn toggle_line_prefix(text: &str, sel: MarkdownSelection, prefix: &str) -> (String, MarkdownSelection) {
    let (ls, le) = line_range(text, sel);
    let block = &text[ls..le];
    let lines: Vec<&str> = block.split('\n').collect();
    let all_prefixed = lines.iter().all(|l| l.starts_with(prefix));

    let mut replaced = String::with_capacity(block.len() + lines.len() * prefix.len());
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            replaced.push('\n');
        }
        if all_prefixed {
            replaced.push_str(line.strip_prefix(prefix).unwrap_or(line));
        } else {
            replaced.push_str(prefix);
            replaced.push_str(line);
        }
    }

    let mut out = String::with_capacity(text.len() + replaced.len());
    out.push_str(&text[..ls]);
    out.push_str(&replaced);
    out.push_str(&text[le..]);
    (out, MarkdownSelection::new(ls, ls + replaced.len()))
}

fn strip_ordered_prefix(line: &str) -> Option<&str> {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    line[digits..].strip_prefix(". ")
}

fn toggle_ordered_list(text: &str, sel: MarkdownSelection) -> (String, MarkdownSelection) {
    let (ls, le) = line_range(text, sel);
    let block = &text[ls..le];
    let lines: Vec<&str> = block.split('\n').collect();
    let all_ordered = lines.iter().all(|l| strip_ordered_prefix(l).is_some());

    let mut replaced = String::with_capacity(block.len() + lines.len() * 4);
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            replaced.push('\n');
        }
        if all_ordered {
            replaced.push_str(strip_ordered_prefix(line).unwrap_or(line));
        } else {
            replaced.push_str(&format!("{}. {line}", idx + 1));
        }
    }

    let mut out = String::with_capacity(text.len() + replaced.len());
    out.push_str(&text[..ls]);
    out.push_str(&replaced);
    out.push_str(&text[le..]);
    (out, MarkdownSelection::new(ls, ls + replaced.len()))
}

fn apply_link(text: &str, sel: MarkdownSelection) -> (String, MarkdownSelection) {
    let selected = &text[sel.start..sel.end];
    let is_url = selected.starts_with("https://") || selected.starts_with("http://");
    let mut out = String::with_capacity(text.len() + 24);
    out.push_str(&text[..sel.start]);
    if is_url {
        let label = "link";
        out.push('[');
        let label_start = out.len();
        out.push_str(label);
        let label_end = out.len();
        out.push_str("](");
        out.push_str(selected);
        out.push(')');
        out.push_str(&text[sel.end..]);
        (out, MarkdownSelection::new(label_start, label_end))
    } else {
        let label = if selected.is_empty() { "link" } else { selected };
        let url = "https://";
        out.push('[');
        out.push_str(label);
        out.push_str("](");
        let url_start = out.len();
        out.push_str(url);
        let url_end = out.len();
        out.push(')');
        out.push_str(&text[sel.end..]);
        (out, MarkdownSelection::new(url_start, url_end))
    }
}

fn apply_mention(text: &str, sel: MarkdownSelection) -> (String, MarkdownSelection) {
    let selected = &text[sel.start..sel.end];
    let mut out = String::with_capacity(text.len() + 8);
    out.push_str(&text[..sel.start]);
    if selected.starts_with('@') {
        out.push_str(selected);
        out.push_str(&text[sel.end..]);
        return (out, sel);
    }
    out.push('@');
    let body_start = out.len();
    out.push_str(selected);
    let body_end = out.len();
    out.push_str(&text[sel.end..]);
    (out, MarkdownSelection::new(body_start, body_end))
}

/// Detects an active `@mention` query ending at `cursor`, returning `(at_byte_index, query_slice)`.
///
/// Only triggers when `@` sits at the start of the buffer or after whitespace/opening punctuation,
/// and the trailing query contains only valid handle characters (`alphanumeric`, `_`, `-`, `.`).
#[must_use]
pub fn active_mention_query(text: &str, cursor: usize) -> Option<(usize, &str)> {
    let end = text.floor_char_boundary(cursor.min(text.len()));
    let before = &text[..end];
    let at_idx = before.rfind('@')?;
    let query = &before[at_idx + 1..];
    if !query
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return None;
    }
    if at_idx > 0 {
        let prev = before[..at_idx].chars().next_back()?;
        if !(prev.is_whitespace() || matches!(prev, '(' | '[' | '{' | '>' | ':')) {
            return None;
        }
    }
    Some((at_idx, query))
}

/// Replaces the active `@query` spanning `at_byte_index..cursor` with `@handle ` cleanly.
#[must_use]
pub fn apply_mention_completion(
    text: &str,
    at_byte_index: usize,
    cursor: usize,
    handle: &str,
) -> (String, MarkdownSelection) {
    let start = text.floor_char_boundary(at_byte_index.min(text.len()));
    let end = text.floor_char_boundary(cursor.min(text.len())).max(start);
    let clean = handle.trim().trim_start_matches('@');
    let mut out = String::with_capacity(text.len() + clean.len() + 2);
    out.push_str(&text[..start]);
    out.push('@');
    out.push_str(clean);
    out.push(' ');
    let caret = out.len();
    out.push_str(&text[end..]);
    (out, MarkdownSelection::collapsed(caret))
}

/// Snapshot entry stored in [`MarkdownEditorHistory`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownHistorySnapshot {
    /// Full Markdown source text.
    pub text: String,
    /// Selection / caret range at the time of snapshot.
    pub selection: MarkdownSelection,
}

/// Bounded linear Undo/Redo history stack for [`super::MarkdownInput`].
#[derive(Debug, Clone)]
pub struct MarkdownEditorHistory {
    entries: Vec<MarkdownHistorySnapshot>,
    cursor: usize,
    max_entries: usize,
}

impl MarkdownEditorHistory {
    /// Creates a history initialized with `initial_text` and `DEFAULT_MAX_HISTORY` capacity.
    #[must_use]
    pub fn new(initial_text: String) -> Self {
        Self::with_limit(initial_text, DEFAULT_MAX_HISTORY)
    }

    /// Creates a history with an explicit maximum snapshot count (`>= 2`).
    #[must_use]
    pub fn with_limit(initial_text: String, max_entries: usize) -> Self {
        let caret = initial_text.len();
        Self {
            entries: vec![MarkdownHistorySnapshot {
                text: initial_text,
                selection: MarkdownSelection::collapsed(caret),
            }],
            cursor: 0,
            max_entries: max_entries.max(2),
        }
    }

    /// Current active snapshot.
    #[must_use]
    pub fn current(&self) -> &MarkdownHistorySnapshot {
        &self.entries[self.cursor]
    }

    /// Records a new snapshot, discarding any redo branch ahead of the current cursor.
    pub fn push(&mut self, text: String, selection: MarkdownSelection) {
        if self.entries[self.cursor].text == text {
            self.entries[self.cursor].selection = selection;
            return;
        }
        self.entries.truncate(self.cursor + 1);
        self.entries.push(MarkdownHistorySnapshot { text, selection });
        if self.entries.len() > self.max_entries {
            let excess = self.entries.len() - self.max_entries;
            self.entries.drain(0..excess);
        }
        self.cursor = self.entries.len() - 1;
    }

    /// Returns `true` when an earlier snapshot is available.
    #[must_use]
    #[inline]
    pub const fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    /// Returns `true` when a redo snapshot is available.
    #[must_use]
    #[inline]
    pub fn can_redo(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }

    /// Steps backward one snapshot, returning it if available.
    pub fn undo(&mut self) -> Option<&MarkdownHistorySnapshot> {
        if self.cursor == 0 {
            return None;
        }
        self.cursor -= 1;
        Some(&self.entries[self.cursor])
    }

    /// Steps forward one snapshot, returning it if available.
    pub fn redo(&mut self) -> Option<&MarkdownHistorySnapshot> {
        if self.cursor + 1 >= self.entries.len() {
            return None;
        }
        self.cursor += 1;
        Some(&self.entries[self.cursor])
    }
}
