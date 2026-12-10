//! Dual-axis virtualized spreadsheet grid state machine ([`DataGridState`]) backed by two
//! [`FenwickSizeTree`] prefix-sum trees for **O(log R + log C)** zero-allocation viewport
//! slicing, frozen leading columns, rectangular multi-cell range selection, column resizing,
//! sorting, and keyboard navigation.
//!
//! ## Precision note
//!
//! Prefix sums and spacers are maintained in exact `u64` logical pixels. When rendered into `f32`
//! layout coordinates by [`super::DataGrid`], pixel offsets remain exact up to `2^24 = 16,777,216`
//! px (~524k rows at 32 px height); larger virtual scroll ranges round at `f32` precision in layout.

use nativeview_accessibility::TableSortDirection;
use nativeview_virtual_list::{FenwickSizeTree, Px16, Px16Sum, PX16_SCALE};

pub use super::types::{
    CellCoord, CellRange, DataGridAction, DataGridColumn, DataGridSort, DataGridViewportSlice,
    DEFAULT_DATA_GRID_COL_WIDTH, DEFAULT_DATA_GRID_ROW_HEIGHT, MAX_DATA_GRID_COL_WIDTH,
    MIN_DATA_GRID_COL_WIDTH,
};

/// Dual-axis virtualized grid state backed by two [`FenwickSizeTree`]s (rows & columns).
#[derive(Debug, Clone)]
pub struct DataGridState {
    row_tree: FenwickSizeTree,
    default_row_height: Px16,
    col_tree: FenwickSizeTree,
    default_col_width: Px16,
    columns: Vec<DataGridColumn>,
    frozen_cols: usize,
    scroll_y: f64,
    scroll_x: f64,
    viewport_height: f64,
    viewport_width: f64,
    overscan_rows: usize,
    overscan_cols: usize,
    selection: Option<CellRange>,
    sort: Option<DataGridSort>,
}

#[inline]
fn clean_extent(v: f64) -> f64 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        0.0
    }
}

impl DataGridState {
    /// Constructs a [`DataGridState`] with `row_count` uniform-height rows (`default_row_height`)
    /// and normalized `columns` (`1 <= min_width_px <= width_px <= max_width_px`).
    pub fn new(
        row_count: usize,
        default_row_height: u32,
        mut columns: Vec<DataGridColumn>,
        viewport_width: f64,
        viewport_height: f64,
    ) -> Self {
        let rh = default_row_height.max(1);
        for col in &mut columns {
            col.normalize();
        }
        let default_row_height = Px16::from_px_u32(rh);
        let default_col_width = Px16::from_px_u32(DEFAULT_DATA_GRID_COL_WIDTH);
        let row_tree = FenwickSizeTree::new(row_count);
        let mut col_tree = FenwickSizeTree::new(columns.len());
        for (i, col) in columns.iter().enumerate() {
            let _ = col_tree.set_measured(i, Px16::from_px_u32(col.width_px));
        }
        Self {
            row_tree,
            default_row_height,
            col_tree,
            default_col_width,
            columns,
            frozen_cols: 0,
            scroll_y: 0.0,
            scroll_x: 0.0,
            viewport_height: clean_extent(viewport_height),
            viewport_width: clean_extent(viewport_width),
            overscan_rows: 3,
            overscan_cols: 2,
            selection: None,
            sort: None,
        }
    }

    /// Configures per-row variable heights in **O(R)** time.
    pub fn with_row_heights(mut self, heights: Vec<u32>) -> Self {
        let mut tree = FenwickSizeTree::new(heights.len());
        for (i, h) in heights.into_iter().enumerate() {
            let _ = tree.set_measured(i, Px16::from_px_u32(h.max(1)));
        }
        self.row_tree = tree;
        self.clamp_scrolls();
        self.clamp_selection();
        self
    }

    #[inline]
    fn row_total_px(&self) -> u64 {
        self.row_tree.total_extent(self.default_row_height).raw() / u64::from(PX16_SCALE)
    }

    #[inline]
    fn col_total_px(&self) -> u64 {
        self.col_tree.total_extent(self.default_col_width).raw() / u64::from(PX16_SCALE)
    }

