//! Shared cross-platform text selection & find-in-page highlight wire schema, light/dark
//! contrast palette, zero-allocation selection-range geometry, touch drag handle geometry, and
//! keyboard selection motion helpers.

mod geometry;
mod table;

#[cfg(test)]
mod tests;

pub use geometry::{
    SELECTION_HANDLE_HIT_RADIUS, SELECTION_HANDLE_KNOB_RADIUS, SELECTION_HANDLE_STEM_WIDTH,
    SelectionGeometry, SelectionHandleGeometry, SelectionHandleKind, SelectionMoveUnit,
    compute_selection_handles, compute_selection_handles_at, hit_test_selection_handle,
    step_selection_offset,
};
pub use table::{
    FIND_ACTIVE_FILL_DARK, FIND_ACTIVE_FILL_LIGHT, FIND_PASSIVE_FILL_DARK, FIND_PASSIVE_FILL_LIGHT,
    MAX_TEXT_HIGHLIGHT_SPANS, SELECTION_FILL_DARK, SELECTION_FILL_LIGHT, SELECTION_HANDLE_DARK,
    SELECTION_HANDLE_LIGHT, TEXT_HIGHLIGHT_FLAG_DARK_SCHEME, TEXT_HIGHLIGHT_FLAG_END_HANDLE,
    TEXT_HIGHLIGHT_FLAG_START_HANDLE, TextHighlightKind, TextHighlightSpan,
    TextHighlights, TextHighlightsView, resolve_highlight_color, selection_handle_color,
    update_selection_highlight,
};
