//! Dual-axis X×Y virtualized [`Grid2DLayout`] backed by two [`FenwickSizeTree`] instances for
//! O(log R + log C) zero-allocation slicing across 100k+ rows × 10k+ columns with frozen leading
//! rows and columns.

mod slice;
pub mod types;

pub use types::{
    AxisSlice, CellCoord, CellPin, Grid2DConfig, Grid2DWindow, PlacedCell, Viewport2D,
    VisibleWindow2D,
};

use crate::fenwick::FenwickSizeTree;
use crate::layout::grid2d::slice::{axis_total_extent, physical_x};
use crate::layout::{InlineDirection, NavDirection, ScrollAlign, align_range_target};
use crate::px::{MIN_ITEM_PX16, Px16, Px16Sum};

/// Dual-axis X×Y virtual grid backed by two [`FenwickSizeTree`] instances.
#[derive(Clone, Debug)]
pub struct Grid2DLayout {
    pub(super) config: Grid2DConfig,
    pub(super) row_tree: FenwickSizeTree,
    pub(super) col_tree: FenwickSizeTree,
}

impl Grid2DLayout {
    /// Creates a `row_count × col_count` grid using `config`.
    pub fn new(row_count: usize, col_count: usize, mut config: Grid2DConfig) -> Self {
        config.default_row_height_px16 = config.default_row_height_px16.max(MIN_ITEM_PX16);
        config.default_col_width_px16 = config.default_col_width_px16.max(MIN_ITEM_PX16);
        Self {
            config,
            row_tree: FenwickSizeTree::new(row_count),
            col_tree: FenwickSizeTree::new(col_count),
        }
    }

    /// Active grid configuration.
    #[inline(always)]
    pub const fn config(&self) -> Grid2DConfig {
        self.config
    }

    /// Total row count.
    #[inline(always)]
    pub fn row_count(&self) -> usize {
        self.row_tree.len()
    }

    /// Total column count.
    #[inline(always)]
    pub fn col_count(&self) -> usize {
        self.col_tree.len()
    }

    /// Effective number of frozen leading rows (`<= row_count`).
    #[inline(always)]
    pub fn frozen_rows(&self) -> usize {
        self.config.frozen_rows.min(self.row_tree.len())
    }

    /// Effective number of frozen leading columns (`<= col_count`).
    #[inline(always)]
    pub fn frozen_cols(&self) -> usize {
        self.config.frozen_cols.min(self.col_tree.len())
    }

    /// Updates frozen leading row and column counts.
    #[inline(always)]
    pub fn set_frozen(&mut self, frozen_rows: usize, frozen_cols: usize) {
        self.config.frozen_rows = frozen_rows;
        self.config.frozen_cols = frozen_cols;
    }

    /// Updates default unmeasured row height in O(1).
    #[inline(always)]
    pub fn set_default_row_height(&mut self, height_px16: Px16) {
        self.config.default_row_height_px16 = height_px16.max(MIN_ITEM_PX16);
    }

    /// Updates default unmeasured column width in O(1).
    #[inline(always)]
    pub fn set_default_col_width(&mut self, width_px16: Px16) {
        self.config.default_col_width_px16 = width_px16.max(MIN_ITEM_PX16);
    }

    /// Records a measured or resized height for `row` in O(log R) with 0 allocations.
    #[inline]
    pub fn set_row_height(&mut self, row: usize, height_px16: Px16) -> Option<Px16> {
        self.row_tree
            .set_measured(row, height_px16.max(MIN_ITEM_PX16))
    }

    /// Records a measured or resized width for `col` in O(log C) with 0 allocations.
    #[inline]
    pub fn set_col_width(&mut self, col: usize, width_px16: Px16) -> Option<Px16> {
        self.col_tree
            .set_measured(col, width_px16.max(MIN_ITEM_PX16))
    }

    /// Reverts `row` to the default row height in O(log R) with 0 allocations.
    #[inline]
    pub fn clear_row_height(&mut self, row: usize) -> bool {
        self.row_tree.clear_measured(row)
    }

