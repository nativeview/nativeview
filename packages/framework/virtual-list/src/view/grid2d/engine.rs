//! Internal engine state and zero-allocation synchronization for [`super::VirtualGrid2DController`].

use core::ops::Range;

use nativeview_reactive::{LocalSignal, Signal, batch, untrack};
use nativeview_view::PostDispatchHookId;

use crate::anchor::UserScrollState;
use crate::estimator::ItemType;
use crate::layout::{
    CellCoord, CellPin, Grid2DLayout, InlineDirection, PlacedCell, Viewport2D, VisibleWindow2D,
};
use crate::px::{Px16, Px16Sum};
use crate::recycle::{SlotId, SlotRequest};
use crate::view::engine::types::{
    EmittedScrollGuard2D, PreparedWindow, ScrollCommand, advance_scroll_seq, sanitize_nonneg_f64,
    step_clock,
};
use crate::view::grid2d::controller::Grid2DControllerConfig;
use crate::view::grid2d::rows::Rows;
use crate::view::rendering::RowContent;
use crate::view::scroller::hear::RestTimer;
use crate::view::slot::{Slot, SlotBinding, SlotSet, set_if_changed};
use crate::view::hold::PlacedSpan;
use crate::view::sync_signal_vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CellBand {
    Body,
    FrozenRow,
    FrozenCol,
    FrozenCorner,
}

impl CellBand {
    pub(crate) const ALL: [Self; 4] =
        [Self::Body, Self::FrozenRow, Self::FrozenCol, Self::FrozenCorner];

    /// Every cell of a band is pinned the same way.
    #[inline(always)]
    pub(crate) const fn pin(self) -> CellPin {
        match self {
            Self::Body => CellPin::Scrollable,
            Self::FrozenRow => CellPin::FrozenRow,
            Self::FrozenCol => CellPin::FrozenCol,
            Self::FrozenCorner => CellPin::FrozenCorner,
        }
    }
}

impl Slot<CellCoord> for CellSignals {
    fn binding(&self) -> SlotBinding<CellCoord> {
        self.binding
    }
}

/// Prefers a pooled slot of the same column, then of the same row: its size fits already, and
/// content of the same kind stands in until the new one is bound.
fn cell_affinity(last: CellCoord, next: CellCoord) -> u8 {
    if last.col == next.col { 2 } else { u8::from(last.row == next.row) }
}

/// The cells of one band and the slots they are assigned to.
pub(crate) struct Band {
    cells: Vec<PlacedCell>,
    slots: SlotSet<CellCoord, CellSignals>,
}

impl Band {
    fn new(capacity: usize) -> Self {
        Self { cells: Vec::with_capacity(capacity), slots: SlotSet::new(capacity) }
    }

    /// The cells and their slots.
    pub(crate) fn placed(&self) -> impl Iterator<Item = (CellCoord, SlotId)> + '_ {
        self.slots.active().iter().zip(&self.cells).map(|(slot, cell)| (cell.coord, slot.slot_id))
    }
}

/// Signals of one mounted cell slot. Place and size belong to the assigned cell.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CellSignals {
    pub binding: SlotBinding<CellCoord>,
    /// The slot shows another cell's content and is held at its own cell's size.
    pub stale: LocalSignal<bool>,
    pub x: LocalSignal<f32>,
    pub y: LocalSignal<f32>,
    pub width: LocalSignal<f32>,
    pub height: LocalSignal<f32>,
}

