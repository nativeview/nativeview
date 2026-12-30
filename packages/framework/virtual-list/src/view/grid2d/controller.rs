//! Reactive [`VirtualGrid2DController`] and [`Grid2DControllerConfig`] for [`super::VirtualGrid2D`].

use core::ops::Range;

use nativeview_reactive::{LocalSignal, ReadSignal, Signal, StoredValue, untrack};
use nativeview_view::PostDispatchHookId;

use crate::anchor::UserScrollState;
use crate::layout::{
    CellCoord, Grid2DConfig, Grid2DLayout, InlineDirection, NavDirection, PlacedCell,
    ScrollAlign,
};
use crate::px::{Px16, Px16Sum};
use crate::recycle::SlotId;
use crate::view::hold::PlacedSpan;
use crate::view::engine::types::{ScrollCommand, sanitize_nonneg_f64, step_clock};
use crate::view::grid2d::engine::{CellBand, CellSignals, Grid2DEngine, Grid2DSignals};
use crate::view::rendering::{RowContent, ScrollEdge};

/// Configuration for [`VirtualGrid2DController::new`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid2DControllerConfig {
    /// Total number of rows.
    pub row_count: usize,
    /// Total number of columns.
    pub col_count: usize,
    /// Default height for unmeasured rows in logical pixels (default `36.0`).
    pub default_row_height: f32,
    /// Default width for unmeasured columns in logical pixels (default `120.0`).
    pub default_col_width: f32,
    /// Vertical gap between consecutive rows in logical pixels.
    pub row_gap: f32,
    /// Horizontal gap between consecutive columns in logical pixels.
    pub col_gap: f32,
    /// Top padding before row `0` in logical pixels.
    pub padding_top: f32,
    /// Bottom padding after the last row in logical pixels.
    pub padding_bottom: f32,
    /// Left padding before column `0` in logical pixels.
    pub padding_left: f32,
    /// Right padding after the last column in logical pixels.
    pub padding_right: f32,
    /// Number of leading rows pinned at the top edge.
    pub frozen_rows: usize,
    /// Number of leading columns pinned at the leading edge.
    pub frozen_cols: usize,
    /// Extra scrollable rows mounted before and after the visible band (default `2`).
    pub overscan_rows: usize,
    /// Extra scrollable columns mounted before and after the visible band (default `2`).
    pub overscan_cols: usize,
    /// Inline layout direction (`Ltr` default or `Rtl`).
    pub direction: InlineDirection,
    /// What a row shows until its content is mounted (see [`RowContent`] for the platform default).
    pub row_content: RowContent,
    /// What happens when the browser scrolls past the placed rows.
    pub scroll_edge: ScrollEdge,
}

impl Default for Grid2DControllerConfig {
    fn default() -> Self {
        Self {
            row_count: 0,
            col_count: 0,
            default_row_height: 36.0,
            default_col_width: 120.0,
            row_gap: 0.0,
            col_gap: 0.0,
            padding_top: 0.0,
            padding_bottom: 0.0,
            padding_left: 0.0,
            padding_right: 0.0,
            frozen_rows: 0,
            frozen_cols: 0,
            overscan_rows: 2,
            overscan_cols: 2,
            direction: InlineDirection::Ltr,
            row_content: RowContent::default(),
            scroll_edge: ScrollEdge::default(),
        }
    }
}

impl Grid2DControllerConfig {
    pub(crate) fn to_layout_config(self) -> Grid2DConfig {
        Grid2DConfig {
            default_row_height_px16: Px16::from_f32_item(self.default_row_height),
            default_col_width_px16: Px16::from_f32_item(self.default_col_width),
            row_gap_px16: Px16::from_f32(self.row_gap),
            col_gap_px16: Px16::from_f32(self.col_gap),
            padding_top_px16: Px16::from_f32(self.padding_top),
            padding_bottom_px16: Px16::from_f32(self.padding_bottom),
            padding_left_px16: Px16::from_f32(self.padding_left),
            padding_right_px16: Px16::from_f32(self.padding_right),
            frozen_rows: self.frozen_rows,
            frozen_cols: self.frozen_cols,
            direction: self.direction,
        }
    }
}