    #[inline]
    fn row_prefix_px(&self, count: usize) -> u64 {
        self.row_tree.prefix_sum(count, self.default_row_height).raw() / u64::from(PX16_SCALE)
    }

    #[inline]
    fn col_prefix_px(&self, count: usize) -> u64 {
        self.col_tree.prefix_sum(count, self.default_col_width).raw() / u64::from(PX16_SCALE)
    }

    #[inline]
    fn row_lower_bound(&self, px: u64) -> usize {
        self.row_tree
            .lower_bound_with_offset(Px16Sum::from_px_u64(px), self.default_row_height)
            .0
    }

    #[inline]
    fn col_lower_bound(&self, px: u64) -> usize {
        self.col_tree
            .lower_bound_with_offset(Px16Sum::from_px_u64(px), self.default_col_width)
            .0
    }

    /// Pins the leading `count` columns so they remain visible during horizontal scrolling.
    pub fn with_frozen_cols(mut self, count: usize) -> Self {
        self.set_frozen_cols(count);
        self
    }

    /// Configures `(overscan_rows, overscan_cols)` rendered beyond the viewport on each axis.
    #[inline]
    pub const fn with_overscan(mut self, rows: usize, cols: usize) -> Self {
        self.overscan_rows = rows;
        self.overscan_cols = cols;
        self
    }

    /// Updates the frozen leading column count (clamped to `<= columns.len()`).
    pub fn set_frozen_cols(&mut self, count: usize) {
        self.frozen_cols = count.min(self.columns.len());
        self.clamp_scrolls();
    }

    /// Number of body rows.
    #[inline]
    pub fn row_count(&self) -> usize {
        self.row_tree.len()
    }

    /// Number of columns.
    #[inline]
    pub fn col_count(&self) -> usize {
        self.columns.len()
    }

    /// Number of frozen leading columns.
    #[inline]
    pub const fn frozen_cols(&self) -> usize {
        self.frozen_cols
    }

    /// Slice of column definitions.
    #[inline]
    pub fn columns(&self) -> &[DataGridColumn] {
        &self.columns
    }

    /// Width of column `col` in logical pixels.
    #[inline]
    pub fn col_width(&self, col: usize) -> u32 {
        if col >= self.col_tree.len() {
            0
        } else {
            self.col_tree.size_of(col, self.default_col_width).raw() / PX16_SCALE
        }
    }

    /// Height of row `row` in logical pixels.
    #[inline]
    pub fn row_height(&self, row: usize) -> u32 {
        if row >= self.row_tree.len() {
            0
        } else {
            self.row_tree.size_of(row, self.default_row_height).raw() / PX16_SCALE
        }
    }

    /// Current vertical scroll offset in logical pixels.
    #[inline]
    pub const fn scroll_y(&self) -> f64 {
        self.scroll_y
    }

    /// Current horizontal scroll offset in logical pixels.
    #[inline]
    pub const fn scroll_x(&self) -> f64 {
        self.scroll_x
    }

    /// Current selection range, if any.
    #[inline]
    pub const fn selection(&self) -> Option<CellRange> {
        self.selection
    }

    /// Current active sort column and direction, if any.
    #[inline]
    pub const fn sort(&self) -> Option<DataGridSort> {
        self.sort
    }

    /// Updates `(viewport_width, viewport_height)` and reclamps scroll offsets.
    pub fn set_viewport(&mut self, width: f64, height: f64) -> bool {
        let w = clean_extent(width);
        let h = clean_extent(height);
        if (self.viewport_width - w).abs() <= 1e-4 && (self.viewport_height - h).abs() <= 1e-4 {
            return false;
        }
        self.viewport_width = w;
        self.viewport_height = h;
        self.clamp_scrolls();
        true
    }

    /// Updates `(scroll_x, scroll_y)` clamped to valid scrollable bounds. Zero allocations.
    pub fn set_scroll(&mut self, scroll_x: f64, scroll_y: f64) -> bool {
        let (max_x, max_y) = self.max_scrolls();
        let nx = clean_extent(scroll_x).min(max_x);
        let ny = clean_extent(scroll_y).min(max_y);
        if (self.scroll_x - nx).abs() <= 1e-4 && (self.scroll_y - ny).abs() <= 1e-4 {
            return false;
        }
        self.scroll_x = nx;
        self.scroll_y = ny;
        true
    }