    /// Reverts `col` to the default column width in O(log C) with 0 allocations.
    #[inline]
    pub fn clear_col_width(&mut self, col: usize) -> bool {
        self.col_tree.clear_measured(col)
    }

    /// Appends `count` rows.
    #[inline]
    pub fn append_rows(&mut self, count: usize) {
        self.row_tree.append(count);
    }

    /// Inserts `count` rows at `index`.
    #[inline]
    pub fn insert_rows(&mut self, index: usize, count: usize) {
        self.row_tree.insert_at(index, count);
    }

    /// Removes `count` rows starting at `index`.
    #[inline]
    pub fn remove_rows(&mut self, index: usize, count: usize) {
        self.row_tree.remove_at(index, count);
    }

    /// Resets row count to `new_len`.
    #[inline]
    pub fn reset_rows(&mut self, new_len: usize) {
        self.row_tree.reset(new_len);
    }

    /// Appends `count` columns.
    #[inline]
    pub fn append_cols(&mut self, count: usize) {
        self.col_tree.append(count);
    }

    /// Inserts `count` columns at `index`.
    #[inline]
    pub fn insert_cols(&mut self, index: usize, count: usize) {
        self.col_tree.insert_at(index, count);
    }

    /// Removes `count` columns starting at `index`.
    #[inline]
    pub fn remove_cols(&mut self, index: usize, count: usize) {
        self.col_tree.remove_at(index, count);
    }

    /// Resets column count to `new_len`.
    #[inline]
    pub fn reset_cols(&mut self, new_len: usize) {
        self.col_tree.reset(new_len);
    }

    /// Effective height of `row` in O(1).
    #[inline(always)]
    pub fn row_height(&self, row: usize) -> Px16 {
        self.row_tree
            .size_of(row, self.config.default_row_height_px16)
    }

    /// Effective width of `col` in O(1).
    #[inline(always)]
    pub fn col_width(&self, col: usize) -> Px16 {
        self.col_tree
            .size_of(col, self.config.default_col_width_px16)
    }

    /// Total vertical content extent including gaps and padding in O(1).
    #[inline]
    pub fn total_height(&self) -> Px16Sum {
        axis_total_extent(
            &self.row_tree,
            self.config.default_row_height_px16,
            self.config.row_gap_px16,
            self.config.padding_top_px16,
            self.config.padding_bottom_px16,
        )
    }

    /// Total horizontal content extent including gaps and padding in O(1).
    #[inline]
    pub fn total_width(&self) -> Px16Sum {
        axis_total_extent(
            &self.col_tree,
            self.config.default_col_width_px16,
            self.config.col_gap_px16,
            self.config.padding_left_px16,
            self.config.padding_right_px16,
        )
    }

    /// Logical Y start offset of `row` in O(log R).
    #[inline]
    pub fn row_offset(&self, row: usize) -> Px16Sum {
        let gap = (row as u64).saturating_mul(u64::from(self.config.row_gap_px16.raw()));
        Px16Sum::from_px16(self.config.padding_top_px16)
            .saturating_add(
                self.row_tree
                    .offset_of(row, self.config.default_row_height_px16),
            )
            .saturating_add(Px16Sum(gap))
    }

    /// Logical X start offset of `col` in O(log C).
    #[inline]
    pub fn col_offset(&self, col: usize) -> Px16Sum {
        let gap = (col as u64).saturating_mul(u64::from(self.config.col_gap_px16.raw()));
        Px16Sum::from_px16(self.config.padding_left_px16)
            .saturating_add(
                self.col_tree
                    .offset_of(col, self.config.default_col_width_px16),
            )
            .saturating_add(Px16Sum(gap))
    }

