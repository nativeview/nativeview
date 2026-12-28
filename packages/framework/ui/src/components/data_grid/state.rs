//! Dual-axis virtualized spreadsheet grid state machine ([`DataGridState`]) unified onto
//! [`Grid2DLayout`] for **O(log R + log C)** zero-allocation viewport slicing, frozen leading
//! rows and columns, auto-measured variable row heights, rectangular multi-cell range selection,
//! column resizing, sorting, and keyboard navigation.
//!
//! ## Precision note
//!
//! Geometry is stored in sub-pixel `Px16`/`Px16Sum` units inside [`Grid2DLayout`] and exposed in
//! whole `u64` pixels via [`DataGridViewportSlice`]. When rendered into `f32` layout coordinates by
//! [`super::DataGrid`], pixel offsets remain exact up to `2^24 = 16,777,216` px (~524k rows at
//! 32 px height).

use nativeview_accessibility::TableSortDirection;
use nativeview_virtual_list::{
    Grid2DConfig, Grid2DLayout, PX16_SCALE, Px16, Px16Sum, ScrollAlign, Viewport2D,
};

pub use super::types::{
    CellCoord, CellRange, DEFAULT_DATA_GRID_COL_WIDTH, DEFAULT_DATA_GRID_ROW_HEIGHT,
    DataGridAction, DataGridColumn, DataGridSort, DataGridViewportSlice, MAX_DATA_GRID_COL_WIDTH,
    MIN_DATA_GRID_COL_WIDTH,
};

/// Dual-axis virtualized grid state backed by [`Grid2DLayout`].
#[derive(Debug, Clone)]
pub struct DataGridState {
    layout: Grid2DLayout,
    columns: Vec<DataGridColumn>,
    default_col_widths: Vec<u32>,
    auto_measure_rows: bool,
    has_custom_row_heights: bool,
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
    if v.is_finite() { v.max(0.0) } else { 0.0 }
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
        let mut layout = Grid2DLayout::new(
            row_count,
            columns.len(),
            Grid2DConfig {
                default_row_height_px16: Px16::from_px_u32(rh),
                default_col_width_px16: Px16::from_px_u32(DEFAULT_DATA_GRID_COL_WIDTH),
                ..Grid2DConfig::default()
            },
        );
        for (i, col) in columns.iter().enumerate() {
            let _ = layout.set_col_width(i, Px16::from_px_u32(col.width_px));
        }
        let default_col_widths: Vec<u32> = columns.iter().map(|c| c.width_px).collect();
        Self {
            layout,
            columns,
            default_col_widths,
            auto_measure_rows: false,
            has_custom_row_heights: false,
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
        self.layout.reset_rows(heights.len());
        for (i, h) in heights.into_iter().enumerate() {
            let _ = self.layout.set_row_height(i, Px16::from_px_u32(h.max(1)));
        }
        self.has_custom_row_heights = true;
        let fr = self.layout.frozen_rows();
        let fc = self.layout.frozen_cols();
        self.layout.set_frozen(fr, fc);
        self.clamp_scrolls();
        self.clamp_selection();
        self
    }

    /// Pins the leading `count` data rows below the sticky header during vertical scrolling.
    pub fn with_frozen_rows(mut self, count: usize) -> Self {
        self.set_frozen_rows(count);
        self
    }

    /// Pins the leading `count` columns so they remain visible during horizontal scrolling.
    pub fn with_frozen_cols(mut self, count: usize) -> Self {
        self.set_frozen_cols(count);
        self
    }

    /// Enables or disables live auto-measurement of variable data row heights.
    #[inline]
    pub const fn with_auto_measure_rows(mut self, enabled: bool) -> Self {
        self.auto_measure_rows = enabled;
        self
    }

    /// Configures `(overscan_rows, overscan_cols)` rendered beyond the viewport on each axis.
    #[inline]
    pub const fn with_overscan(mut self, rows: usize, cols: usize) -> Self {
        self.overscan_rows = rows;
        self.overscan_cols = cols;
        self
    }

    /// Updates the frozen leading data row count (clamped to `<= row_count()`).
    pub fn set_frozen_rows(&mut self, count: usize) {
        let fr = count.min(self.row_count());
        let fc = self.layout.frozen_cols();
        self.layout.set_frozen(fr, fc);
        self.clamp_scrolls();
    }