    #[inline]
    fn max_scrolls(&self) -> (f64, f64) {
        let max_x = (self.col_total_px() as f64 - self.viewport_width).max(0.0);
        let max_y = (self.row_total_px() as f64 - self.viewport_height).max(0.0);
        (max_x, max_y)
    }

    fn clamp_scrolls(&mut self) {
        let (max_x, max_y) = self.max_scrolls();
        self.scroll_x = self.scroll_x.clamp(0.0, max_x);
        self.scroll_y = self.scroll_y.clamp(0.0, max_y);
    }

    fn clamp_selection(&mut self) {
        let rows = self.row_count();
        let cols = self.col_count();
        if rows == 0 || cols == 0 {
            self.selection = None;
            return;
        }
        let max_r = rows - 1;
        let max_c = cols - 1;
        if let Some(sel) = self.selection.as_mut() {
            sel.anchor.row = sel.anchor.row.min(max_r);
            sel.anchor.col = sel.anchor.col.min(max_c);
            sel.focus.row = sel.focus.row.min(max_r);
            sel.focus.col = sel.focus.col.min(max_c);
        }
    }

    /// Computes the exact dual-axis visible window and spacers in **O(log R + log C)** time with
    /// zero heap allocations.
    pub fn visible_slice(&self) -> DataGridViewportSlice {
        let total_height_px = self.row_total_px();
        let total_width_px = self.col_total_px();
        let frozen_cols = self.frozen_cols.min(self.columns.len());
        let frozen_width_px = self.col_prefix_px(frozen_cols);

        let (row_start, row_end, top_spacer_px, bottom_spacer_px) = if self.row_tree.is_empty() {
            (0, 0, 0, 0)
        } else {
            let sy = self.scroll_y.floor().max(0.0) as u64;
            let bottom_edge = sy.saturating_add(self.viewport_height.ceil().max(0.0) as u64);
            let bottom_query = if bottom_edge > sy {
                bottom_edge.saturating_sub(1)
            } else {
                sy
            };
            let raw_rs = self.row_lower_bound(sy).min(self.row_tree.len() - 1);
            let rs = raw_rs.saturating_sub(self.overscan_rows);
            let raw_re = self
                .row_lower_bound(bottom_query)
                .saturating_add(1)
                .min(self.row_tree.len());
            let re = raw_re
                .saturating_add(self.overscan_rows)
                .min(self.row_tree.len())
                .max(rs);
            let top = self.row_prefix_px(rs);
            let end_px = self.row_prefix_px(re);
            let bot = total_height_px.saturating_sub(end_px);
            (rs, re, top, bot)
        };

        let (col_start, col_end, left_spacer_px, right_spacer_px) =
            if frozen_cols >= self.columns.len() {
                (frozen_cols, frozen_cols, 0, 0)
            } else {
                let vis_w = (self.viewport_width - frozen_width_px as f64)
                    .max(0.0)
                    .ceil() as u64;
                let abs_left =
                    frozen_width_px.saturating_add(self.scroll_x.floor().max(0.0) as u64);
                let abs_right = abs_left.saturating_add(vis_w);
                let right_query = if abs_right > abs_left {
                    abs_right.saturating_sub(1)
                } else {
                    abs_left
                };
                let raw_cs = self
                    .col_lower_bound(abs_left)
                    .max(frozen_cols)
                    .min(self.columns.len() - 1);
                let cs = raw_cs.saturating_sub(self.overscan_cols).max(frozen_cols);
                let raw_ce = self
                    .col_lower_bound(right_query)
                    .saturating_add(1)
                    .max(cs)
                    .min(self.columns.len());
                let ce = raw_ce
                    .saturating_add(self.overscan_cols)
                    .min(self.columns.len())
                    .max(cs);
                let left = self.col_prefix_px(cs).saturating_sub(frozen_width_px);
                let right = total_width_px.saturating_sub(self.col_prefix_px(ce));
                (cs, ce, left, right)
            };

        DataGridViewportSlice {
            row_start,
            row_end,
            frozen_cols,
            col_start,
            col_end,
            top_spacer_px,
            bottom_spacer_px,
            left_spacer_px,
            right_spacer_px,
            total_height_px,
            total_width_px,
            frozen_width_px,
        }
    }