    /// Combined vertical extent of all frozen leading rows (including trailing gap if body rows follow).
    #[inline]
    pub fn frozen_rows_extent(&self) -> Px16Sum {
        let fr = self.frozen_rows();
        if fr == 0 {
            return Px16Sum::ZERO;
        }
        let sum = self
            .row_tree
            .prefix_sum(fr, self.config.default_row_height_px16);
        let gap_count = if fr < self.row_tree.len() { fr } else { fr - 1 };
        sum.saturating_add(Px16Sum(
            (gap_count as u64).saturating_mul(u64::from(self.config.row_gap_px16.raw())),
        ))
    }

    /// Combined horizontal extent of all frozen leading columns (including trailing gap if body cols follow).
    #[inline]
    pub fn frozen_cols_extent(&self) -> Px16Sum {
        let fc = self.frozen_cols();
        if fc == 0 {
            return Px16Sum::ZERO;
        }
        let sum = self
            .col_tree
            .prefix_sum(fc, self.config.default_col_width_px16);
        let gap_count = if fc < self.col_tree.len() { fc } else { fc - 1 };
        sum.saturating_add(Px16Sum(
            (gap_count as u64).saturating_mul(u64::from(self.config.col_gap_px16.raw())),
        ))
    }

    /// Computes the exact placement of a single cell in O(log R + log C).
    pub fn cell_rect(
        &self,
        coord: CellCoord,
        scroll_x_px16: Px16Sum,
        scroll_y_px16: Px16Sum,
    ) -> Option<PlacedCell> {
        if coord.row >= self.row_tree.len() || coord.col >= self.col_tree.len() {
            return None;
        }
        let fr = self.frozen_rows();
        let fc = self.frozen_cols();
        let is_fr = coord.row < fr;
        let is_fc = coord.col < fc;
        let pin = match (is_fr, is_fc) {
            (true, true) => CellPin::FrozenCorner,
            (true, false) => CellPin::FrozenRow,
            (false, true) => CellPin::FrozenCol,
            (false, false) => CellPin::Scrollable,
        };
        let logical_x = self.col_offset(coord.col);
        let y = self.row_offset(coord.row);
        let cw = self.col_width(coord.col);
        let pad_l = Px16Sum::from_px16(self.config.padding_left_px16);
        let pad_t = Px16Sum::from_px16(self.config.padding_top_px16);
        let logical_px = if is_fc && scroll_x_px16 > pad_l {
            scroll_x_px16.saturating_add(logical_x.saturating_sub(pad_l))
        } else {
            logical_x
        };
        let total_w = self.total_width();
        let x = physical_x(self.config.direction, total_w, logical_x, cw);
        let pinned_x = physical_x(self.config.direction, total_w, logical_px, cw);
        let pinned_y = if is_fr && scroll_y_px16 > pad_t {
            scroll_y_px16.saturating_add(y.saturating_sub(pad_t))
        } else {
            y
        };
        Some(PlacedCell {
            coord,
            pin,
            x_px16: x,
            y_px16: y,
            pinned_x_px16: pinned_x,
            pinned_y_px16: pinned_y,
            width_px16: cw,
            height_px16: self.row_height(coord.row),
            row_measured: self.row_tree.is_measured(coord.row),
            col_measured: self.col_tree.is_measured(coord.col),
        })
    }

