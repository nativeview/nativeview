//! Copyable reactive controller [`DataGridHandle`] and [`use_data_grid`] hook with fine-grained
//! revision signals (`viewport_rev`, `selection_rev`, `layout_rev`, `sort_rev`, `scroll_seq`).

use nativeview_reactive::{Signal, StoredValue, batch};

use super::state::DataGridState;
use super::types::{
    CellCoord, CellRange, DataGridAction, DataGridColumn, DataGridSort, DataGridViewportSlice,
};

/// Copyable reactive handle owning a [`DataGridState`] with separated fine-grained revision
/// signals (`viewport_rev`, `selection_rev`, `layout_rev`, `sort_rev`, `scroll_seq`) so sorting
/// never re-styles body cells and programmatic geometry/scroll mutations stay synchronized with
/// the underlying [`nativeview_virtual_list::VirtualGrid2DController`].
#[derive(Clone, Copy)]
pub struct DataGridHandle {
    state: StoredValue<DataGridState>,
    viewport_rev: Signal<u64>,
    selection_rev: Signal<u64>,
    layout_rev: Signal<u64>,
    sort_rev: Signal<u64>,
    scroll_seq: Signal<u32>,
    scroll_sync_rev: Signal<u64>,
    viewport_sync_rev: Signal<u64>,
    pending_row_heights: StoredValue<Vec<(usize, u32)>>,
    attached_views: StoredValue<usize>,
}

/// Allocates a scope-owned [`DataGridHandle`] initialized from `initial`.
pub fn use_data_grid(initial: DataGridState) -> DataGridHandle {
    DataGridHandle {
        state: StoredValue::new(initial),
        viewport_rev: Signal::new(0),
        selection_rev: Signal::new(0),
        layout_rev: Signal::new(0),
        sort_rev: Signal::new(0),
        scroll_seq: Signal::new(0),
        scroll_sync_rev: Signal::new(0),
        viewport_sync_rev: Signal::new(0),
        pending_row_heights: StoredValue::new(Vec::new()),
        attached_views: StoredValue::new(0),
    }
}

#[inline]
fn scroll_changed(prev_x: f64, prev_y: f64, state: &DataGridState) -> bool {
    (state.scroll_x() - prev_x).abs() > 1e-4 || (state.scroll_y() - prev_y).abs() > 1e-4
}

impl DataGridHandle {
    #[inline]
    pub(super) fn with_state<Out>(&self, f: impl FnOnce(&DataGridState) -> Out) -> Out {
        self.state.with(f)
    }

    #[inline]
    pub(super) fn with_state_mut<Out>(&self, f: impl FnOnce(&mut DataGridState) -> Out) -> Out {
        self.state.with_mut(f)
    }

    fn bump_viewport(&self) {
        self.viewport_rev
            .set(self.viewport_rev.peek().wrapping_add(1));
    }

    fn bump_selection(&self) {
        self.selection_rev
            .set(self.selection_rev.peek().wrapping_add(1));
    }

    fn bump_layout(&self, scroll_clamped: bool) {
        batch(|| {
            self.layout_rev.set(self.layout_rev.peek().wrapping_add(1));
            self.viewport_rev
                .set(self.viewport_rev.peek().wrapping_add(1));
            if scroll_clamped {
                self.bump_scroll_seq();
            }
        });
    }

    fn bump_sort(&self) {
        self.sort_rev.set(self.sort_rev.peek().wrapping_add(1));
    }

    fn bump_scroll_seq(&self) {
        let next = self.scroll_seq.peek().wrapping_add(1).max(1);
        self.scroll_seq.set(next);
        self.scroll_sync_rev
            .set(self.scroll_sync_rev.peek().wrapping_add(1));
    }

    /// Revision signal bumped on scroll/viewport/layout window changes.
    #[inline]
    pub fn viewport_rev_signal(&self) -> Signal<u64> {
        self.viewport_rev
    }

    /// Revision signal bumped on cell/range selection changes.
    #[inline]
    pub fn selection_rev_signal(&self) -> Signal<u64> {
        self.selection_rev
    }

    /// Revision signal bumped on column/row geometry or frozen-band layout changes.
    #[inline]
    pub fn layout_rev_signal(&self) -> Signal<u64> {
        self.layout_rev
    }

    /// Revision signal bumped ONLY when active column sort changes (never re-styles body cells).
    #[inline]
    pub fn sort_rev_signal(&self) -> Signal<u64> {
        self.sort_rev
    }

    /// Monotonic programmatic scroll request sequence counter.
    #[inline]
    pub fn scroll_seq_signal(&self) -> Signal<u32> {
        self.scroll_seq
    }

    #[inline]
    pub(super) fn scroll_sync_rev_signal(&self) -> Signal<u64> {
        self.scroll_sync_rev
    }

    #[inline]
    pub(super) fn viewport_sync_rev_signal(&self) -> Signal<u64> {
        self.viewport_sync_rev
    }

    #[inline]
    pub(super) fn attach_view(&self) {
        self.attached_views.with_mut(|n| *n = n.saturating_add(1));
        self.pending_row_heights.with_mut(Vec::clear);
    }

