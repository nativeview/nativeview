//! Double-buffered terminal cell grid (`prev` = last flushed frame, `curr` = frame being painted).

use nativeview_abi::ColorRgba;

use super::diff::CellDiffIter;
use super::grid::CellGrid;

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
        self.prev.copy_from(&self.curr);
        self.force_full = false;
    }
}