#[derive(Clone, Copy)]
pub(crate) struct Grid2DSignals {
    pub scroll_x: LocalSignal<f64>,
    pub scroll_y: LocalSignal<f64>,
    pub total_width: LocalSignal<f64>,
    pub total_height: LocalSignal<f64>,
    pub viewport_width: LocalSignal<f32>,
    pub viewport_height: LocalSignal<f32>,
    /// What the hold layers cover, horizontally and vertically, for a grid that has them.
    pub placed: Option<[LocalSignal<PlacedSpan>; 2]>,
    pub visible_rows: LocalSignal<Range<usize>>,
    pub visible_cols: LocalSignal<Range<usize>>,
    pub row_count: LocalSignal<usize>,
    pub col_count: LocalSignal<usize>,
    pub frozen_rows_extent: LocalSignal<f32>,
    pub frozen_cols_extent: LocalSignal<f32>,
    pub scroll_cmd: LocalSignal<ScrollCommand>,
    /// Mounted slots per [`CellBand`], in node order.
    pub slot_orders: [LocalSignal<Vec<SlotId>>; 4],
    /// Whether a [`CellBand`] has cells.
    pub occupied: [LocalSignal<bool>; 4],
    pub persisted_scroll: Signal<(f64, f64)>,
}

pub(crate) struct Grid2DEngine {
    pub layout: Grid2DLayout,
    pub overscan_rows: usize,
    pub overscan_cols: usize,
    pub viewport_width_px16: Px16,
    pub viewport_height_px16: Px16,
    pub scroll_x_px16: Px16Sum,
    pub scroll_y_px16: Px16Sum,
    pub user_state: UserScrollState,
    pub synthetic_ms: u64,
    pub pending_raw_now_ms: u64,
    pub emitted_scroll: EmittedScrollGuard2D,
    pub pending_prev_scroll: Option<(Px16Sum, Px16Sum)>,
    pub req_seq: u32,
    pub body_buf: Vec<PlacedCell>,
    pub frozen_buf: Vec<PlacedCell>,
    pub bands: [Band; 4],
    /// The rows, where somebody asks for them.
    pub rows: Option<Rows>,
    /// A host scroll is running (cleared when it settles).
    pub scrolling: bool,
    row_content: RowContent,
    pub last_window: VisibleWindow2D,
    pub pending_measurement: bool,
    pub post_dispatch_hook: Option<PostDispatchHookId>,
    /// Runs while there is a prepared window or a scroll.
    pub rest: RestTimer,
    pub prepared_window_x: PreparedWindow,
    pub prepared_window_y: PreparedWindow,
    pub sync_count: u64,
}

impl Grid2DEngine {
    pub(crate) fn new(config: Grid2DControllerConfig) -> Self {
        let layout = Grid2DLayout::new(
            config.row_count,
            config.col_count,
            config.to_layout_config(),
        );
        Self {
            layout,
            overscan_rows: config.overscan_rows,
            overscan_cols: config.overscan_cols,
            viewport_width_px16: Px16::ZERO,
            viewport_height_px16: Px16::ZERO,
            scroll_x_px16: Px16Sum::ZERO,
            scroll_y_px16: Px16Sum::ZERO,
            user_state: UserScrollState::Idle,
            synthetic_ms: 0,
            pending_raw_now_ms: 0,
            emitted_scroll: EmittedScrollGuard2D::default(),
            pending_prev_scroll: None,
            req_seq: 0,
            body_buf: Vec::with_capacity(128),
            frozen_buf: Vec::with_capacity(64),
            bands: [
                Band::new(128),
                Band::new(32),
                Band::new(32),
                Band::new(8),
            ],
            rows: None,
            scrolling: false,
            row_content: config.row_content,
            last_window: VisibleWindow2D::default(),
            pending_measurement: false,
            post_dispatch_hook: None,
            rest: RestTimer::default(),
            prepared_window_x: PreparedWindow::default(),
            prepared_window_y: PreparedWindow::default(),
            sync_count: 0,
        }
    }

    fn clamp_scroll(&mut self) {
        let max_x = self
            .layout
            .total_width()
            .saturating_sub_px16(self.viewport_width_px16);
        let max_y = self
            .layout
            .total_height()
            .saturating_sub_px16(self.viewport_height_px16);
        self.scroll_x_px16 = self.scroll_x_px16.min(max_x);
        self.scroll_y_px16 = self.scroll_y_px16.min(max_y);
    }