    /// Resizes column `col` to `new_width_px` (safely clamped to `[min_width_px, max_width_px]`)
    /// in **O(log C)** time with zero allocations.
    pub fn resize_column(&mut self, col: usize, new_width_px: u32) -> bool {
        let Some(def) = self.columns.get_mut(col) else {
            return false;
        };
        if !def.resizable {
            return false;
        }
        let lo = def.min_width_px.max(1);
        let hi = def.max_width_px.max(lo);
        let clamped = new_width_px.clamp(lo, hi);
        if def.width_px == clamped {
            return false;
        }
        def.width_px = clamped;
        let _ = self.col_tree.set_measured(col, Px16::from_px_u32(clamped));
        self.clamp_scrolls();
        true
    }

    /// Resizes body row `row` to `new_height_px` (`>= 1`) in **O(log R)** time with zero allocations.
    pub fn resize_row(&mut self, row: usize, new_height_px: u32) -> bool {
        if row >= self.row_tree.len() {
            return false;
        }
        let clamped = new_height_px.max(1);
        if self.row_height(row) == clamped {
            return false;
        }
        let updated = self.row_tree.set_measured(row, Px16::from_px_u32(clamped)).is_some();
        if updated {
            self.clamp_scrolls();
        }
        updated
    }

    /// Selects `coord`; when `extend` is `true`, preserves the current `anchor` to form a
    /// rectangular multi-cell range. Zero allocations.
    pub fn select_cell(&mut self, coord: CellCoord, extend: bool) -> Option<CellRange> {
        if self.row_count() == 0 || self.col_count() == 0 {
            return None;
        }
        let clamped = CellCoord::new(
            coord.row.min(self.row_count() - 1),
            coord.col.min(self.col_count() - 1),
        );
        let next = if extend {
            let anchor = self.selection.map_or(clamped, |s| s.anchor);
            CellRange {
                anchor,
                focus: clamped,
            }
        } else {
            CellRange::single(clamped)
        };
        self.selection = Some(next);
        Some(next)
    }

    /// Selects the entire grid `[0..row_count, 0..col_count)`. Zero allocations.
    pub fn select_all(&mut self) -> Option<CellRange> {
        if self.row_count() == 0 || self.col_count() == 0 {
            return None;
        }
        let range = CellRange {
            anchor: CellCoord::new(0, 0),
            focus: CellCoord::new(self.row_count() - 1, self.col_count() - 1),
        };
        self.selection = Some(range);
        Some(range)
    }

    /// Toggles sorting on `col`: `None -> Ascending -> Descending -> None`.
    pub fn toggle_sort(&mut self, col: usize) -> Option<DataGridSort> {
        if !self.columns.get(col).is_some_and(|c| c.sortable) {
            return self.sort;
        }
        self.sort = match self.sort {
            Some(s) if s.col == col && s.direction == TableSortDirection::Ascending => {
                Some(DataGridSort {
                    col,
                    direction: TableSortDirection::Descending,
                })
            }
            Some(s) if s.col == col && s.direction == TableSortDirection::Descending => None,
            _ => Some(DataGridSort {
                col,
                direction: TableSortDirection::Ascending,
            }),
        };
        self.sort
    }

