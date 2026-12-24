//! Zero-allocation active-format detection ([`active_markdown_formats`]) at the caret /
//! selection, backed by the single-line inline span scanner in [`super::scan`].

use super::lines::{line_end, line_start};
use nativeview_text_input::TextSelection;
use nativeview_ui::text_editing::selected_range;

use super::actions::MarkdownFormatAction;
use super::lines::{ListMarker, in_code_fence, parse_line_prefix};
use super::scan::{InlineKind, InlineSpan, scan_inline};

/// Markdown formats active at the caret or selection, as reported by
/// [`active_markdown_formats`] and reflected on [`super::MarkdownInput`] toolbar buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct ActiveMarkdownFormats {
    /// Inside `**strong**` / `__strong__`.
    pub bold: bool,
    /// Inside `*emphasis*` / `_emphasis_`.
    pub italic: bool,
    /// Inside `~~strikethrough~~` / `~strikethrough~`.
    pub strikethrough: bool,
    /// Inside `` `inline code` ``.
    pub inline_code: bool,
    /// Inside `[label](url)` (label or destination); images (`![alt](url)`) are not links.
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

/// Returns the innermost inline span of `kind` containing `s..e` on its line, if any. Fenced
/// code has no inline spans.
pub(crate) fn enclosing_span(
    text: &str,
    s: usize,
    e: usize,
    kind: InlineKind,
) -> Option<InlineSpan> {
    let ls = line_start(text, s);
    let le = line_end(text, s);
    if e > le || in_code_fence(text, ls) {
        return None;
    }
    let start = ls + parse_line_prefix(&text[ls..le]).content_start;
    let mut best: Option<InlineSpan> = None;
    scan_inline(&text[start..le], start, |sp| {
        if sp.kind == kind && sp.contains(s, e) && best.is_none_or(|b| sp.width() < b.width()) {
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
    let (s, e) = selected_range(text, selection);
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
