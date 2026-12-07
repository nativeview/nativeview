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
    /// Activate or click the target control.
    Click,
    /// Move keyboard/accessibility focus onto the target node.
    Focus,
    /// Remove keyboard/accessibility focus from the target node.
    Blur,
    /// Replace the node's string value (e.g., text input content).
    SetValue(String),
    /// Set a numeric range value (e.g., slider or spinbutton).
    SetNumericValue(f64),
    /// Replace the currently selected text range with the given string.
    ReplaceSelectedText(String),
    /// Selection endpoints expressed as Unicode scalar (`char`) indices within the node's text.
    SetTextSelection {
        /// Starting anchor `char` index of the selection.
        anchor_char: usize,
        /// Active focus/caret `char` index of the selection.
        focus_char: usize,
    },
    /// Scroll ancestor scroll containers so the target node is visible.
    ScrollIntoView,
    /// Incrementally scroll the target scroll container by `(dx, dy)` logical points.
    ScrollBy {
        /// Horizontal scroll delta in logical points.
        dx: f32,
        /// Vertical scroll delta in logical points.
        dy: f32,
    },
    /// Jump the target scroll container to absolute scroll offset `(x, y)` logical points.
    SetScrollOffset {
        /// Target horizontal scroll offset in logical points.
        x: f32,
        /// Target vertical scroll offset in logical points.
        y: f32,
    },
    /// Increment a stepped range or adjustable control by one step.
    Increment,
    /// Decrement a stepped range or adjustable control by one step.
    Decrement,
    /// Expand a collapsible disclosure, tree item, or combobox.
    Expand,
    /// Collapse an expanded disclosure, tree item, or combobox.
    Collapse,
    /// Open the context menu associated with the target node.
    ShowContextMenu,
}

/// Epoch-validated target [`NodeId`] paired with its translated [`A11yAction`].
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedA11yAction {
    /// Live target node identifier.
    pub target: NodeId,
    /// Assistive-technology action to dispatch.
    pub action: A11yAction,
}
