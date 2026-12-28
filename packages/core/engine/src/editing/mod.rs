//! Platform-agnostic text editing: UAX #29 grapheme/word/paragraph stepping, BiDi visual line
//! layout (`VisualGraphemeCluster`, `ShapedLineLayout`), and `TextFocusState` (caret, selection,
//! IME composition).

#[cfg(feature = "editing")]
pub mod bidi;
pub mod focus;
#[cfg(feature = "editing")]
pub mod grapheme;
pub mod text_exchange;

#[cfg(feature = "editing")]
pub use bidi::{ShapedLineLayout, VisualGraphemeCluster};
pub use focus::{CaretByteIndex, TextFocusState};
#[cfg(feature = "editing")]
pub use grapheme::{
    clamp_grapheme_boundary, grapheme_boundaries, grapheme_boundaries_into, grapheme_count,
    grapheme_fraction_in, grapheme_indices, grapheme_prefix, is_grapheme_boundary,
    next_grapheme_boundary, normalize_line_endings, paragraph_bounds_at, prev_grapheme_boundary,
    next_word_end, prev_word_start, word_bounds_at,
};
pub use text_exchange::{
    default_text_exchange, InMemoryTextExchange, PasteClipboardFile, PasteClipboardSnapshot,
    TextExchange,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "editing")]
    #[test]
    fn grapheme_zwj_flag_combining_and_crlf_boundaries() {
        let zwj = "a👨‍👩‍👧‍👦b";
        assert_eq!(grapheme_count(zwj), 3);
        assert_eq!(next_grapheme_boundary(zwj, 0), 1);
        assert_eq!(next_grapheme_boundary(zwj, 1), zwj.len() - 1);
        assert_eq!(prev_grapheme_boundary(zwj, zwj.len() - 1), 1);
        assert_eq!(clamp_grapheme_boundary(zwj, 4), 1);

        assert_eq!(grapheme_prefix(zwj, 0), "");
        assert_eq!(grapheme_prefix(zwj, 2), &zwj[..zwj.len() - 1]);
        assert_eq!(grapheme_prefix(zwj, 3), zwj);
        assert_eq!(grapheme_prefix(zwj, 9), zwj);

        let flag = "🇩🇪x";
        assert_eq!(grapheme_count(flag), 2);
        assert_eq!(next_grapheme_boundary(flag, 0), flag.len() - 1);

        assert_eq!(normalize_line_endings("a\r\nb\rc"), "a\nb\nc");
    }

    #[test]
    fn focus_state_selection_range_and_reset() {
        let mut st = TextFocusState::default();
        assert_eq!(st.selection_range(), None);
        st.selection_anchor = 5;
        st.caret_byte_index = CaretByteIndex(2);
        assert_eq!(st.selection_range(), Some((2, 5)));
        assert!(st.selection_range().is_some());
    }
}
