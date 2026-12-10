//! Multi-column [`GridLayout`] implementing [`crate::VirtualLayout`] with responsive columns,
//! per-item `col_span`, variable auto-measured row heights backed by [`FenwickSizeTree`],
//! O(log R) zero-allocation visibility slicing, and 2D keyboard navigation.

pub mod types;
mod virtual_layout;

pub use types::{GridColumns, GridLayoutConfig, ItemSpanProvider};

use types::MAX_GRID_COLUMNS;

use crate::fenwick::FenwickSizeTree;
use crate::layout::VirtualLayout;
use crate::px::{Px16, Px16Sum};
use crate::size_model::SizeModel;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct GridRow {
    pub first_item: usize,
    pub item_count: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ItemCell {
    pub row: u32,
    pub col_start: u16,
    pub col_span: u16,
}

/// Multi-column virtual grid layout supporting fixed & auto-fit columns, per-item `col_span`,
/// variable auto-measured row heights backed by [`FenwickSizeTree`], LTR/RTL, and 2D navigation.
#[derive(Clone, Debug)]
pub struct GridLayout {
    pub(super) config: GridLayoutConfig,
    pub(super) active_columns: usize,
    pub(super) synced_len: usize,
    /// Requested per-item column spans (empty when every item uses span `1`).
    pub(super) raw_spans: Vec<u16>,
    /// Packed row spans when `raw_spans` is non-empty.
    pub(super) rows: Vec<GridRow>,
    /// Per-item `(row, col_start, col_span)` when `raw_spans` is non-empty.
    pub(super) cells: Vec<ItemCell>,
    /// Per-row heights (each row's height is the max of its constituent items).
    pub(super) row_tree: FenwickSizeTree,
}

impl Default for GridLayout {
    fn default() -> Self {
        Self::new(GridLayoutConfig::default())
    }
}

impl GridLayout {
    /// Creates a [`GridLayout`] from `config`.
    pub fn new(config: GridLayoutConfig) -> Self {
        let initial_cols = match config.columns {
            GridColumns::Fixed(n) => n.clamp(1, MAX_GRID_COLUMNS),
            GridColumns::AutoFit { .. } => 1,
        };
        Self {
            config,
            active_columns: initial_cols,
            synced_len: 0,
            raw_spans: Vec::new(),
            rows: Vec::new(),
            cells: Vec::new(),
            row_tree: FenwickSizeTree::new(0),
        }
    }

    /// Creates a [`GridLayout`] and immediately synchronizes it with `sizes` and `viewport_cross_px16`.
    pub fn synced(config: GridLayoutConfig, sizes: &SizeModel, viewport_cross_px16: Px16) -> Self {
        let mut layout = Self::new(config);
        layout.active_columns = layout.resolve_columns(viewport_cross_px16);
        layout.sync(sizes);
        layout
    }

    /// Active layout configuration.
    #[inline(always)]
    pub const fn config(&self) -> GridLayoutConfig {
        self.config
    }

    /// Currently active column count (`>= 1`).
    #[inline(always)]
    pub const fn active_columns(&self) -> usize {
        self.active_columns
    }

    /// Number of packed rows currently tracked in the row Fenwick tree.
    #[inline(always)]
    pub fn row_count(&self) -> usize {
        self.row_tree.len()
    }

    /// Resolves the column count for `viewport_cross_px16` using `config.columns`.
    #[inline]
    pub fn resolve_columns(&self, viewport_cross_px16: Px16) -> usize {
        let avail = viewport_cross_px16
            .saturating_sub(self.config.cross_padding_start_px16)
            .saturating_sub(self.config.cross_padding_end_px16);
        self.config
            .columns
            .columns_for_width(avail, self.config.cross_gap_px16)
    }

    /// Updates `config` and resynchronizes rows with `sizes`.
    pub fn set_config(&mut self, config: GridLayoutConfig, sizes: &SizeModel) {
        self.config = config;
        if let GridColumns::Fixed(n) = config.columns {
            self.active_columns = n.clamp(1, MAX_GRID_COLUMNS);
        }
        self.sync(sizes);
    }

    /// Updates active columns for a new cross-axis viewport extent.
    ///
    /// Returns `true` if the active column count changed (triggering row repacking).
    pub fn set_columns_for_width(&mut self, viewport_cross_px16: Px16, sizes: &SizeModel) -> bool {
        let prev_cols = self.active_columns;
        let next_cols = self.resolve_columns(viewport_cross_px16);
        if next_cols == prev_cols && self.synced_len == sizes.len() {
            return false;
        }
        self.active_columns = next_cols;
        self.sync(sizes);
        next_cols != prev_cols
    }

    /// Handles a cross-axis resize while preserving the logical top anchor item's viewport offset.
    ///
    /// Returns `Some(new_scroll_px16)` when the column count changed and `anchor_index` is valid.
    pub fn resize_cross_axis(
        &mut self,
        new_viewport_cross_px16: Px16,
        sizes: &SizeModel,
        anchor_index: usize,
        anchor_edge_offset_px16: i64,
        viewport_main_px16: Px16,
    ) -> Option<Px16Sum> {
        let changed = self.set_columns_for_width(new_viewport_cross_px16, sizes);
        if !changed || anchor_index >= sizes.len() {
            return None;
        }
        let (row, _, _) = self.item_cell(anchor_index, sizes.len())?;
        let new_row_offset = self.row_offset(row, sizes);
        let desired = new_row_offset.apply_signed_delta(anchor_edge_offset_px16.saturating_neg());
        let max_scroll = self
            .total_extent(sizes)
            .saturating_sub_px16(viewport_main_px16);
        Some(desired.min(max_scroll))
    }

    /// Sets a custom column span for `index` (`1..=columns`) and repacks rows.
    pub fn set_item_span(&mut self, index: usize, span: usize, sizes: &SizeModel) {
        let len = sizes.len();
        if index >= len {
            return;
        }
        if self.raw_spans.len() < len {
            self.raw_spans.resize(len, 1);
        }
        self.raw_spans[index] = span.clamp(1, u16::MAX as usize) as u16;
        self.sync(sizes);
    }

    /// Populates per-item spans from `provider` and synchronizes row packing and heights.
    pub fn set_spans_from_provider(
        &mut self,
        provider: &dyn ItemSpanProvider,
        sizes: &SizeModel,
    ) {
        let len = sizes.len();
        self.raw_spans.clear();
        self.raw_spans.reserve(len);
        let mut any_non_unit = false;
        let cols = self.active_columns.max(1);
        for i in 0..len {
            let s = provider.col_span(i, cols).clamp(1, u16::MAX as usize) as u16;
            if s > 1 {
                any_non_unit = true;
            }
            self.raw_spans.push(s);
        }
        if !any_non_unit {
            self.raw_spans.clear();
        }
        self.sync(sizes);
    }

    /// Clears all custom column spans (returning to uniform 1-column items) and resyncs.
    pub fn clear_spans(&mut self, sizes: &SizeModel) {
        self.raw_spans.clear();
        self.rows.clear();
        self.cells.clear();
        self.sync(sizes);
    }

    /// Synchronizes row packing and per-row [`FenwickSizeTree`] heights with `sizes`.
    pub fn sync(&mut self, sizes: &SizeModel) {
        let len = sizes.len();
        let cols = self.active_columns.max(1);
        self.synced_len = len;

        if !self.raw_spans.is_empty() {
            if self.raw_spans.len() != len {
                self.raw_spans.resize(len, 1);
            }
            self.pack_spanned_rows(len, cols);
            let row_count = self.rows.len();
            self.row_tree.reset(row_count);
            for r in 0..row_count {
                self.recompute_row_height(r, sizes);
            }
        } else {
            self.rows.clear();
            self.cells.clear();
            let row_count = len.div_ceil(cols);
            self.row_tree.reset(row_count);
            for r in 0..row_count {
                self.recompute_row_height(r, sizes);
            }
        }
    }

    /// Updates only the single row containing `index` in **O(C + log R)** with **zero heap
    /// allocations** after an item's measured size changes.
    pub fn on_item_measured(&mut self, index: usize, sizes: &SizeModel) {
        let len = sizes.len();
        if index >= len {
            return;
        }
        if self.synced_len != len {
            self.sync(sizes);
            return;
        }
        if let Some((row, _, _)) = self.item_cell(index, len) {
            self.recompute_row_height(row, sizes);
        }
    }

    /// Returns `(row, col_start, col_span)` for `index` in O(1).
    #[inline]
    pub fn item_cell(&self, index: usize, len: usize) -> Option<(usize, usize, usize)> {
        if index >= len {
            return None;
        }
        if self.has_synced_spans(len) {
            let c = self.cells[index];
            Some((c.row as usize, c.col_start as usize, c.col_span as usize))
        } else {
            let cols = self.active_columns.max(1);
            Some((index / cols, index % cols, 1))
        }
    }

    /// Returns the `[start..end)` item index range belonging to `row` in O(1).
    #[inline]
    pub fn row_item_range(&self, row: usize, len: usize) -> (usize, usize) {
        if self.has_synced_spans(len) {
            if let Some(r) = self.rows.get(row) {
                let start = r.first_item.min(len);
                let end = start.saturating_add(r.item_count as usize).min(len);
                return (start, end);
            }
            return (len, len);
        }
        let cols = self.active_columns.max(1);
        let start = row.saturating_mul(cols).min(len);
        let end = start.saturating_add(cols).min(len);
        (start, end)
    }

    /// Effective main-axis height of `row` in O(1).
    #[inline]
    pub fn row_height(&self, row: usize, sizes: &SizeModel) -> Px16 {
        if self.is_tree_synced(sizes.len()) {
            self.row_tree.size_of(row, sizes.default_estimate())
        } else {
            self.compute_row_max_direct(row, sizes)
        }
    }

    /// Logical main-axis start offset of `row` (including `padding_start` and `main_gap`) in O(log R).
    #[inline]
    pub fn row_offset(&self, row: usize, sizes: &SizeModel) -> Px16Sum {
        let gap_sum = (row as u64).saturating_mul(u64::from(self.config.main_gap_px16.raw()));
        let pad = Px16Sum::from_px16(self.config.padding_start_px16);
        if self.is_tree_synced(sizes.len()) {
            pad.saturating_add(self.row_tree.offset_of(row, sizes.default_estimate()))
                .saturating_add(Px16Sum(gap_sum))
        } else {
            let est = u64::from(sizes.default_estimate().raw());
            pad.saturating_add(Px16Sum((row as u64).saturating_mul(est)))
                .saturating_add(Px16Sum(gap_sum))
        }
    }

    #[inline(always)]
    pub(super) fn has_synced_spans(&self, len: usize) -> bool {
        !self.raw_spans.is_empty() && self.cells.len() == len
    }

    #[inline]
    pub(super) fn is_tree_synced(&self, len: usize) -> bool {
        self.synced_len == len
            && if !self.raw_spans.is_empty() {
                self.cells.len() == len && self.row_tree.len() == self.rows.len()
            } else {
                self.row_tree.len() == len.div_ceil(self.active_columns.max(1))
            }
    }

    #[inline]
    pub(super) fn effective_row_count(&self, len: usize) -> usize {
        if self.has_synced_spans(len) {
            self.rows.len()
        } else {
            len.div_ceil(self.active_columns.max(1))
        }
    }

    fn pack_spanned_rows(&mut self, len: usize, cols: usize) {
        self.rows.clear();
        self.cells.clear();
        self.cells.reserve(len);

        let mut col_cursor = 0usize;
        let mut row_first = 0usize;
        let mut row_idx = 0usize;

        for i in 0..len {
            let span = (self.raw_spans[i] as usize).clamp(1, cols);
            if col_cursor > 0 && col_cursor + span > cols {
                self.rows.push(GridRow {
                    first_item: row_first,
                    item_count: (i - row_first) as u32,
                });
                row_idx += 1;
                row_first = i;
                col_cursor = 0;
            }
            self.cells.push(ItemCell {
                row: row_idx as u32,
                col_start: col_cursor as u16,
                col_span: span as u16,
            });
            col_cursor += span;
            if col_cursor == cols {
                self.rows.push(GridRow {
                    first_item: row_first,
                    item_count: (i + 1 - row_first) as u32,
                });
                row_idx += 1;
                row_first = i + 1;
                col_cursor = 0;
            }
        }
        if col_cursor > 0 {
            self.rows.push(GridRow {
                first_item: row_first,
                item_count: (len - row_first) as u32,
            });
        }
    }

    #[inline]
    pub(super) fn compute_row_max_direct(&self, row: usize, sizes: &SizeModel) -> Px16 {
        let (start, end) = self.row_item_range(row, sizes.len());
        let mut max_h = Px16::ZERO;
        for i in start..end {
            max_h = max_h.max(sizes.size_of(i));
        }
        max_h
    }

    #[inline]
    fn recompute_row_height(&mut self, row: usize, sizes: &SizeModel) {
        if row >= self.row_tree.len() {
            return;
        }
        let (start, end) = self.row_item_range(row, sizes.len());
        let def = sizes.default_estimate();
        let mut any_default_unmeasured = false;
        let mut max_explicit = Px16::ZERO;
        for i in start..end {
            let s = sizes.size_of(i);
            if !sizes.is_measured(i) && s == def {
                any_default_unmeasured = true;
            } else {
                max_explicit = max_explicit.max(s);
            }
        }
        if any_default_unmeasured && max_explicit <= def {
            self.row_tree.clear_measured(row);
        } else {
            let max_h = if any_default_unmeasured {
                max_explicit.max(def)
            } else {
                max_explicit
            };
            self.row_tree.set_measured(row, max_h);
        }
    }

    #[inline]
    pub(super) fn row_at_offset(&self, offset_px16: Px16Sum, sizes: &SizeModel) -> usize {
        let len = sizes.len();
        let num_rows = self.effective_row_count(len);
        if num_rows == 0 {
            return 0;
        }
        let after_pad = offset_px16.saturating_sub_px16(self.config.padding_start_px16);
        let est = sizes.default_estimate();
        let gap = self.config.main_gap_px16;
        if self.is_tree_synced(len) {
            let (r, _) = self.row_tree.lower_bound_with_gap(after_pad, est, gap);
            r.min(num_rows - 1)
        } else {
            let stride = u64::from(est.raw()).saturating_add(u64::from(gap.raw())).max(1);
            usize::try_from(after_pad.raw() / stride)
                .unwrap_or(usize::MAX)
                .min(num_rows - 1)
        }
    }

    pub(super) fn item_in_row_for_col(
        &self,
        row: usize,
        target_col: usize,
        len: usize,
    ) -> Option<usize> {
        let (start, end) = self.row_item_range(row, len);
        if start >= end {
            return None;
        }
        if !self.has_synced_spans(len) {
            let idx = start + target_col;
            return Some(idx.min(end - 1));
        }
        for i in start..end {
            let cell = self.cells[i];
            let c0 = cell.col_start as usize;
            let c1 = c0 + cell.col_span as usize;
            if target_col >= c0 && target_col < c1 {
                return Some(i);
            }
        }
        Some(end - 1)
    }
}