/// `Copy` reactive controller handle driving a [`super::VirtualGrid2D`].
#[derive(Clone, Copy)]
pub struct VirtualGrid2DController {
    pub(super) engine: StoredValue<Grid2DEngine>,
    signals: Grid2DSignals,
    row_content: RowContent,
}

impl crate::view::PrepareRectEngine<Grid2DSignals> for Grid2DEngine {
    #[inline]
    fn prepare_rect(&mut self, signals: Grid2DSignals, x: f32, y: f32, width: f32, height: f32, now_ms: u64) {
        self.on_prepare_rect(signals, x, y, width, height, now_ms);
    }
}

impl VirtualGrid2DController {
    /// Creates a [`VirtualGrid2DController`] from `config`.
    pub fn new(config: Grid2DControllerConfig) -> Self {
        let persisted_scroll = Signal::new((0.0f64, 0.0f64));
        let restored = persisted_scroll.peek();
        let eng = Grid2DEngine::new(config);
        let signals = Grid2DSignals {
            scroll_x: LocalSignal::new(0.0),
            scroll_y: LocalSignal::new(0.0),
            total_width: LocalSignal::new(eng.layout.total_width().to_f64()),
            total_height: LocalSignal::new(eng.layout.total_height().to_f64()),
            viewport_width: LocalSignal::new(0.0),
            viewport_height: LocalSignal::new(0.0),
            placed: config
                .scroll_edge
                .holds()
                .then(|| [0, 1].map(|_| LocalSignal::new(PlacedSpan::default()))),
            visible_rows: LocalSignal::new(0..0),
            visible_cols: LocalSignal::new(0..0),
            row_count: LocalSignal::new(eng.layout.row_count()),
            col_count: LocalSignal::new(eng.layout.col_count()),
            frozen_rows_extent: LocalSignal::new(eng.layout.frozen_rows_extent().to_f32()),
            frozen_cols_extent: LocalSignal::new(eng.layout.frozen_cols_extent().to_f32()),
            scroll_cmd: LocalSignal::new(ScrollCommand::default()),
            slot_orders: [128, 32, 32, 8].map(|n| LocalSignal::new(Vec::with_capacity(n))),
            occupied: core::array::from_fn(|_| LocalSignal::new(false)),
            persisted_scroll,
        };
        let ctrl = Self {
            engine: StoredValue::new(eng),
            signals,
            row_content: config.row_content,
        };
        if restored.0.is_finite()
            && restored.1.is_finite()
            && (restored.0 > 0.0 || restored.1 > 0.0)
        {
            ctrl.scroll_to_offset(restored.0, restored.1);
        }
        nativeview_view::ScrollMemory::bind(persisted_scroll.persistent_key(), false, move || {
            let (width, height) = (f64::from(ctrl.viewport_width().get()), f64::from(ctrl.viewport_height().get()));
            let max = (ctrl.total_width().get() - width, ctrl.total_height().get() - height);
            let is_there = width > 0.0 && height > 0.0 && ctrl.row_count().get() > 0 && ctrl.col_count().get() > 0;
            is_there.then_some(((ctrl.scroll_x().get(), ctrl.scroll_y().get()), max))
        }, move |x, y| ctrl.scroll_to_offset(x, y));
        ctrl
    }

    /// Shorthand creating a `row_count × col_count` controller with default configuration.
    pub fn with_counts(row_count: usize, col_count: usize) -> Self {
        Self::new(Grid2DControllerConfig {
            row_count,
            col_count,
            ..Grid2DControllerConfig::default()
        })
    }

    /// Current horizontal logical scroll offset in pixels.
    #[inline]
    pub fn scroll_x(self) -> ReadSignal<f64> {
        self.signals.scroll_x.read_only()
    }

    /// Current vertical logical scroll offset in pixels.
    #[inline]
    pub fn scroll_y(self) -> ReadSignal<f64> {
        self.signals.scroll_y.read_only()
    }

    /// Total scrollable horizontal extent in pixels.
    #[inline]
    pub fn total_width(self) -> ReadSignal<f64> {
        self.signals.total_width.read_only()
    }

