//! Double-buffered terminal cell grid, grapheme/URI arenas, and zero-alloc wide-char diffing.

pub mod arena;
pub mod buffer;
pub mod diff;
pub mod grid;
pub mod svg;

pub use arena::{GlyphRef, GraphemeArena, UriTable, INLINE_GLYPH_MAX_BYTES};
pub use buffer::CellBuffer;
pub use diff::{CellDiffIter, CellUpdate};
pub use grid::{Cell, CellAttrs, CellFlags, CellGrid};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::TermColor;

    #[test]
    fn wide_glyph_overwrite_invalidates_trailing_column() {
        let mut buf = CellBuffer::new(6, 1);
        buf.curr_mut().set_grapheme(
            1,
            0,
            "界",
            2,
            TermColor::Rgb(255, 255, 255),
            TermColor::Reset,
            CellAttrs::NONE,
            0,
        );
        buf.commit_present();

        // Replace the leading half with a narrow ASCII char; column 2 must also be emitted as blank.
        buf.curr_mut().set_char(
            1,
            0,
            'x',
            TermColor::Rgb(255, 255, 255),
            TermColor::Reset,
            CellAttrs::NONE,
        );
        let updates: Vec<(u16, &str)> = buf.diff_iter().map(|u| (u.x, u.glyph)).collect();
        assert_eq!(updates, vec![(1, "x"), (2, " ")]);
    }

    #[test]
    fn overwriting_wide_continuation_clears_leading_cell() {
        let mut grid = CellGrid::new(6, 1);
        grid.set_grapheme(1, 0, "漢", 2, TermColor::Reset, TermColor::Reset, CellAttrs::NONE, 0);
        grid.set_char(2, 0, '!', TermColor::Reset, TermColor::Reset, CellAttrs::NONE);
        assert_eq!(grid.glyph_str(1, 0), " ");
        assert_eq!(grid.glyph_str(2, 0), "!");
        assert_eq!(grid.to_plain_text(), "  !   \n");
    }

    #[test]
    fn long_zwj_grapheme_uses_arena_and_diffs_by_value() {
        let family = "👩\u{200d}👩\u{200d}👧\u{200d}👦";
        assert!(family.len() > INLINE_GLYPH_MAX_BYTES);
        let mut buf = CellBuffer::new(4, 1);
        buf.curr_mut().set_grapheme(0, 0, family, 2, TermColor::Reset, TermColor::Reset, CellAttrs::NONE, 0);
        assert!(buf.curr().get(0, 0).expect("cell").glyph.is_arena_backed());
        assert_eq!(buf.curr().glyph_str(0, 0), family);

        buf.finish_frame();
        // Repaint the identical ZWJ cluster on the next frame -> 0 diff updates!
        buf.curr_mut().set_grapheme(0, 0, family, 2, TermColor::Reset, TermColor::Reset, CellAttrs::NONE, 0);
        assert_eq!(buf.diff_iter().count(), 0);
    }

    #[test]
    fn wide_glyph_at_right_edge_does_not_overflow() {
        let mut grid = CellGrid::new(3, 1);
        grid.set_grapheme(2, 0, "界", 2, TermColor::Reset, TermColor::Reset, CellAttrs::NONE, 0);
        assert_eq!(grid.glyph_str(2, 0), " ");
    }

    #[test]
    fn from_ascii_guards_non_ascii_bytes_without_arena_fallthrough() {
        let arena = GraphemeArena::default();
        let valid = GlyphRef::from_ascii(b'A');
        assert!(!valid.is_arena_backed());
        assert_eq!(valid.inline_str(), Some("A"));
        assert_eq!(arena.resolve(&valid), "A");

        let invalid = GlyphRef::from_ascii(0xFF);
        assert!(!invalid.is_arena_backed());
        assert_eq!(invalid.inline_str(), Some("?"));
        assert_eq!(arena.resolve(&invalid), "?");
    }
}
