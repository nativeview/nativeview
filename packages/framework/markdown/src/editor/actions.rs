//! [`MarkdownFormatAction`] and the [`apply_markdown_format`] dispatcher, plus the block
//! (heading / list / task / quote) toggles built on [`super::lines::rewrite_lines`].

use nativeview_text_input::TextSelection;

use super::inline::{apply_code_block, apply_link, apply_mention, toggle_inline};
use super::lines::{
    LinePrefix, ListMarker, is_blank, lines_in, parse_line_prefix, rewrite_lines, selected_lines,
};
use super::scan::InlineKind;
use nativeview_ui::text_editing::{TextSnapshot, selected_range};

/// Formatting actions supported by [`apply_markdown_format`] and the [`super::MarkdownInput`]
/// toolbar / keyboard shortcuts.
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
    /// Wrap the selection in a fenced code block (```` ``` ````).
    CodeBlock,
    /// Set or toggle an ATX heading level (`1..=6`).
    Heading(u8),
    /// Cycle the caret line's heading H1 → H2 → H3 → paragraph.
    HeadingCycle,
    /// Toggle the blockquote prefix (`> `) across selected lines.
    Blockquote,
    /// Toggle the unordered list marker (`- `) across selected lines.
    BulletList,
    /// Toggle ordered list markers (`1. `, `2. `, ...) across selected lines.
    OrderedList,
    /// Toggle GFM task-list markers (`- [ ] `) across selected lines.
    TaskList,
    /// Insert, wrap, or unwrap a Markdown link `[label](url)`.
    Link,
    /// Insert or prefix an `@mention` handle.
    Mention,
}

/// Applies `action` to `text` at `selection` and returns the edited text with the selection
/// mapped through the edit.
///
/// Inline actions toggle: a selection or caret inside an existing span of the same kind (or a
/// selection covering its delimiters) unwraps it. Block actions toggle off when every selected
/// line already carries the format; on a blank line or an empty document they insert the
/// prefix. A backward selection (`anchor > focus`) stays backward.
#[must_use]
pub fn apply_markdown_format(
    text: &str,
    selection: TextSelection,
    action: MarkdownFormatAction,
) -> TextSnapshot {
    let (s, e) = selected_range(text, selection);
    let clamped = selection.clamp(text);
    let rev = clamped.anchor > clamped.focus;
    let inline = |kind, placeholder| toggle_inline(text, s, e, rev, kind, placeholder);
    match action {
        MarkdownFormatAction::Bold => inline(InlineKind::Bold, "bold text"),
        MarkdownFormatAction::Italic => inline(InlineKind::Italic, "italic text"),
        MarkdownFormatAction::Strikethrough => inline(InlineKind::Strike, "strikethrough"),
        MarkdownFormatAction::InlineCode => inline(InlineKind::Code, "code"),
        MarkdownFormatAction::Link => apply_link(text, s, e, rev),
        MarkdownFormatAction::CodeBlock => apply_code_block(text, s, e, rev),
        MarkdownFormatAction::Mention => apply_mention(text, s, e),
        MarkdownFormatAction::Heading(level) => {
            set_heading(text, selection, level.clamp(1, 6), true)
        }
        MarkdownFormatAction::HeadingCycle => {
            let ls = nativeview_ui::text_editing::line_start(text, s);
            let current =
                parse_line_prefix(&text[ls..nativeview_ui::text_editing::line_end(text, s)])
                    .heading;
            let next = match current {
                0 => 1,
                1 => 2,
                2 => 3,
                _ => 0,
            };
            set_heading(text, selection, next, false)
        }
        MarkdownFormatAction::Blockquote => toggle_blockquote(text, selection),
        MarkdownFormatAction::BulletList => toggle_list(text, selection, ListKind::Bullet),
        MarkdownFormatAction::OrderedList => toggle_list(text, selection, ListKind::Ordered),
        MarkdownFormatAction::TaskList => toggle_list(text, selection, ListKind::Task),
    }
}

/// Returns `true` when every non-blank line touched by `selection` satisfies `pred`.
fn all_lines(text: &str, selection: TextSelection, pred: impl Fn(&LinePrefix) -> bool) -> bool {
    let (s, e) = selected_range(text, selection);
    let (ls, le) = selected_lines(text, s, e);
    let mut any = false;
    for (_, line) in lines_in(text, ls, le) {
        if is_blank(line) {
            continue;
        }
        any = true;
        if !pred(&parse_line_prefix(line)) {
            return false;
        }
    }
    any
}

/// Sets every selected line's heading to `level` (`0` removes it). With `toggle`, lines that all
/// already have `level` are reset to paragraphs.
fn set_heading(text: &str, selection: TextSelection, level: u8, toggle: bool) -> TextSnapshot {
    let level = if toggle && all_lines(text, selection, |p| p.heading == level) {
        0
    } else {
        level
    };
    rewrite_lines(text, selection, |_, line, insert| {
        let p = parse_line_prefix(line);
        for _ in 0..level {
            insert.push('#');
        }
        if level > 0 {
            insert.push(' ');
        }
        Some((p.marker_end, p.content_start))
    })
}

fn toggle_blockquote(text: &str, selection: TextSelection) -> TextSnapshot {
    let remove = all_lines(text, selection, |p| p.quote_depth > 0);
    rewrite_lines(text, selection, |_, line, insert| {
        let p = parse_line_prefix(line);
        if remove {
            Some((p.indent, p.first_quote_end))
        } else {
            insert.push_str("> ");
            Some((p.indent, p.indent))
        }
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListKind {
    Bullet,
    Ordered,
    Task,
}

fn list_kind(marker: ListMarker) -> Option<ListKind> {
    match marker {
        ListMarker::None => None,
        ListMarker::Bullet(_) => Some(ListKind::Bullet),
        ListMarker::Ordered { .. } => Some(ListKind::Ordered),
        ListMarker::Task { .. } => Some(ListKind::Task),
    }
}

/// Toggles `kind` list markers: removes them when every selected line already uses `kind`,
/// otherwise replaces any existing marker with `kind` (renumbering ordered items from 1).
fn toggle_list(text: &str, selection: TextSelection, kind: ListKind) -> TextSnapshot {
    let remove = all_lines(text, selection, |p| list_kind(p.marker) == Some(kind));
    rewrite_lines(text, selection, |index, line, insert| {
        let p = parse_line_prefix(line);
        if !remove {
            match kind {
                ListKind::Bullet => insert.push_str("- "),
                ListKind::Task => insert.push_str("- [ ] "),
                ListKind::Ordered => {
                    use std::fmt::Write as _;
                    let _ = write!(insert, "{}. ", index + 1);
                }
            }
        }
        Some((p.marker_start, p.marker_end))
    })
}