    /// Total scrollable vertical extent in pixels.
    #[inline]
    pub fn total_height(self) -> ReadSignal<f64> {
        self.signals.total_height.read_only()
    }

    /// Measured (or overridden) viewport width in pixels.
    #[inline]
    pub fn viewport_width(self) -> ReadSignal<f32> {
        self.signals.viewport_width.read_only()
    }

    /// Measured (or overridden) viewport height in pixels.
    #[inline]
    pub fn viewport_height(self) -> ReadSignal<f32> {
        self.signals.viewport_height.read_only()
    }

    /// Visible scrollable row index range (including overscan).
    #[inline]
    pub fn visible_rows(self) -> ReadSignal<Range<usize>> {
        self.signals.visible_rows.read_only()
    }

    /// Visible scrollable column index range (including overscan).
    #[inline]
    pub fn visible_cols(self) -> ReadSignal<Range<usize>> {
        self.signals.visible_cols.read_only()
    }

    /// Total row count.
    #[inline]
    pub fn row_count(self) -> ReadSignal<usize> {
        self.signals.row_count.read_only()
    }

    /// Total column count.
    #[inline]
    pub fn col_count(self) -> ReadSignal<usize> {
        self.signals.col_count.read_only()
    }

    /// Programmatically scrolls `(row, col)` into view along both axes, clearing frozen headers.
    pub fn scroll_to_cell(
        self,
        row: usize,
        col: usize,
        align_x: ScrollAlign,
        align_y: ScrollAlign,
    ) {
        self.engine.with_mut(|eng| {
            let Some((tx, ty)) = eng.layout.scroll_target_for_cell(
                row,
                col,
                align_x,
                align_y,
                eng.viewport_width_px16,
                eng.viewport_height_px16,
                eng.scroll_x_px16,
                eng.scroll_y_px16,
            ) else {
                return;
            };
            let _ = step_clock(&mut eng.synthetic_ms, 0);
            eng.user_state = UserScrollState::Idle;
            eng.scrolling = false;
            eng.pending_prev_scroll = Some((eng.scroll_x_px16, eng.scroll_y_px16));
            eng.scroll_x_px16 = tx;
            eng.scroll_y_px16 = ty;
            eng.clear_prepared_windows();
            eng.sync(self.signals, true, true);
        });
    }

    /// Programmatically jumps to logical `(x, y)` scroll offsets, clamped to scrollable bounds.
    pub fn scroll_to_offset(self, x: f64, y: f64) {
        self.engine.with_mut(|eng| {
            let _ = step_clock(&mut eng.synthetic_ms, 0);
            eng.user_state = UserScrollState::Idle;
            eng.scrolling = false;
            eng.pending_prev_scroll = Some((eng.scroll_x_px16, eng.scroll_y_px16));
            eng.scroll_x_px16 = Px16Sum::from_f64(sanitize_nonneg_f64(x));
            eng.scroll_y_px16 = Px16Sum::from_f64(sanitize_nonneg_f64(y));
            eng.clear_prepared_windows();
            eng.sync(self.signals, true, true);
        });
    }

    /// Programmatically sets logical `(x, y)` scroll offsets, clamped to scrollable bounds.
    #[inline]
    pub fn set_scroll(self, x: f64, y: f64) {
        self.scroll_to_offset(x, y);
    }

    /// Updates the logical viewport `(width, height)` in pixels and resyncs visible slices.
    #[inline]
    pub fn set_viewport(self, width: f32, height: f32) {
        let _ = self.on_viewport_layout(width, height);
    }

    /// Updates count-based overscan `(overscan_rows, overscan_cols)` beyond the viewport.
    pub fn set_overscan(self, overscan_rows: usize, overscan_cols: usize) {
        self.engine.with_mut(|eng| {
            if eng.overscan_rows != overscan_rows || eng.overscan_cols != overscan_cols {
                eng.overscan_rows = overscan_rows;
                eng.overscan_cols = overscan_cols;
                eng.sync(self.signals, false, false);
            }
        });
    }