    pub(crate) fn cell_render_xy(&self, cell: &PlacedCell) -> (f32, f32) {
        let cfg = self.layout.config();
        let pad_t = Px16Sum::from_px16(cfg.padding_top_px16);
        let pad_l = Px16Sum::from_px16(cfg.padding_left_px16);
        let frozen_band_origin_x = match cfg.direction {
            InlineDirection::Ltr => pad_l,
            InlineDirection::Rtl => self
                .layout
                .total_width()
                .saturating_sub(pad_l)
                .saturating_sub(self.layout.frozen_cols_extent()),
        };
        match cell.pin {
            CellPin::Scrollable => (cell.x_px16.to_f32(), cell.y_px16.to_f32()),
            CellPin::FrozenRow => (
                cell.x_px16.to_f32(),
                cell.y_px16.saturating_sub(pad_t).to_f32(),
            ),
            CellPin::FrozenCol => (
                cell.x_px16.saturating_sub(frozen_band_origin_x).to_f32(),
                cell.y_px16.to_f32(),
            ),
            CellPin::FrozenCorner => (
                cell.x_px16.saturating_sub(frozen_band_origin_x).to_f32(),
                cell.y_px16.saturating_sub(pad_t).to_f32(),
            ),
        }
    }

    #[inline]
    pub(crate) fn clear_prepared_windows(&mut self) -> bool {
        let had_x = self.prepared_window_x.clear();
        let had_y = self.prepared_window_y.clear();
        had_x || had_y
    }

    pub(crate) fn set_user_scroll_state(
        &mut self,
        signals: Grid2DSignals,
        state: UserScrollState,
    ) {
        self.user_state = state;
        if state == UserScrollState::Idle
            && (self.clear_prepared_windows() | core::mem::take(&mut self.scrolling))
            && self.viewport_width_px16.raw() > 0
            && self.viewport_height_px16.raw() > 0
        {
            self.sync(signals, false, false);
        }
    }

    pub(crate) fn tick(&mut self, signals: Grid2DSignals, now_ms: u64) {
        self.emitted_scroll.anchor_host_clock(now_ms);
        let now = step_clock(&mut self.synthetic_ms, now_ms);
        let idle = self.user_state == UserScrollState::Idle;
        let exp_x = self.prepared_window_x.expire_if_idle(idle, now);
        let exp_y = self.prepared_window_y.expire_if_idle(idle, now);
        if (exp_x || exp_y)
            && self.viewport_width_px16.raw() > 0
            && self.viewport_height_px16.raw() > 0
        {
            self.sync(signals, false, false);
        }
    }

    pub(crate) fn on_host_scroll(
        &mut self,
        signals: Grid2DSignals,
        x: f64,
        y: f64,
        now_ms: u64,
    ) -> Option<(f64, f64)> {
        self.rest.start();
        // `grid2d/mod.rs` already negates RTL host `ev.x()` into positive logical coordinates.
        let sx = if x.is_finite() { x } else { 0.0 };
        let sy = if y.is_finite() { y } else { 0.0 };
        if self.user_state == UserScrollState::Idle {
            if self
                .emitted_scroll
                .check_host_scroll(sx, sy, now_ms, self.synthetic_ms)
                .is_some()
            {
                let now = if now_ms > 0 { step_clock(&mut self.synthetic_ms, now_ms) } else { self.synthetic_ms };
                let expired = self.prepared_window_x.expire_if_idle(true, now)
                    | self.prepared_window_y.expire_if_idle(true, now);
                if expired
                    && self.viewport_width_px16.raw() > 0
                    && self.viewport_height_px16.raw() > 0
                {
                    self.sync(signals, false, false);
                }
                return None;
            }
        } else {
            self.emitted_scroll.clear();
        }
        let now = step_clock(&mut self.synthetic_ms, now_ms);
        let idle = self.user_state == UserScrollState::Idle;
        let expired = self.prepared_window_x.expire_if_idle(idle, now)
            | self.prepared_window_y.expire_if_idle(idle, now);
        let nx = Px16Sum::from_f64(sanitize_nonneg_f64(sx));
        let ny = Px16Sum::from_f64(sanitize_nonneg_f64(sy));
        if nx == self.scroll_x_px16 && ny == self.scroll_y_px16 {
            if expired
                && self.viewport_width_px16.raw() > 0
                && self.viewport_height_px16.raw() > 0
            {
                self.sync(signals, false, false);
            }
            return None;
        }
        self.scroll_x_px16 = nx;
        self.scroll_y_px16 = ny;
        self.scrolling = true;
        self.sync(signals, false, false);
        Some((self.scroll_x_px16.to_f64(), self.scroll_y_px16.to_f64()))
    }

