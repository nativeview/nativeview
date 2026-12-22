//! Fixed-size `Copy` terminal [`Cell`], 2D [`CellGrid`], and double-buffered [`CellBuffer`].

use nativeview_abi::ColorRgba;

use crate::color::TermColor;

use super::arena::{GlyphRef, GraphemeArena, UriTable};
use super::diff::CellDiffIter;

/// Compact SGR attribute bitflags stored in each [`Cell`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CellAttrs(pub u16);

impl CellAttrs {
    /// No text attributes set.
    pub const NONE: Self = Self(0);
    /// Bold / increased intensity (`SGR 1`).
    pub const BOLD: Self = Self(1 << 0);
    /// Faint / decreased intensity (`SGR 2`).
    pub const DIM: Self = Self(1 << 1);
    /// Italic (`SGR 3`).
    pub const ITALIC: Self = Self(1 << 2);
    /// Underline (`SGR 4`).
    pub const UNDERLINE: Self = Self(1 << 3);
    /// Slow blink (`SGR 5`).
    pub const BLINK: Self = Self(1 << 4);
    /// Reverse video (`SGR 7`).
    pub const REVERSE: Self = Self(1 << 5);
    /// Concealed / hidden (`SGR 8`).
    pub const HIDDEN: Self = Self(1 << 6);
    /// Crossed-out / strikethrough (`SGR 9`).
    pub const STRIKE: Self = Self(1 << 7);
    /// Bitmask for 3-bit Kitty/VTE SGR `4:x` underline style stored in bits `8..=10`:
    /// `0` = solid (`4`), `1` = double (`4:2`), `2` = dotted (`4:4`), `3` = dashed (`4:5`),
    /// `4` = wavy/curly (`4:3`).
    pub const UNDERLINE_STYLE_MASK: u16 = 0b111 << 8;
    /// Double underline style (`SGR 4:2`).
    pub const UNDERLINE_DOUBLE: Self = Self(Self::UNDERLINE.0 | (1 << 8));
    /// Dotted underline style (`SGR 4:4`).
    pub const UNDERLINE_DOTTED: Self = Self(Self::UNDERLINE.0 | (2 << 8));
    /// Dashed underline style (`SGR 4:5`).
    pub const UNDERLINE_DASHED: Self = Self(Self::UNDERLINE.0 | (3 << 8));
    /// Curly/wavy underline style (`SGR 4:3`).
    pub const UNDERLINE_WAVY: Self = Self(Self::UNDERLINE.0 | (4 << 8));

    /// Returns the 3-bit underline style code (`0` solid, `1` double, `2` dotted, `3` dashed, `4` wavy).
    #[inline]
    pub const fn underline_style_raw(self) -> u8 {
        ((self.0 & Self::UNDERLINE_STYLE_MASK) >> 8) as u8
    }

    /// Returns `true` when every bit in `flag` is present.
    #[inline]
    pub const fn contains(self, flag: Self) -> bool {
        (self.0 & flag.0) == flag.0
    }