    #[inline]
    pub(super) fn detach_view(&self) {
        let mut remaining = 0usize;
        let _ = self.attached_views.try_write(|n| {
            *n = n.saturating_sub(1);
            remaining = *n;
        });
        if remaining == 0 {
            let _ = self.pending_row_heights.try_write(Vec::clear);
        }
    }

    #[inline]
    fn queue_row_height(&self, row: usize, height: u32) {
        if self.attached_views.with(|n| *n == 0) {
            return;
        }
        self.pending_row_heights.with_mut(|pending| {
            if let Some(last) = pending.last_mut()
                && last.0 == row
            {
                last.1 = height;
            } else {
                pending.push((row, height));
            }
        });
    }

    #[inline]
    pub(super) fn drain_pending_row_heights(&self, mut f: impl FnMut(usize, u32)) {
        self.pending_row_heights.with_mut(|pending| {
            for (row, height) in pending.drain(..) {
                f(row, height);
            }
        });
    }

    /// Returns the current [`DataGridViewportSlice`].
    pub fn visible_slice(&self) -> DataGridViewportSlice {
        self.with_state(DataGridState::visible_slice)
    }

    /// Returns the active [`CellRange`] selection, if any.
    pub fn selection(&self) -> Option<CellRange> {
        self.with_state(DataGridState::selection)
    }

    /// Returns the active [`DataGridSort`], if any.
    pub fn sort(&self) -> Option<DataGridSort> {
        self.with_state(DataGridState::sort)
    }

    /// Returns `(row_count, col_count)`.
    pub fn dimensions(&self) -> (usize, usize) {
        self.with_state(|s| (s.row_count(), s.col_count()))
    }

    /// Returns the number of frozen leading data rows.
    pub fn frozen_rows(&self) -> usize {
        self.with_state(DataGridState::frozen_rows)
    }

    /// Returns total height of frozen leading data rows in logical pixels.
    pub fn frozen_rows_height_px(&self) -> u64 {
        self.with_state(DataGridState::frozen_rows_height_px)
    }

    /// Returns the number of frozen leading columns.
    pub fn frozen_cols(&self) -> usize {
        self.with_state(DataGridState::frozen_cols)
    }

    /// Returns whether live auto-measurement of data row heights is enabled.
    pub fn auto_measure_rows(&self) -> bool {
        self.with_state(DataGridState::auto_measure_rows)
    }

    /// Returns column `col`'s width in logical pixels.
    pub fn col_width(&self, col: usize) -> u32 {
        self.with_state(|s| s.col_width(col))
    }

    /// Returns row `row`'s height in logical pixels.
    pub fn row_height(&self, row: usize) -> u32 {
        self.with_state(|s| s.row_height(row))
    }

    pub(super) fn column_meta(&self, col: usize) -> Option<DataGridColumn> {
        self.with_state(|s| s.columns().get(col).cloned())
    }

    /// Programmatically updates `(scroll_x, scroll_y)` and syncs the underlying virtual grid.
    pub fn set_scroll(&self, scroll_x: f64, scroll_y: f64) -> bool {
        let changed = self.with_state_mut(|s| s.set_scroll(scroll_x, scroll_y));
        if changed {
            batch(|| {
                self.bump_viewport();
                self.scroll_sync_rev
                    .set(self.scroll_sync_rev.peek().wrapping_add(1));
            });
        }
        changed
    }

    /// Updates `(scroll_x, scroll_y)` from host scroll events without echoing a scroll command.
    pub(super) fn set_scroll_from_host(&self, scroll_x: f64, scroll_y: f64) -> bool {
        let changed = self.with_state_mut(|s| s.set_scroll(scroll_x, scroll_y));
        if changed {
            self.bump_viewport();
        }
        changed
    }

    /// Programmatically updates `(viewport_width, viewport_height)`, syncing native scroll if
    /// clamping occurred.
    pub fn set_viewport(&self, width: f64, height: f64) -> bool {
        let (changed, clamped) = self.with_state_mut(|s| {
            let (px, py) = (s.scroll_x(), s.scroll_y());
            let c = s.set_viewport(width, height);
            (c, scroll_changed(px, py, s))
        });
        if changed {
            batch(|| {
                self.bump_viewport();
                self.viewport_sync_rev
                    .set(self.viewport_sync_rev.peek().wrapping_add(1));
                if clamped {
                    self.bump_scroll_seq();
                }
            });
        }
        changed
    }

    /// Updates `(viewport_width, viewport_height)` from host resize events without echoing back.
    pub(super) fn set_viewport_from_host(&self, width: f64, height: f64) -> bool {
        let changed = self.with_state_mut(|s| s.set_viewport(width, height));
        if changed {
            self.bump_viewport();
        }
        changed
    }

    /// Selects `coord` (extending the rectangular range when `extend == true`).
    pub fn select_cell(&self, coord: CellCoord, extend: bool) -> Option<CellRange> {
        let res = self.with_state_mut(|s| s.select_cell(coord, extend));
        if res.is_some() {
            self.bump_selection();
        }
        res
    }