    /// Updates the frozen leading column count (clamped to `<= col_count()`).
    pub fn set_frozen_cols(&mut self, count: usize) {
        let fr = self.layout.frozen_rows();
        let fc = count.min(self.col_count());
        self.layout.set_frozen(fr, fc);
        self.clamp_scrolls();
    }

    /// Number of body rows.
    #[inline]
    pub fn row_count(&self) -> usize {
        self.layout.row_count()
    }

    /// Number of columns.
    #[inline]
    pub fn col_count(&self) -> usize {
        self.columns.len()
    }

    /// Number of frozen leading data rows.
    #[inline]
    pub fn frozen_rows(&self) -> usize {
        self.layout.frozen_rows()
    }

    /// Total height of frozen leading data rows in logical pixels.
    #[inline]
    pub fn frozen_rows_height_px(&self) -> u64 {
        self.layout.frozen_rows_extent().raw() / u64::from(PX16_SCALE)
    }

    /// Number of frozen leading columns.
    #[inline]
    pub fn frozen_cols(&self) -> usize {
        self.layout.frozen_cols()
    }

    /// Whether live row auto-measurement is enabled.
    #[inline]
    pub const fn auto_measure_rows(&self) -> bool {
        self.auto_measure_rows
    }

    /// Slice of column definitions.
    #[inline]
    pub fn columns(&self) -> &[DataGridColumn] {
        &self.columns
    }

    /// Width of column `col` in logical pixels.
    #[inline]
    pub fn col_width(&self, col: usize) -> u32 {
        if col >= self.layout.col_count() {
            0
        } else {
            self.layout.col_width(col).raw() / PX16_SCALE
        }
    }