    /// Returns the union of `self` and `other`.
    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns `true` when no attributes are set.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Diff & wide-char bookkeeping flags stored in each [`Cell`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CellFlags(pub u8);

impl CellFlags {
    /// Normal cell participating in diffing.
    pub const NONE: Self = Self(0);
    /// Trailing column covered by the preceding width-2 grapheme.
    pub const CONTINUATION: Self = Self(1 << 0);
    /// Skip emitting this cell during diffing (e.g. covered by an external graphic).
    pub const SKIP: Self = Self(1 << 1);
    /// Force emitting this cell during diffing even if visually equal.
    pub const ALWAYS_UPDATE: Self = Self(1 << 2);

    /// Returns `true` when every bit in `flag` is set.
    #[inline]
    pub const fn contains(self, flag: Self) -> bool {
        (self.0 & flag.0) == flag.0
    }

    /// Returns the union of `self` and `other`.
    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Fixed-size `Copy` terminal cell (<= 32 bytes, zero heap pointers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    /// Grapheme cluster glyph (inline fast path `<= 12 B`, arena fallback for longer clusters).
    pub glyph: GlyphRef,
    /// Foreground color.
    pub fg: TermColor,
    /// Background color.
    pub bg: TermColor,
    /// SGR attribute flags.
    pub attrs: CellAttrs,
    /// 1-based index into the grid's [`UriTable`] (`0` = none).
    pub uri_id: u16,
    /// 1-based external raster slot id (`0` = none, reserved for graphics presenter).
    pub raster_id: u16,
    /// Continuation / diff control flags.
    pub flags: CellFlags,
}

const _: () = assert!(core::mem::size_of::<Cell>() <= 32);

impl Default for Cell {
    #[inline]
    fn default() -> Self {
        Self::BLANK
    }
}

impl Cell {
    /// Empty space cell with default terminal colors and no attributes.
    pub const BLANK: Self = Self {
        glyph: GlyphRef::BLANK,
        fg: TermColor::Reset,
        bg: TermColor::Reset,
        attrs: CellAttrs::NONE,
        uri_id: 0,
        raster_id: 0,
        flags: CellFlags::NONE,
    };

    /// Returns `true` when this cell is a wide-character trailing continuation column.
    #[inline]
    pub const fn is_continuation(self) -> bool {
        self.flags.contains(CellFlags::CONTINUATION)
    }

    /// Returns `true` when this cell's background/attributes remain visible even when its glyph is
    /// blank (`' '`).
    #[inline]
    pub const fn visible_on_blank(self) -> bool {
        !matches!(self.bg, TermColor::Reset)
            || self.attrs.contains(CellAttrs::UNDERLINE)
            || self.attrs.contains(CellAttrs::REVERSE)
            || self.attrs.contains(CellAttrs::STRIKE)
            || self.uri_id != 0
    }
}

/// 2D row-major grid of [`Cell`]s paired with per-frame cleared grapheme and URI arenas.
#[derive(Debug, Clone)]
pub struct CellGrid {
    width: u16,
    height: u16,
    cells: Vec<Cell>,
    arena: GraphemeArena,
    uris: UriTable,
    default_bg: ColorRgba,
}

impl Default for CellGrid {
    fn default() -> Self {
        Self::new(0, 0)
    }
}

impl CellGrid {
    /// Allocates a blank `width × height` cell grid.
    pub fn new(width: u16, height: u16) -> Self {
        let len = usize::from(width) * usize::from(height);
        Self {
            width,
            height,
            cells: vec![Cell::BLANK; len],
            arena: GraphemeArena::default(),
            uris: UriTable::default(),
            default_bg: ColorRgba::rgba(0, 0, 0, 255),
        }
    }

    /// Grid width in columns.
    #[inline]
    pub const fn width(&self) -> u16 {
        self.width
    }

    /// Grid height in rows.
    #[inline]
    pub const fn height(&self) -> u16 {
        self.height
    }

    /// Backing RGBA canvas background used when alpha-blending translucent paints over `Reset`.
    #[inline]
    pub const fn default_bg(&self) -> ColorRgba {
        self.default_bg
    }

    /// Sets the backing RGBA canvas background used for alpha-blending translucent paints.
    #[inline]
    pub fn set_default_bg(&mut self, bg: ColorRgba) {
        self.default_bg = bg;
    }

    /// Resizes the grid in place, reusing existing backing capacity when possible, and clears all
    /// cells to [`Cell::BLANK`].
    pub fn resize(&mut self, width: u16, height: u16) {
        self.width = width;
        self.height = height;
        let len = usize::from(width) * usize::from(height);
        self.cells.clear();
        self.cells.resize(len, Cell::BLANK);
        self.arena.clear();
        self.uris.clear();
    }

    /// Resets every cell to [`Cell::BLANK`] and clears arenas in place (zero allocations).
    pub fn clear(&mut self) {
        self.cells.fill(Cell::BLANK);
        self.arena.clear();
        self.uris.clear();
    }

    /// Flat row-major slice of all cells.
    #[inline]
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// Backing [`GraphemeArena`].
    #[inline]
    pub fn arena(&self) -> &GraphemeArena {
        &self.arena
    }

    /// Backing [`UriTable`].
    #[inline]
    pub fn uris(&self) -> &UriTable {
        &self.uris
    }

    /// Interns an OSC 8 URI for the current frame.
    #[inline]
    pub fn intern_uri(&mut self, uri: &str) -> u16 {
        self.uris.intern(uri)
    }

    #[inline]
    fn idx(&self, x: u16, y: u16) -> Option<usize> {
        if x < self.width && y < self.height {
            Some(usize::from(y) * usize::from(self.width) + usize::from(x))
        } else {
            None
        }
    }

    /// Reads the cell at `(x, y)`, or `None` if out of bounds.
    #[inline]
    pub fn get(&self, x: u16, y: u16) -> Option<&Cell> {
        self.idx(x, y).and_then(|i| self.cells.get(i))
    }

    /// Mutable access to the cell at `(x, y)` (for low-level flag tweaks).
    #[inline]
    pub fn get_mut(&mut self, x: u16, y: u16) -> Option<&mut Cell> {
        self.idx(x, y).and_then(|i| self.cells.get_mut(i))
    }

    /// Resolves the UTF-8 grapheme string stored at `(x, y)`.
    #[inline]
    pub fn glyph_str(&self, x: u16, y: u16) -> &str {
        self.get(x, y)
            .map_or("", |cell| self.arena.resolve(&cell.glyph))
    }

    /// Resolves the effective RGBA background color of `(x, y)` for alpha compositing.
    #[inline]
    pub fn cell_bg_rgba(&self, x: u16, y: u16) -> ColorRgba {
        let Some(cell) = self.get(x, y) else {
            return self.default_bg;
        };
        match cell.bg.to_rgb() {
            Some((r, g, b)) => ColorRgba::rgba(r, g, b, 255),
            None => self.default_bg,
        }
    }

    /// Clears any wide-glyph partner cell broken by overwriting `(x, y)`.
    fn repair_wide_neighbors(&mut self, x: u16, y: u16) {
        let Some(i) = self.idx(x, y) else {
            return;
        };
        let existing = self.cells[i];
        // If overwriting a trailing continuation cell, blank its leading wide cell at x - 1.
        if existing.is_continuation()
            && x > 0
            && let Some(prev_i) = self.idx(x - 1, y)
        {
            let bg = self.cells[prev_i].bg;
            self.cells[prev_i] = Cell { bg, ..Cell::BLANK };
        }
        // If overwriting a leading wide cell, blank its trailing continuation cell at x + 1.
        if existing.glyph.width() >= 2
            && x + 1 < self.width
            && let Some(next_i) = self.idx(x + 1, y)
            && self.cells[next_i].is_continuation()
        {
            let bg = self.cells[next_i].bg;
            self.cells[next_i] = Cell { bg, ..Cell::BLANK };
        }
    }

    /// Writes `grapheme` with display `width` (`1` or `2`) at `(x, y)`, maintaining wide-character
    /// continuation invariants cleanly.
    #[allow(clippy::too_many_arguments)]
    pub fn set_grapheme(
        &mut self,
        x: u16,
        y: u16,
        grapheme: &str,
        width: u8,
        fg: TermColor,
        bg: TermColor,
        attrs: CellAttrs,
        uri_id: u16,
    ) {
        let Some(i) = self.idx(x, y) else {
            return;
        };
        let w = width.clamp(1, 2);
        self.repair_wide_neighbors(x, y);

        // A width-2 grapheme cannot fit in the rightmost column without splitting; draw blank.
        if w == 2 && x + 1 >= self.width {
            self.cells[i] = Cell {
                glyph: GlyphRef::BLANK,
                fg,
                bg,
                attrs,
                uri_id,
                raster_id: 0,
                flags: CellFlags::NONE,
            };
            return;
        }

        let glyph = self.arena.store(grapheme, w);
        self.cells[i] = Cell {
            glyph,
            fg,
            bg,
            attrs,
            uri_id,
            raster_id: 0,
            flags: CellFlags::NONE,
        };

        if w == 2 {
            // Repair any wide glyph starting at x + 1 before marking x + 1 as continuation.
            self.repair_wide_neighbors(x + 1, y);
            if let Some(next_i) = self.idx(x + 1, y) {
                self.cells[next_i] = Cell {
                    glyph: GlyphRef::CONTINUATION,
                    fg,
                    bg,
                    attrs,
                    uri_id,
                    raster_id: 0,
                    flags: CellFlags::CONTINUATION,
                };
            }
        }
    }

    /// Convenience helper for single-column characters (ASCII, box-drawing, punctuation).
    #[inline]
    pub fn set_char(
        &mut self,
        x: u16,
        y: u16,
        ch: char,
        fg: TermColor,
        bg: TermColor,
        attrs: CellAttrs,
    ) {
        let Some(i) = self.idx(x, y) else {
            return;
        };
        self.repair_wide_neighbors(x, y);
        self.cells[i] = Cell {
            glyph: GlyphRef::from_char(ch, 1),
            fg,
            bg,
            attrs,
            uri_id: 0,
            raster_id: 0,
            flags: CellFlags::NONE,
        };
    }

    /// Fills a single cell's background color while blanking its glyph.
    #[inline]
    pub fn fill_cell_bg(&mut self, x: u16, y: u16, bg: TermColor) {
        let Some(i) = self.idx(x, y) else {
            return;
        };
        self.repair_wide_neighbors(x, y);
        self.cells[i] = Cell {
            glyph: GlyphRef::BLANK,
            fg: TermColor::Reset,
            bg,
            attrs: CellAttrs::NONE,
            uri_id: 0,
            raster_id: 0,
            flags: CellFlags::NONE,
        };
    }

    /// Restores a previously snapshotted single-column [`Cell`] at `(x, y)` (repairing any wide
    /// neighbor written in the meantime).
    #[inline]
    pub(crate) fn restore_cell(&mut self, x: u16, y: u16, cell: Cell) {
        debug_assert!(!cell.is_continuation() && cell.glyph.width() <= 1);
        let Some(i) = self.idx(x, y) else {
            return;
        };
        self.repair_wide_neighbors(x, y);
        self.cells[i] = cell;
    }

    /// Writes a single-column raster placeholder or skip cell with explicit `raster_id` and
    /// diff `flags`, maintaining wide-character neighbor invariants cleanly.
    #[allow(clippy::too_many_arguments)]
    pub fn set_raster_cell(
        &mut self,
        x: u16,
        y: u16,
        grapheme: &str,
        fg: TermColor,
        bg: TermColor,
        raster_id: u16,
        flags: CellFlags,
    ) {
        let Some(i) = self.idx(x, y) else {
            return;
        };
        self.repair_wide_neighbors(x, y);
        let glyph = self.arena.store(grapheme, 1);
        self.cells[i] = Cell {
            glyph,
            fg,
            bg,
            attrs: CellAttrs::NONE,
            uri_id: 0,
            raster_id,
            flags,
        };
    }

    /// Renders the cell grid as deterministic plain UTF-8 text (one `\n`-terminated line per row,
    /// skipping wide-character continuation placeholders) for `--screenshot` and text goldens.
    pub fn to_plain_text(&self) -> String {
        let mut out = String::with_capacity(
            usize::from(self.height) * (usize::from(self.width) + 1),
        );
        for y in 0..self.height {
            for x in 0..self.width {
                if let Some(cell) = self.get(x, y) {
                    if cell.is_continuation() {
                        continue;
                    }
                    out.push_str(self.arena.resolve(&cell.glyph));
                }
            }
            out.push('\n');
        }
        out
    }

    /// Compares `self` (previous frame) against `next` (current frame) and returns a zero-alloc
    /// lazy iterator of dirty cells.
    #[inline]
    pub fn diff_iter<'a>(&'a self, next: &'a Self) -> CellDiffIter<'a> {
        CellDiffIter::new(self, next, false)
    }
}

/// Double-buffered cell grid (`prev` = last flushed frame, `curr` = frame being painted).
#[derive(Debug, Clone)]
pub struct CellBuffer {
    prev: CellGrid,
    curr: CellGrid,
    force_full: bool,
}

impl CellBuffer {
    /// Creates a double buffer of `width × height` cells marked for an initial full flush.
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            prev: CellGrid::new(width, height),
            curr: CellGrid::new(width, height),
            force_full: true,
        }
    }

    /// Active width in columns.
    #[inline]
    pub const fn width(&self) -> u16 {
        self.curr.width()
    }

    /// Active height in rows.
    #[inline]
    pub const fn height(&self) -> u16 {
        self.curr.height()
    }

    /// Whether the next flush must emit every cell regardless of `prev`.
    #[inline]
    pub const fn force_full(&self) -> bool {
        self.force_full
    }

    /// Sets the backing RGBA canvas background on both `prev` and `curr` grids so buffer swaps
    /// never alternate backgrounds, and marks a full redraw.
    #[inline]
    pub fn set_default_bg(&mut self, bg: ColorRgba) {
        self.prev.set_default_bg(bg);
        self.curr.set_default_bg(bg);
        self.force_full = true;
    }

    /// Forces the next flush to repaint every cell (e.g. after terminal restore or resize).
    #[inline]
    pub fn mark_full_redraw(&mut self) {
        self.force_full = true;
    }

    /// Resizes both buffers in place and forces a full redraw on the next flush.
    pub fn resize(&mut self, width: u16, height: u16) {
        if self.curr.width() == width && self.curr.height() == height {
            return;
        }
        self.prev.resize(width, height);
        self.curr.resize(width, height);
        self.force_full = true;
    }

    /// Read-only view of the previously flushed frame.
    #[inline]
    pub fn prev(&self) -> &CellGrid {
        &self.prev
    }

    /// Read-only view of the current (in-progress or freshly painted) frame.
    #[inline]
    pub fn curr(&self) -> &CellGrid {
        &self.curr
    }

    /// Mutable view of the current frame being painted.
    #[inline]
    pub fn curr_mut(&mut self) -> &mut CellGrid {
        &mut self.curr
    }

    /// Returns a zero-allocation iterator of dirty cells between `prev` and `curr`.
    #[inline]
    pub fn diff_iter(&self) -> CellDiffIter<'_> {
        CellDiffIter::new(&self.prev, &self.curr, self.force_full)
    }

    /// Commits the flushed frame by swapping `prev` and `curr`, clearing `curr` in place, and
    /// clearing `force_full` (zero allocations).
    pub fn finish_frame(&mut self) {
        core::mem::swap(&mut self.prev, &mut self.curr);
        self.curr.clear();
        self.force_full = false;
    }

    /// Copies `curr` into `prev` without clearing `curr` (useful when callers keep reading `curr`
    /// after flushing, e.g. headless screenshot tests). Reuses arena/URI capacity via `clone_from`.
    pub fn commit_present(&mut self) {
        self.prev.cells.copy_from_slice(&self.curr.cells);
        self.prev.arena.clone_from(&self.curr.arena);
        self.prev.uris.clone_from(&self.curr.uris);
        self.force_full = false;
    }
}