    /// Selects the entire grid `[0..row_count, 0..col_count)`.
    pub fn select_all(&self) -> Option<CellRange> {
        let res = self.with_state_mut(DataGridState::select_all);
        if res.is_some() {
            self.bump_selection();
        }
        res
    }

    /// Scrolls the viewport minimally so `coord` is visible on both axes, bumping `scroll_seq`.
    pub fn scroll_cell_into_view(&self, coord: CellCoord) -> bool {
        let moved = self.with_state_mut(|s| s.scroll_cell_into_view(coord));
        if moved {
            batch(|| {
                self.bump_viewport();
                self.bump_scroll_seq();
            });
        }
        moved
    }

    fn mutate_column(&self, f: impl FnOnce(&mut DataGridState) -> bool) -> bool {
        let (changed, clamped) = self.with_state_mut(|s| {
            let (px, py) = (s.scroll_x(), s.scroll_y());
            let c = f(s);
            (c, scroll_changed(px, py, s))
        });
        if changed {
            self.bump_layout(clamped);
        }
        changed
    }

    /// Resizes column `col` to `width_px`, syncing native scroll if clamping occurred.
    pub fn resize_column(&self, col: usize, width_px: u32) -> bool {
        self.mutate_column(|s| s.resize_column(col, width_px))
    }

    /// Resets column `col` to its natural/default width (double-click resize reset).
    pub fn reset_column_width(&self, col: usize) -> bool {
        self.mutate_column(|s| s.reset_column_width(col))
    }

    /// Resizes body row `row` to `height_px`, syncing native scroll if clamping occurred.
    pub fn resize_row(&self, row: usize, height_px: u32) -> bool {
        let (changed, clamped, actual) = self.with_state_mut(|s| {
            let (px, py) = (s.scroll_x(), s.scroll_y());
            let c = s.resize_row(row, height_px);
            (c, scroll_changed(px, py, s), s.row_height(row))
        });
        if changed {
            self.queue_row_height(row, actual);
            self.bump_layout(clamped);
        }
        changed
    }

    /// Records a measured row height programmatically and updates layout geometry.
    pub fn record_measured_row_height(&self, row: usize, height_px: f32) -> bool {
        let (changed, clamped, actual) = self.with_state_mut(|s| {
            let (px, py) = (s.scroll_x(), s.scroll_y());
            let c = s.record_measured_row_height(row, height_px);
            (c, scroll_changed(px, py, s), s.row_height(row))
        });
        if changed {
            self.queue_row_height(row, actual);
            self.bump_layout(clamped);
        }
        changed
    }

    /// Records a measured row height reported by `VirtualGrid2D::on_row_measured` without re-syncing
    /// back into the virtual grid controller.
    pub(super) fn sync_measured_row_height(&self, row: usize, height_px: f32) -> bool {
        let changed = self.with_state_mut(|s| s.record_measured_row_height(row, height_px));
        if changed {
            self.bump_viewport();
        }
        changed
    }

    /// Updates the number of frozen leading data rows, syncing native scroll if clamping occurred.
    pub fn set_frozen_rows(&self, count: usize) {
        let (changed, clamped) = self.with_state_mut(|s| {
            let prev = s.frozen_rows();
            let (px, py) = (s.scroll_x(), s.scroll_y());
            s.set_frozen_rows(count);
            (s.frozen_rows() != prev, scroll_changed(px, py, s))
        });
        if changed || clamped {
            self.bump_layout(clamped);
        }
    }

    /// Updates the number of frozen leading columns, syncing native scroll if clamping occurred.
    pub fn set_frozen_cols(&self, count: usize) {
        let (changed, clamped) = self.with_state_mut(|s| {
            let prev = s.frozen_cols();
            let (px, py) = (s.scroll_x(), s.scroll_y());
            s.set_frozen_cols(count);
            (s.frozen_cols() != prev, scroll_changed(px, py, s))
        });
        if changed || clamped {
            self.bump_layout(clamped);
        }
    }

    /// Toggles sort on `col` when sortable, bumping `sort_rev` ONLY if sort actually changed.
    pub fn toggle_sort(&self, col: usize) -> Option<DataGridSort> {
        let (next, changed) = self.with_state_mut(|s| {
            let prev = s.sort();
            let next = s.toggle_sort(col);
            (next, next != prev)
        });
        if changed {
            self.bump_sort();
        }
        next
    }

    /// Handles a keyboard navigation / clipboard shortcut and syncs programmatic scroll when needed.
    pub fn handle_key(&self, key: &str, shift: bool, primary_mod: bool) -> Option<DataGridAction> {
        let (action, scrolled) = self.with_state_mut(|s| {
            let (px, py) = (s.scroll_x(), s.scroll_y());
            let act = s.handle_key(key, shift, primary_mod);
            (act, scroll_changed(px, py, s))
        });
        if matches!(action, Some(DataGridAction::Selected(_))) {
            self.bump_selection();
        }
        if scrolled {
            batch(|| {
                self.bump_viewport();
                self.bump_scroll_seq();
            });
        }
        action
    }
}
