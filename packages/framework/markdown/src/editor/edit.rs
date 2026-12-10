//! [`MarkdownEdit`] — the single `(text, selection)` value produced by every editing operation
//! and stored by [`super::MarkdownEditorHistory`] — plus shared UTF-8 selection helpers.

use nativeview_text_input::TextSelection;

/// Markdown source text with the selection that should be active after an edit.
///
/// Returned by every pure editing operation ([`super::apply_markdown_format`],
/// [`super::apply_smart_enter`], [`super::apply_indent`], ...) and stored as an Undo/Redo
/// snapshot by [`super::MarkdownEditorHistory`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownEdit {
    /// Full Markdown source text.
    pub text: String,
    /// Selection (UTF-8 byte offsets into [`Self::text`]).
    pub selection: TextSelection,
}

impl MarkdownEdit {
    /// Creates an edit result from `text` and `selection`.
    #[must_use]
    #[inline]
    pub const fn new(text: String, selection: TextSelection) -> Self {
        Self { text, selection }
    }

    /// Creates an edit result with a collapsed caret at `caret`.
    #[must_use]
    #[inline]
    pub fn caret(text: String, caret: usize) -> Self {
        Self::new(text, TextSelection::collapsed(to_u32(caret)))
    }

    /// Creates an edit result selecting `start..end`.
    #[must_use]
    #[inline]
    pub fn range(text: String, start: usize, end: usize) -> Self {
        Self::new(text, TextSelection::new(to_u32(start), to_u32(end)))
    }

    /// Reverses a non-empty forward selection when `rev` (a backward user selection stays
    /// backward through an edit).
    #[must_use]
    #[inline]
    pub(crate) fn directed(mut self, rev: bool) -> Self {
        let TextSelection { anchor, focus } = self.selection;
        if rev && anchor < focus {
            self.selection = TextSelection::new(focus, anchor);
        }
        self
    }
}

/// Saturating `usize` → `u32` offset conversion (documents are bounded far below `u32::MAX`).
#[inline]
pub(crate) fn to_u32(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// Clamps `sel` to `text` char boundaries and returns ordered `(start, end)` byte offsets.
#[inline]
pub(crate) fn sel_range(text: &str, sel: TextSelection) -> (usize, usize) {
    let (a, b) = sel.clamp(text).ordered();
    (a as usize, b as usize)
}

/// Returns `text[..start] + insert + text[end..]` with a single allocation.
pub(crate) fn splice(text: &str, start: usize, end: usize, insert: &str) -> String {
    let mut out = String::with_capacity(text.len() - (end - start) + insert.len());
    out.push_str(&text[..start]);
    out.push_str(insert);
    out.push_str(&text[end..]);
    out
}

/// Byte offset of the start of the line containing `pos`.
#[inline]
pub(crate) fn line_start(text: &str, pos: usize) -> usize {
    text.as_bytes()[..pos]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1)
}

/// Byte offset of the end of the line containing `pos` (excluding `\n` and a trailing `\r`).
#[inline]
pub(crate) fn line_end(text: &str, pos: usize) -> usize {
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
