//! Zero-allocation cell grid diff iterator with ratatui-core-style wide-character handling.

use super::grid::{Cell, CellFlags, CellGrid};

/// One dirty cell emitted by [`CellDiffIter`].
#[derive(Debug, Clone, Copy)]
pub struct CellUpdate<'a> {
    /// Column index (0-based).
    pub x: u16,
    /// Row index (0-based).
    pub y: u16,
    /// Reference to the new [`Cell`] in `curr`.
    pub cell: &'a Cell,
    /// Resolved UTF-8 grapheme string for `cell`.
    pub glyph: &'a str,
    /// Resolved OSC 8 URI for `cell`, if any.
    pub uri: Option<&'a str>,
}

/// Lazy, zero-allocation diff iterator over `(prev, curr)` [`CellGrid`] pairs.
///
/// Wide-character invariants (matching `ratatui-core`'s `BufferDiff`):
/// - Emitting a width-2 glyph sets `to_skip = width - 1` so its trailing continuation cell is not
///   emitted separately (terminals advance the cursor by 2 columns automatically).
/// - Overwriting a previously wide glyph with a narrower glyph sets `invalidated = prev_width - 1`
///   so the vacated trailing column is forced to repaint even if both `prev` and `curr` are blank.
/// - `CellFlags::SKIP` suppresses emission (e.g. external graphic placeholders), while
///   `CellFlags::ALWAYS_UPDATE` forces emission.
#[derive(Clone)]
pub struct CellDiffIter<'a> {
    prev: &'a CellGrid,
    curr: &'a CellGrid,
    force_full: bool,
    idx: usize,
    len: usize,
    width: u16,
    x: u16,
    y: u16,
    invalidated: u16,
    to_skip: u16,
}

impl<'a> CellDiffIter<'a> {
    /// Creates a new diff iterator comparing `prev` and `curr`.
    pub fn new(prev: &'a CellGrid, curr: &'a CellGrid, force_full: bool) -> Self {
        let same_dims = prev.width() == curr.width() && prev.height() == curr.height();
        let width = curr.width();
        let len = curr.cells().len();
        Self {
            prev,
            curr,
            force_full: force_full || !same_dims,
            idx: 0,
            len,
            width,
            x: 0,
            y: 0,
            invalidated: 0,
            to_skip: 0,
        }
    }

    #[inline]
    fn cells_equal(&self, prev_cell: &Cell, curr_cell: &Cell) -> bool {
        if prev_cell.fg != curr_cell.fg
            || prev_cell.bg != curr_cell.bg
            || prev_cell.attrs != curr_cell.attrs
            || prev_cell.is_continuation() != curr_cell.is_continuation()
            || prev_cell.raster_id != curr_cell.raster_id
        {
            return false;
        }
        if !prev_cell.glyph.is_arena_backed() && !curr_cell.glyph.is_arena_backed() {
            if prev_cell.glyph != curr_cell.glyph {
                return false;
            }
        } else if prev_cell.glyph.width() != curr_cell.glyph.width()
            || self.prev.arena().resolve(&prev_cell.glyph)
                != self.curr.arena().resolve(&curr_cell.glyph)
        {
            return false;
        }
        if prev_cell.uri_id == 0 && curr_cell.uri_id == 0 {
            true
        } else {
            self.prev.uris().get(prev_cell.uri_id) == self.curr.uris().get(curr_cell.uri_id)
        }
    }
}

impl<'a> Iterator for CellDiffIter<'a> {
    type Item = CellUpdate<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.width == 0 {
            return None;
        }
        let prev_cells = self.prev.cells();
        let curr_cells = self.curr.cells();

        while self.idx < self.len {
            let i = self.idx;
            self.idx += 1;

            let x = self.x;
            let y = self.y;
            self.x += 1;
            if self.x == self.width {
                self.x = 0;
                self.y += 1;
            }

            // Reset horizontal wide-char carry at the start of every row.
            if x == 0 {
                self.invalidated = 0;
                self.to_skip = 0;
            }

            let curr_cell = &curr_cells[i];
            let prev_cell = prev_cells.get(i);

            if curr_cell.flags.contains(CellFlags::SKIP) {
                self.to_skip = self.to_skip.saturating_sub(1);
                self.invalidated = self.invalidated.saturating_sub(1);
                continue;
            }

            if self.to_skip > 0 {
                self.to_skip -= 1;
                // Keep tracking invalidated columns if prev had a wider glyph here.
                if let Some(pc) = prev_cell {
                    let pw = pc.glyph.width();
                    if pw > 1 {
                        self.invalidated = self.invalidated.max(u16::from(pw - 1));
                    } else {
                        self.invalidated = self.invalidated.saturating_sub(1);
                    }
                }
                continue;
            }

            // Skip stray continuation cells (should already be covered by to_skip).
            if curr_cell.is_continuation() {
                self.invalidated = self.invalidated.saturating_sub(1);
                continue;
            }

            let changed = self.force_full
                || curr_cell.flags.contains(CellFlags::ALWAYS_UPDATE)
                || self.invalidated > 0
                || match prev_cell {
                    Some(pc) => !self.cells_equal(pc, curr_cell),
                    None => true,
                };

            let curr_w = u16::from(curr_cell.glyph.width().max(1));
            let prev_w = prev_cell.map_or(1, |pc| u16::from(pc.glyph.width().max(1)));

            if prev_w > curr_w {
                self.invalidated = self.invalidated.max(prev_w - curr_w);
            } else {
                self.invalidated = self.invalidated.saturating_sub(1);
            }

            if changed {
                if curr_w > 1 {
                    self.to_skip = curr_w - 1;
                }
                let glyph = self.curr.arena().resolve(&curr_cell.glyph);
                let uri = self.curr.uris().get(curr_cell.uri_id);
                return Some(CellUpdate {
                    x,
                    y,
                    cell: curr_cell,
                    glyph,
                    uri,
                });
            }
        }
        None
    }
}