    /// Applies a batched mutation to the underlying [`Grid2DLayout`], syncing once if `f` returns `true`.
    pub fn update_layout(self, f: impl FnOnce(&mut Grid2DLayout) -> bool) {
        self.engine.with_mut(|eng| {
            if f(&mut eng.layout) {
                eng.clear_prepared_windows();
                eng.sync(self.signals, false, true);
            }
        });
    }

    /// Sets the height of `row` in logical pixels in O(log R).
    pub fn set_row_height(self, row: usize, height_px: f32) {
        if !height_px.is_finite() || height_px <= 0.0 { return; }
        self.engine.with_mut(|eng| {
            if eng.layout.set_row_height(row, Px16::from_f32_item(height_px)).is_some() && !eng.pending_measurement {
                eng.clear_prepared_windows();
                eng.sync(self.signals, false, true);
            }
        });
    }

    /// Reverts `row` back to the default row height.
    pub fn clear_row_height(self, row: usize) {
        self.engine.with_mut(|eng| {
            if eng.layout.clear_row_height(row) {
                eng.clear_prepared_windows();
                eng.sync(self.signals, false, true);
            }
        });
    }

    /// Sets the width of `col` in logical pixels in O(log C).
    pub fn set_col_width(self, col: usize, width_px: f32) {
        if !width_px.is_finite() || width_px <= 0.0 { return; }
        self.engine.with_mut(|eng| {
            if eng.layout.set_col_width(col, Px16::from_f32_item(width_px)).is_some() {
                eng.clear_prepared_windows();
                eng.sync(self.signals, false, true);
            }
        });
    }

    /// Reverts `col` back to the default column width.
    pub fn clear_col_width(self, col: usize) {
        self.engine.with_mut(|eng| {
            if eng.layout.clear_col_width(col) {
                eng.clear_prepared_windows();
                eng.sync(self.signals, false, true);
            }
        });
    }

    /// Updates row and column counts while preserving measurements for surviving rows/columns.
    pub fn set_dimensions(self, row_count: usize, col_count: usize) {
        self.engine.with_mut(|eng| {
            let mut changed = false;
            let cur_rows = eng.layout.row_count();
            if row_count > cur_rows {
                eng.layout.append_rows(row_count - cur_rows);
                changed = true;
            } else if row_count < cur_rows {
                eng.layout.remove_rows(row_count, cur_rows - row_count);
                changed = true;
            }
            let cur_cols = eng.layout.col_count();
            if col_count > cur_cols {
                eng.layout.append_cols(col_count - cur_cols);
                changed = true;
            } else if col_count < cur_cols {
                eng.layout.remove_cols(col_count, cur_cols - col_count);
                changed = true;
            }
            if changed {
                eng.clear_prepared_windows();
                eng.sync(self.signals, false, true);
            }
        });
    }

    /// Updates row count while preserving measurements for surviving rows.
    pub fn set_row_count(self, row_count: usize) {
        let cols = self.engine.with(|eng| eng.layout.col_count());
        self.set_dimensions(row_count, cols);
    }

    /// Updates column count while preserving measurements for surviving columns.
    pub fn set_col_count(self, col_count: usize) {
        let rows = self.engine.with(|eng| eng.layout.row_count());
        self.set_dimensions(rows, col_count);
    }

    /// Updates frozen leading row and column counts.
    pub fn set_frozen(self, frozen_rows: usize, frozen_cols: usize) {
        self.engine.with_mut(|eng| {
            let cfg = eng.layout.config();
            if cfg.frozen_rows != frozen_rows || cfg.frozen_cols != frozen_cols {
                eng.layout.set_frozen(frozen_rows, frozen_cols);
                eng.clear_prepared_windows();
                eng.sync(self.signals, false, true);
            }
        });
    }

    /// Active count of frozen leading rows (`<= row_count`).
    #[inline]
    pub fn frozen_rows(self) -> usize {
        self.engine.with(|eng| eng.layout.frozen_rows())
    }

    /// Active count of frozen leading columns (`<= col_count`).
    #[inline]
    pub fn frozen_cols(self) -> usize {
        self.engine.with(|eng| eng.layout.frozen_cols())
    }

    /// Effective height of `row` in logical pixels.
    pub fn row_height(self, row: usize) -> f32 {
        self.engine.with(|eng| eng.layout.row_height(row).to_f32())
    }