    pub(crate) fn on_prepare_rect(
        &mut self,
        signals: Grid2DSignals,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        now_ms: u64,
    ) {
        self.emitted_scroll.anchor_host_clock(now_ms);
        let now = step_clock(&mut self.synthetic_ms, now_ms);
        let dir = self.layout.config().direction;
        let next_x = crate::view::engine::types::extract_prepare_main_visual_range(
            crate::layout::Axis::Horizontal,
            dir,
            x,
            y,
            width,
            height,
        )
        .map(|(s, e)| (Px16Sum::from_f64(s), Px16Sum::from_f64(e)));
        let next_y = crate::view::engine::types::extract_prepare_main_visual_range(
            crate::layout::Axis::Vertical,
            dir,
            x,
            y,
            width,
            height,
        )
        .map(|(s, e)| (Px16Sum::from_f64(s), Px16Sum::from_f64(e)));
        let changed_x = self.prepared_window_x.set(next_x, now, &self.rest);
        let changed_y = self.prepared_window_y.set(next_y, now, &self.rest);
        if (changed_x || changed_y)
            && self.viewport_width_px16.raw() > 0
            && self.viewport_height_px16.raw() > 0
        {
            self.sync(signals, false, false);
        }
    }

    fn effective_extra_overscan_px(
        scroll: Px16Sum,
        viewport: Px16,
        prepared: &mut PreparedWindow,
        row_content: RowContent,
    ) -> (Px16, Px16) {
        let (ov_b, ov_a, keep) =
            crate::view::engine::types::expand_overscan_with_prepared_window(
                scroll,
                viewport,
                Px16::ZERO,
                Px16::ZERO,
                prepared.range,
                row_content,
            );
        if !keep {
            prepared.clear();
            return (Px16::ZERO, Px16::ZERO);
        }
        (ov_b, ov_a)
    }

