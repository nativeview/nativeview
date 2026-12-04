//! Platform-independent semantic assistive-technology action types and text index conversion.

use nativeview_abi::NodeId;

/// Converts a Unicode scalar (`char`) index within `text` to a valid UTF-8 byte offset clamped
/// to `text.len()`.
#[inline]
pub fn char_index_to_byte_offset(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map_or(text.len(), |(byte_idx, _)| byte_idx)
}

/// Platform-independent semantic assistive-technology action dispatched onto a live node store.
#[derive(Debug, Clone, PartialEq)]
pub enum A11yAction {
    Click,
    Focus,
    Blur,
    SetValue(String),
    SetNumericValue(f64),
    ReplaceSelectedText(String),
    /// Selection endpoints expressed as Unicode scalar (`char`) indices within the node's text.
    SetTextSelection {
        anchor_char: usize,
        focus_char: usize,
    },
    ScrollIntoView,
    ScrollBy {
        dx: f32,
        dy: f32,
    },
    SetScrollOffset {
        x: f32,
        y: f32,
    },
    Increment,
    Decrement,
    Expand,
    Collapse,
    ShowContextMenu,
}

/// Epoch-validated target [`NodeId`] paired with its translated [`A11yAction`].
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedA11yAction {
    pub target: NodeId,
    pub action: A11yAction,
}