    /// Computes dual-axis `(scroll_x, scroll_y)` to align `(row, col)` without obscuring it
    /// underneath frozen rows or frozen columns.
    #[allow(clippy::too_many_arguments)]
    pub fn scroll_target_for_cell(
        &self,
        row: usize,
        col: usize,
        align_x: ScrollAlign,
        align_y: ScrollAlign,
        viewport_width_px16: Px16,
        viewport_height_px16: Px16,
        current_scroll_x_px16: Px16Sum,
        current_scroll_y_px16: Px16Sum,
    ) -> Option<(Px16Sum, Px16Sum)> {
        if row >= self.row_tree.len() || col >= self.col_tree.len() {
            return None;
        }
        let fr = self.frozen_rows();
        let fc = self.frozen_cols();

        let target_x = if col < fc {
            current_scroll_x_px16
        } else {
            let frozen_w = self.frozen_cols_extent();
            let eff_vp_w = Px16Sum::from_px16(viewport_width_px16)
                .saturating_sub(frozen_w)
                .saturating_to_px16();
            let col_start = self.col_offset(col).saturating_sub(frozen_w);
            let total_adj = self.total_width().saturating_sub(frozen_w);
            align_range_target(
                col_start,
                self.col_width(col),
                align_x,
                eff_vp_w,
                current_scroll_x_px16,
                total_adj,
                (Px16::ZERO, Px16::ZERO),
            )
            .min(self.total_width().saturating_sub_px16(viewport_width_px16))
        };

        let target_y = if row < fr {
            current_scroll_y_px16
        } else {
            let frozen_h = self.frozen_rows_extent();
            let eff_vp_h = Px16Sum::from_px16(viewport_height_px16)
                .saturating_sub(frozen_h)
                .saturating_to_px16();
            let row_start = self.row_offset(row).saturating_sub(frozen_h);
            let total_adj = self.total_height().saturating_sub(frozen_h);
            align_range_target(
                row_start,
                self.row_height(row),
                align_y,
                eff_vp_h,
                current_scroll_y_px16,
                total_adj,
                (Px16::ZERO, Px16::ZERO),
            )
            .min(self.total_height().saturating_sub_px16(viewport_height_px16))
        };

        Some((target_x, target_y))
    }

    /// Resolves 2D keyboard navigation from `current` across rows and columns.
    pub fn navigate(
        &self,
        current: CellCoord,
        direction: NavDirection,
        viewport_height_px16: Px16,
    ) -> Option<CellCoord> {
        let rows = self.row_tree.len();
        let cols = self.col_tree.len();
        if rows == 0 || cols == 0 {
            return None;
        }
        let r = current.row.min(rows - 1);
        let c = current.col.min(cols - 1);

        let next = match direction {
            NavDirection::Home => CellCoord::new(0, 0),
            NavDirection::End => CellCoord::new(rows - 1, cols - 1),
            NavDirection::Up => CellCoord::new(r.saturating_sub(1), c),
            NavDirection::Down => CellCoord::new((r + 1).min(rows - 1), c),
            NavDirection::Left => match self.config.direction {
                InlineDirection::Ltr => CellCoord::new(r, c.saturating_sub(1)),
                InlineDirection::Rtl => CellCoord::new(r, (c + 1).min(cols - 1)),
            },
            NavDirection::Right => match self.config.direction {
                InlineDirection::Ltr => CellCoord::new(r, (c + 1).min(cols - 1)),
                InlineDirection::Rtl => CellCoord::new(r, c.saturating_sub(1)),
            },
            NavDirection::PageUp => {
                let page = Px16Sum::from_px16(viewport_height_px16)
                    .saturating_sub(self.frozen_rows_extent())
                    .saturating_to_px16();
                let target_off = self.row_offset(r).saturating_sub_px16(page);
                let after_pad = target_off.saturating_sub_px16(self.config.padding_top_px16);
                let (mut nr, _) = self.row_tree.lower_bound_with_gap(
                    after_pad,
                    self.config.default_row_height_px16,
                    self.config.row_gap_px16,
                );
                nr = nr.min(rows - 1);
                if nr == r {
                    nr = r.saturating_sub(1);
                }
                CellCoord::new(nr, c)
            }
            NavDirection::PageDown => {
                let page = Px16Sum::from_px16(viewport_height_px16)
                    .saturating_sub(self.frozen_rows_extent())
                    .saturating_to_px16();
                let target_off = self.row_offset(r).saturating_add_px16(page);
                let after_pad = target_off.saturating_sub_px16(self.config.padding_top_px16);
                let (mut nr, _) = self.row_tree.lower_bound_with_gap(
                    after_pad,
                    self.config.default_row_height_px16,
                    self.config.row_gap_px16,
                );
                nr = nr.min(rows - 1);
                if nr == r {
                    nr = (r + 1).min(rows - 1);
                }
                CellCoord::new(nr, c)
            }
        };
        Some(next)
    }
}