    pub(crate) fn sync(
        &mut self,
        signals: Grid2DSignals,
        emit_scroll_cmd: bool,
        allow_clamp_emit: bool,
    ) {
        let raw_now_ms = core::mem::take(&mut self.pending_raw_now_ms);
        self.pending_measurement = false;
        self.sync_count = self.sync_count.wrapping_add(1);
        let (prev_x, prev_y) = self
            .pending_prev_scroll
            .take()
            .unwrap_or((self.scroll_x_px16, self.scroll_y_px16));
        let pre_clamp_x = self.scroll_x_px16;
        let pre_clamp_y = self.scroll_y_px16;
        self.clamp_scroll();
        let clamped = allow_clamp_emit
            && self.viewport_width_px16.raw() > 0
            && self.viewport_height_px16.raw() > 0
            && (self.scroll_x_px16 != pre_clamp_x || self.scroll_y_px16 != pre_clamp_y);
        let (ov_rows_before, ov_rows_after) = Self::effective_extra_overscan_px(
            self.scroll_y_px16,
            self.viewport_height_px16,
            &mut self.prepared_window_y,
            self.row_content,
        );
        let (ov_cols_before, ov_cols_after) = Self::effective_extra_overscan_px(
            self.scroll_x_px16,
            self.viewport_width_px16,
            &mut self.prepared_window_x,
            self.row_content,
        );
        let vp = Viewport2D::new(
            self.scroll_x_px16,
            self.scroll_y_px16,
            self.viewport_width_px16,
            self.viewport_height_px16,
            self.overscan_rows,
            self.overscan_cols,
        )
        .with_extra_overscan_px(ov_rows_before, ov_rows_after, ov_cols_before, ov_cols_after);
        self.last_window =
            self.layout
                .compute_visible(&vp, &mut self.body_buf, &mut self.frozen_buf);

        for (pin, band) in CellBand::ALL.map(CellBand::pin).into_iter().zip(&mut self.bands) {
            band.cells.clear();
            band.cells.extend(
                self.body_buf.iter().chain(&self.frozen_buf).filter(|cell| cell.pin == pin).copied(),
            );
            band.slots.assign(
                band.cells.iter().enumerate().map(|(index, cell)| SlotRequest {
                    index,
                    key: cell.coord,
                    item_type: ItemType::DEFAULT,
                }),
                cell_affinity,
                self.scrolling,
            );
        }

        if let Some(rows) = &mut self.rows {
            rows.assign(&self.bands, self.scrolling);
        }

        let next_cmd = if emit_scroll_cmd || clamped {
            self.req_seq = advance_scroll_seq(self.req_seq);
            self.emitted_scroll.record(
                (prev_x, prev_y),
                (self.scroll_x_px16, self.scroll_y_px16),
                raw_now_ms,
                self.synthetic_ms,
            );
            let sx_f32 = self.scroll_x_px16.to_f32();
            let req_x = match self.layout.config().direction {
                InlineDirection::Ltr => sx_f32,
                InlineDirection::Rtl => {
                    if sx_f32 > 0.0 { -sx_f32 } else { 0.0 }
                }
            };
            ScrollCommand {
                req_x: Some(req_x),
                req_y: Some(self.scroll_y_px16.to_f32()),
                seq: self.req_seq,
            }
        } else {
            untrack(|| signals.scroll_cmd.get())
        };

        let sx = self.scroll_x_px16.to_f64();
        let sy = self.scroll_y_px16.to_f64();
        let tw = self.layout.total_width().to_f64();
        let th = self.layout.total_height().to_f64();
        let vw = self.viewport_width_px16.to_f32();
        let vh = self.viewport_height_px16.to_f32();
        let vr = self.last_window.rows.start_index..self.last_window.rows.end_index;
        let vc = self.last_window.cols.start_index..self.last_window.cols.end_index;
        let rc = self.layout.row_count();
        let cc = self.layout.col_count();
        let fr_ext = self.layout.frozen_rows_extent().to_f32();
        let fc_ext = self.layout.frozen_cols_extent().to_f32();

        batch(|| {
            if (untrack(|| signals.scroll_x.get()) - sx).abs() > 1e-6 {
                signals.scroll_x.set(sx);
            }
            if (untrack(|| signals.scroll_y.get()) - sy).abs() > 1e-6 {
                signals.scroll_y.set(sy);
            }
            // A grid without a cell is nowhere, and where it was is still right when its cells are there.
            if rc > 0 && cc > 0 && signals.persisted_scroll.peek() != (sx, sy) {
                signals.persisted_scroll.set((sx, sy));
            }
            if (untrack(|| signals.total_width.get()) - tw).abs() > 1e-6 {
                signals.total_width.set(tw);
            }
            if (untrack(|| signals.total_height.get()) - th).abs() > 1e-6 {
                signals.total_height.set(th);
            }
            if (untrack(|| signals.viewport_width.get()) - vw).abs() > 1e-4 {
                signals.viewport_width.set(vw);
            }
            if (untrack(|| signals.viewport_height.get()) - vh).abs() > 1e-4 {
                signals.viewport_height.set(vh);
            }
            if untrack(|| signals.visible_rows.get()) != vr {
                signals.visible_rows.set(vr);
            }
            if untrack(|| signals.visible_cols.get()) != vc {
                signals.visible_cols.set(vc);
            }
            if untrack(|| signals.row_count.get()) != rc {
                signals.row_count.set(rc);
            }
            if untrack(|| signals.col_count.get()) != cc {
                signals.col_count.set(cc);
            }
            if (untrack(|| signals.frozen_rows_extent.get()) - fr_ext).abs() > 1e-4 {
                signals.frozen_rows_extent.set(fr_ext);
            }
            if (untrack(|| signals.frozen_cols_extent.get()) - fc_ext).abs() > 1e-4 {
                signals.frozen_cols_extent.set(fc_ext);
            }
            if untrack(|| signals.scroll_cmd.get()) != next_cmd {
                signals.scroll_cmd.set(next_cmd);
            }

            if let Some(placed) = signals.placed {
                let mirrored = self.layout.config().direction == InlineDirection::Rtl;
                let mut x = PlacedSpan::of_viewport(sx, vw, tw, mirrored);
                let mut y = PlacedSpan::of_viewport(sy, vh, th, false);
                for cell in &self.bands[CellBand::Body as usize].cells {
                    x.include(cell.x_px16.to_f32(), cell.width_px16.to_f32());
                    y.include(cell.y_px16.to_f32(), cell.height_px16.to_f32());
                }
                set_if_changed(placed[0], x);
                set_if_changed(placed[1], y);
            }
            for i in 0..self.bands.len() {
                self.sync_band(&self.bands[i]);
                set_if_changed(signals.occupied[i], !self.bands[i].cells.is_empty());
                sync_signal_vec(signals.slot_orders[i], self.bands[i].slots.order());
            }
            if let Some(rows) = &mut self.rows {
                rows.show();
            }
        });
    }

