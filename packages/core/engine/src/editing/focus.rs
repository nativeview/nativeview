//! Platform-agnostic text focus, caret, selection, and IME composition state.

use nativeview_abi::NodeId;


/// Active focus, caret, range selection, and IME composition state tracked by retained backends.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextFocusState {
    /// Currently focused text-input node, if any.
    pub focused_node: Option<NodeId>,
    /// Current caret byte offset within the active text buffer.
    pub caret_byte_index: usize,
    /// Anchor byte offset for range selection (equal to `caret_byte_index` when collapsed).
    pub selection_anchor: usize,
    /// Active IME preedit composition string, if composing.
    pub ime_preedit: Option<String>,
    /// Byte range of the cursor or highlight inside `ime_preedit`.
    pub ime_preedit_cursor: Option<(usize, usize)>,
    /// Local text buffer for uncontrolled text inputs without an app-owned value binding.
    pub uncontrolled_value: Option<String>,
}

impl TextFocusState {
    /// Returns the ordered `(start, end)` byte range of the active selection, or `None` if collapsed.
    #[inline]
    pub fn selection_range(&self) -> Option<(usize, usize)> {
        if self.selection_anchor != self.caret_byte_index {
            Some((
                self.selection_anchor.min(self.caret_byte_index),
                self.selection_anchor.max(self.caret_byte_index),
            ))
        } else {
            None
        }
    }
}