    /// Scrolls the viewport minimally so `coord` is visible on both axes (respecting `frozen_cols`
    /// width). Stabilizes at the cell's leading edge for cells larger than the viewport without
    /// oscillating. Returns `true` when either scroll offset changed. Zero allocations.
    pub fn scroll_cell_into_view(&mut self, coord: CellCoord) -> bool {
        if coord.row >= self.row_count() || coord.col >= self.col_count() {
            return false;
        }
        let mut next_y = self.scroll_y;
        let row_top = self.row_prefix_px(coord.row) as f64;
        let row_bot = row_top + f64::from(self.row_height(coord.row));
        if row_top < next_y {
            next_y = row_top;
        } else if self.viewport_height > 0.0 && row_bot > next_y + self.viewport_height {
            next_y = (row_bot - self.viewport_height).min(row_top).max(0.0);
        }

        let mut next_x = self.scroll_x;
        if coord.col >= self.frozen_cols {
            let frozen_w = self.col_prefix_px(self.frozen_cols) as f64;
            let vis_scroll_w = (self.viewport_width - frozen_w).max(0.0);
            let col_left = self.col_prefix_px(coord.col) as f64 - frozen_w;
            let col_right = col_left + f64::from(self.col_width(coord.col));
            if col_left < next_x {
                next_x = col_left;
            } else if vis_scroll_w > 0.0 && col_right > next_x + vis_scroll_w {
                next_x = (col_right - vis_scroll_w).min(col_left).max(0.0);
            }
        }
        self.set_scroll(next_x, next_y)
    }

    /// Processes spreadsheet keyboard navigation, multi-cell `Shift` selection, and clipboard/edit
    /// shortcuts with zero allocations.
    ///
    /// Per the WAI-ARIA Grid pattern, `Tab` / `Shift+Tab` returns `None` so focus exits the grid
    /// cleanly instead of being trapped inside the widget.
    pub fn handle_key(
        &mut self,
        key: &str,
        shift: bool,
        primary_mod: bool,
    ) -> Option<DataGridAction> {
        if self.row_count() == 0 || self.col_count() == 0 {
            return None;
        }
        if primary_mod {
            if key.eq_ignore_ascii_case("a") {
                return self.select_all().map(DataGridAction::Selected);
            }
            if key.eq_ignore_ascii_case("c") {
                return self.selection.map(DataGridAction::CopyRequested);
            }
            if key.eq_ignore_ascii_case("v") {
                let focus = self.selection.map_or(CellCoord::new(0, 0), |s| s.focus);
                return Some(DataGridAction::PasteRequested(focus));
            }
        }

        let cur = self.selection.map_or(CellCoord::new(0, 0), |s| s.focus);
        let max_r = self.row_count() - 1;
        let max_c = self.col_count() - 1;
        let avg_row = (self.row_total_px() / (self.row_count() as u64).max(1)).max(1);
        let max_page = self.row_count().max(1);
        let page_rows = if self.viewport_height.is_finite() {
            ((self.viewport_height / avg_row as f64)
                .floor()
                .clamp(1.0, max_page as f64)) as usize
        } else {
            1
        };

        let target = match key {
            "ArrowUp" => Some(CellCoord::new(cur.row.saturating_sub(1), cur.col)),
            "ArrowDown" => Some(CellCoord::new(cur.row.saturating_add(1).min(max_r), cur.col)),
            "ArrowLeft" => Some(CellCoord::new(cur.row, cur.col.saturating_sub(1))),
            "ArrowRight" => Some(CellCoord::new(cur.row, cur.col.saturating_add(1).min(max_c))),
            "PageUp" => Some(CellCoord::new(cur.row.saturating_sub(page_rows), cur.col)),
            "PageDown" => Some(CellCoord::new(
                cur.row.saturating_add(page_rows).min(max_r),
                cur.col,
            )),
            "Home" if primary_mod => Some(CellCoord::new(0, 0)),
            "End" if primary_mod => Some(CellCoord::new(max_r, max_c)),
            "Home" => Some(CellCoord::new(cur.row, 0)),
            "End" => Some(CellCoord::new(cur.row, max_c)),
            "Enter" | "F2" => return Some(DataGridAction::EditRequested(cur)),
            "Escape" => return self.select_cell(cur, false).map(DataGridAction::Selected),
            _ => None,
        }?;

        if shift && self.selection.is_none() {
            self.selection = Some(CellRange::single(cur));
        }
        let range = self.select_cell(target, shift)?;
        let _ = self.scroll_cell_into_view(range.focus);
        Some(DataGridAction::Selected(range))
    }
}