    /// Effective width of `col` in logical pixels.
    pub fn col_width(self, col: usize) -> f32 {
        self.engine.with(|eng| eng.layout.col_width(col).to_f32())
    }

    /// Logical Y start offset of `row` in pixels.
    pub fn row_offset(self, row: usize) -> f64 {
        self.engine.with(|eng| eng.layout.row_offset(row).to_f64())
    }

    /// Logical X start offset of `col` in pixels.
    pub fn col_offset(self, col: usize) -> f64 {
        self.engine.with(|eng| eng.layout.col_offset(col).to_f64())
    }

    /// Exact placement of `coord` at the current scroll offset, or `None` if out of bounds.
    pub fn cell_rect(self, coord: CellCoord) -> Option<PlacedCell> {
        self.engine.with(|eng| {
            eng.layout
                .cell_rect(coord, eng.scroll_x_px16, eng.scroll_y_px16)
        })
    }

    /// Snapshot of all currently visible (frozen + scrollable) [`PlacedCell`] entries.
    pub fn visible_cells(self) -> Vec<PlacedCell> {
        self.flush_pending_measurements();
        self.engine.with(|eng| {
            let mut out = Vec::with_capacity(eng.frozen_buf.len() + eng.body_buf.len());
            out.extend_from_slice(&eng.frozen_buf);
            out.extend_from_slice(&eng.body_buf);
            out
        })
    }

    /// Snapshot of currently visible scrollable body [`PlacedCell`] entries.
    pub fn visible_body_cells(self) -> Vec<PlacedCell> {
        self.flush_pending_measurements();
        self.engine.with(|eng| eng.body_buf.clone())
    }

    /// Snapshot of currently visible frozen header/column/corner [`PlacedCell`] entries.
    pub fn visible_frozen_cells(self) -> Vec<PlacedCell> {
        self.flush_pending_measurements();
        self.engine.with(|eng| eng.frozen_buf.clone())
    }

    /// Resolves 2D keyboard navigation from `current` in `dir`.
    pub fn navigate(self, current: CellCoord, dir: NavDirection) -> Option<CellCoord> {
        self.engine
            .with(|eng| eng.layout.navigate(current, dir, eng.viewport_height_px16))
    }

    /// Current monotonic `Scroll::requested_scroll_seq` value.
    pub fn requested_scroll_seq(self) -> u32 {
        untrack(|| self.signals.scroll_cmd.get().seq)
    }

    pub(crate) fn signals(self) -> Grid2DSignals {
        self.signals
    }

    pub(crate) fn direction(self) -> InlineDirection {
        self.engine.with(|eng| eng.layout.config().direction)
    }

    pub(crate) fn padding_top_px(self) -> f32 {
        self.engine
            .with(|eng| eng.layout.config().padding_top_px16.to_f32())
    }

    pub(crate) fn padding_left_px(self) -> f32 {
        self.engine
            .with(|eng| eng.layout.config().padding_left_px16.to_f32())
    }

    pub(crate) fn on_viewport_layout(self, width: f32, height: f32) -> Option<(f32, f32)> {
        self.on_viewport_layout_at(width, height, 0)
    }

    pub(crate) fn on_viewport_layout_at(
        self,
        width: f32,
        height: f32,
        now_ms: u64,
    ) -> Option<(f32, f32)> {
        let has_w = width.is_finite() && width > 0.0;
        let has_h = height.is_finite() && height > 0.0;
        if !has_w && !has_h {
            return None;
        }
        self.engine.with_mut(|eng| {
            eng.emitted_scroll.anchor_host_clock(now_ms);
            let nw = if has_w {
                Px16::from_f32(width)
            } else {
                eng.viewport_width_px16
            };
            let nh = if has_h {
                Px16::from_f32(height)
            } else {
                eng.viewport_height_px16
            };
            if nw == eng.viewport_width_px16 && nh == eng.viewport_height_px16 {
                return None;
            }
            eng.pending_raw_now_ms = now_ms;
            let _ = step_clock(&mut eng.synthetic_ms, now_ms);
            eng.viewport_width_px16 = nw;
            eng.viewport_height_px16 = nh;
            eng.sync(self.signals, false, true);
            Some((nw.to_f32(), nh.to_f32()))
        })
    }