    /// Height of row `row` in logical pixels.
    #[inline]
    pub fn row_height(&self, row: usize) -> u32 {
        if row >= self.layout.row_count() {
            0
        } else {
            self.layout.row_height(row).raw() / PX16_SCALE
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

    #[inline]
    pub(super) fn default_row_height_px(&self) -> u32 {
        self.layout.config().default_row_height_px16.raw() / PX16_SCALE
    }

    #[inline]
    pub(super) const fn overscan(&self) -> (usize, usize) {
        (self.overscan_rows, self.overscan_cols)
    }

    #[inline]
    pub(super) const fn viewport_size(&self) -> (f64, f64) {
        (self.viewport_width, self.viewport_height)
    }

    #[inline]
    pub(super) const fn has_custom_row_heights(&self) -> bool {
        self.has_custom_row_heights
    }

    #[inline]
    pub(super) const fn layout(&self) -> &Grid2DLayout {
        &self.layout
    }

    #[inline]
    fn row_total_px(&self) -> u64 {
        self.layout.total_height().raw() / u64::from(PX16_SCALE)
    }

    #[inline]
    fn col_total_px(&self) -> u64 {
        self.layout.total_width().raw() / u64::from(PX16_SCALE)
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

    /// Computes the exact dual-axis visible window and spacers via [`Grid2DLayout::compute_window`]
    /// in **O(log R + log C)** time with zero heap allocations.
    pub fn visible_slice(&self) -> DataGridViewportSlice {
        let vp = Viewport2D::new(
            Px16Sum::from_f64(self.scroll_x),
            Px16Sum::from_f64(self.scroll_y),
            Px16::from_f64(self.viewport_width),
            Px16::from_f64(self.viewport_height),
            self.overscan_rows,
            self.overscan_cols,
        );
        let win = self.layout.compute_window(&vp);
        let scale = u64::from(PX16_SCALE);
        let frozen_rows_height_px = win.frozen_rows_extent_px16.raw() / scale;
        let frozen_width_px = win.frozen_cols_extent_px16.raw() / scale;
        let top_spacer_px = win
            .rows
            .leading_spacer_px16
            .saturating_sub(win.frozen_rows_extent_px16)
            .raw()
            / scale;
        let left_spacer_px = win
            .cols
            .leading_spacer_px16
            .saturating_sub(win.frozen_cols_extent_px16)
            .raw()
            / scale;

        DataGridViewportSlice {
            frozen_rows: win.frozen_rows,
            row_start: win.rows.start_index,
            row_end: win.rows.end_index,
            frozen_cols: win.frozen_cols,
            col_start: win.cols.start_index,
            col_end: win.cols.end_index,
            top_spacer_px,
            bottom_spacer_px: win.rows.trailing_spacer_px16.raw() / scale,
            left_spacer_px,
            right_spacer_px: win.cols.trailing_spacer_px16.raw() / scale,
            total_height_px: win.rows.total_extent_px16.raw() / scale,
            total_width_px: win.cols.total_extent_px16.raw() / scale,
            frozen_rows_height_px,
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
        let _ = self.layout.set_col_width(col, Px16::from_px_u32(clamped));
        self.clamp_scrolls();
        true
    }

    /// Resets column `col` to its natural/initial width in **O(log C)** time with zero
    /// allocations (used on resize handle double-click).
    pub fn reset_column_width(&mut self, col: usize) -> bool {
        let Some(&default_w) = self.default_col_widths.get(col) else {
            return false;
        };
        self.resize_column(col, default_w)
    }

    /// Resizes body row `row` to `new_height_px` (`>= 1`) in **O(log R)** time with zero allocations.
    pub fn resize_row(&mut self, row: usize, new_height_px: u32) -> bool {
        if row >= self.layout.row_count() {
            return false;
        }
        let clamped = new_height_px.max(1);
        if self.row_height(row) == clamped {
            return false;
        }
        let updated = self
            .layout
            .set_row_height(row, Px16::from_px_u32(clamped))
            .is_some();
        if updated {
            self.has_custom_row_heights = true;
            self.clamp_scrolls();
        }
        updated
    }

    /// Records a live measured height for body `row` in **O(log R)** with hysteresis and zero
    /// allocations, rounding up to whole pixels so exact `u64` spacer conservation holds.
    pub fn record_measured_row_height(&mut self, row: usize, height_px: f32) -> bool {
        if row >= self.layout.row_count() || !height_px.is_finite() || height_px <= 0.0 {
            return false;
        }
        let cur = self.layout.row_height(row);
        let measured = Px16::from_f32_item(height_px);
        if measured.abs_diff(cur).raw() <= Px16::HYSTERESIS.raw() {
            return false;
        }
        let next_px = height_px.ceil().clamp(1.0, (u32::MAX / PX16_SCALE) as f32) as u32;
        let next = Px16::from_px_u32(next_px);
        if next == cur {
            return false;
        }
        if self.layout.set_row_height(row, next).is_some() {
            self.has_custom_row_heights = true;
            self.clamp_scrolls();
            true
        } else {
            false
        }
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

    /// Scrolls the viewport minimally so `coord` is visible on both axes (respecting both
    /// `frozen_rows` and `frozen_cols`). Stabilizes at the cell's leading edge for cells larger
    /// than the viewport without oscillating. Returns `true` when either scroll offset changed.
    /// Zero allocations.
    pub fn scroll_cell_into_view(&mut self, coord: CellCoord) -> bool {
        let Some((tx, ty)) = self.layout.scroll_target_for_cell(
            coord.row,
            coord.col,
            ScrollAlign::Nearest,
            ScrollAlign::Nearest,
            Px16::from_f64(self.viewport_width),
            Px16::from_f64(self.viewport_height),
            Px16Sum::from_f64(self.scroll_x),
            Px16Sum::from_f64(self.scroll_y),
        ) else {
            return false;
        };
        self.set_scroll(tx.to_f64(), ty.to_f64())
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
        let eff_vp_h = (self.viewport_height - self.frozen_rows_height_px() as f64).max(0.0);
        let page_rows = if eff_vp_h.is_finite() {
            ((eff_vp_h / avg_row as f64)
                .floor()
                .clamp(1.0, max_page as f64)) as usize
        } else {
            1
        };

        let target = match key {
            "ArrowUp" => Some(CellCoord::new(cur.row.saturating_sub(1), cur.col)),
            "ArrowDown" => Some(CellCoord::new(
                cur.row.saturating_add(1).min(max_r),
                cur.col,
            )),
            "ArrowLeft" => Some(CellCoord::new(cur.row, cur.col.saturating_sub(1))),
            "ArrowRight" => Some(CellCoord::new(
                cur.row,
                cur.col.saturating_add(1).min(max_c),
            )),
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
