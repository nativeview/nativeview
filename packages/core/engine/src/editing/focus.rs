//! Platform-agnostic text focus, caret, selection, and IME composition state.

use nativeview_abi::NodeId;

/// Zero-cost `#[repr(transparent)]` UTF-8 byte index of a text caret within an active buffer.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CaretByteIndex(pub usize);

impl CaretByteIndex {
    /// Start of text (`0`).
    pub const ZERO: Self = Self(0);

    /// Returns the raw `usize` UTF-8 byte index.
    #[inline(always)]
    pub const fn raw(self) -> usize {
        self.0
    }
}

impl From<usize> for CaretByteIndex {
    #[inline(always)]
    fn from(v: usize) -> Self {
        Self(v)
    }
}

impl core::fmt::Display for CaretByteIndex {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Active focus, caret, range selection, and IME composition state tracked by retained backends.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextFocusState {
    /// Currently focused text-input node, if any.
    pub focused_node: Option<NodeId>,
    /// Current caret byte offset within the active text buffer.
    pub caret_byte_index: CaretByteIndex,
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
        let caret = self.caret_byte_index.raw();
        if self.selection_anchor != caret {
            Some((self.selection_anchor.min(caret), self.selection_anchor.max(caret)))
        } else {
            None
        }
    }
}

