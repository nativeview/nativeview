//! Platform-agnostic text editing: UAX #29 grapheme/word/paragraph stepping, BiDi visual line
//! layout (`VisualGraphemeCluster`, `ShapedLineLayout`), and `TextFocusState` (caret, selection,
//! IME composition).

pub mod bidi;
pub mod focus;
pub mod grapheme;

pub use bidi::{ShapedLineLayout, VisualGraphemeCluster};
pub use focus::TextFocusState;
pub use grapheme::{
    clamp_grapheme_boundary, grapheme_boundaries, grapheme_count, is_grapheme_boundary,
    next_grapheme_boundary, normalize_line_endings, paragraph_bounds_at, prev_grapheme_boundary,
    word_bounds_at,
};