    /// Moves every mounted slot of `band` to the cell it is assigned to.
    fn sync_band(&self, band: &Band) {
        let (view_start_x, view_end_x) = match self.layout.config().direction {
            InlineDirection::Ltr => (
                self.scroll_x_px16,
                self.scroll_x_px16.saturating_add_px16(self.viewport_width_px16),
            ),
            InlineDirection::Rtl => {
                let end = self.layout.total_width().saturating_sub(self.scroll_x_px16);
                (end.saturating_sub_px16(self.viewport_width_px16), end)
            }
        };
        let view_end_y = self.scroll_y_px16.saturating_add_px16(self.viewport_height_px16);
        for (assigned, cell) in band.slots.active().iter().zip(&band.cells) {
            let Some(slot) = band.slots.get(assigned.slot_id) else {
                continue;
            };
            set_if_changed(slot.binding.assigned, Some(cell.coord));
            slot.binding.on_screen.with_mut(|on| {
                *on = cell.pin != CellPin::Scrollable
                    || (cell.x_px16 < view_end_x
                        && cell.y_px16 < view_end_y
                        && cell.x_px16.saturating_add_px16(cell.width_px16) > view_start_x
                        && cell.y_px16.saturating_add_px16(cell.height_px16) > self.scroll_y_px16);
            });
            set_if_changed(slot.stale, slot.binding.is_stale());
            let (x, y) = self.cell_render_xy(cell);
            set_if_changed(slot.x, x);
            set_if_changed(slot.y, y);
            set_if_changed(slot.width, cell.width_px16.to_f32());
            set_if_changed(slot.height, cell.height_px16.to_f32());
        }
        for slot in band.slots.pooled() {
            set_if_changed(slot.binding.assigned, None);
        }
    }

    pub(crate) fn initial_cell(&self, band: CellBand, id: SlotId) -> CellSignals {
        let band = &self.bands[band as usize];
        let cell = band.slots.active_slot(id).and_then(|slot| band.cells.get(slot.index));
        let (x, y) = cell.map_or((0.0, 0.0), |cell| self.cell_render_xy(cell));
        CellSignals {
            binding: SlotBinding::new(cell.map(|cell| cell.coord)),
            stale: LocalSignal::new(false),
            x: LocalSignal::new(x),
            y: LocalSignal::new(y),
            width: LocalSignal::new(cell.map_or(0.0, |cell| cell.width_px16.to_f32())),
            height: LocalSignal::new(cell.map_or(0.0, |cell| cell.height_px16.to_f32())),
        }
    }

    pub(crate) fn register_cell(&mut self, band: CellBand, id: SlotId, slot: CellSignals) {
        self.bands[band as usize].slots.mounted(id, slot);
    }

    pub(crate) fn unregister_cell(&mut self, band: CellBand, id: SlotId) {
        self.bands[band as usize].slots.unmounted(id);
    }
}