    /// Sets the active [`UserScrollState`]; returning to `Idle` clears speculative prepare overscan.
    pub fn set_user_scroll_state(self, state: UserScrollState) {
        self.engine
            .with_mut(|eng| eng.set_user_scroll_state(self.signals, state));
    }

    /// Returns the active [`UserScrollState`].
    pub fn user_scroll_state(self) -> UserScrollState {
        self.engine.with(|eng| eng.user_state)
    }

    /// Advances idle TTL expiration for speculative `ScrollEvent::Prepare` windows.
    pub fn tick(self, now_ms: u64) {
        self.engine.with_mut(|eng| eng.tick(self.signals, now_ms));
    }

    pub(crate) fn on_host_scroll(self, x: f64, y: f64, now_ms: u64) -> Option<(f64, f64)> {
        self.engine
            .with_mut(|eng| eng.on_host_scroll(self.signals, x, y, now_ms))
    }

    /// Expands speculative row/column overscan for `ScrollEvent::Prepare` without moving scroll.
    pub fn on_prepare_rect(self, x: f32, y: f32, width: f32, height: f32, now_ms: u64) {
        crate::view::dispatch_prepare_rect(self.engine, self.signals, [x, y, width, height], now_ms);
    }

    pub(crate) fn set_post_dispatch_hook(self, id: Option<PostDispatchHookId>) {
        let _ = self.engine.try_write(|eng| {
            eng.post_dispatch_hook = id;
        });
    }

    pub(crate) fn flush_pending_measurements(self) {
        self.engine.with_mut(|eng| {
            if !eng.pending_measurement {
                return;
            }
            eng.pending_measurement = false;
            eng.sync(self.signals, false, true);
        });
    }

    /// Total number of `sync` passes executed by this 2D grid controller.
    #[inline]
    pub fn sync_count(self) -> u64 {
        self.engine.with(|eng| eng.sync_count)
    }

    pub(crate) fn on_cell_layout(
        self,
        coord: CellCoord,
        width: f32,
        height: f32,
        auto_rows: bool,
        auto_cols: bool,
        schedule_post_dispatch: impl FnOnce(PostDispatchHookId) -> bool,
    ) -> Option<f32> {
        if !auto_rows && !auto_cols {
            return None;
        }
        self.engine.with_mut(|eng| {
            let mut changed = false;
            let mut measured_row_h = None;
            if auto_rows && height.is_finite() && height > 0.0 {
                let m = Px16::from_f32_item(height);
                let cur = eng.layout.row_height(coord.row);
                if m.abs_diff(cur).raw() > Px16::HYSTERESIS.raw() && m > cur {
                    let _ = eng.layout.set_row_height(coord.row, m);
                    measured_row_h = Some(m.to_f32());
                    changed = true;
                }
            }
            if auto_cols && width.is_finite() && width > 0.0 {
                let m = Px16::from_f32_item(width);
                let cur = eng.layout.col_width(coord.col);
                if m.abs_diff(cur).raw() > Px16::HYSTERESIS.raw() && m > cur {
                    let _ = eng.layout.set_col_width(coord.col, m);
                    changed = true;
                }
            }
            if changed {
                if let Some(hook_id) = eng.post_dispatch_hook
                    && schedule_post_dispatch(hook_id)
                {
                    eng.pending_measurement = true;
                    return measured_row_h;
                }
                eng.sync(self.signals, false, true);
            }
            measured_row_h
        })
    }

    pub(crate) fn initial_cell(self, band: CellBand, id: SlotId) -> CellSignals {
        self.engine.with(|eng| eng.initial_cell(band, id))
    }

    pub(crate) fn register_cell(self, band: CellBand, id: SlotId, slot: CellSignals) {
        self.engine.with_mut(|eng| eng.register_cell(band, id, slot));
    }

    pub(crate) fn unregister_cell(self, band: CellBand, id: SlotId) {
        let _ = self.engine.try_write(|eng| eng.unregister_cell(band, id));
    }

    pub(crate) fn row_content(self) -> RowContent {
        self.row_content
    }
}
