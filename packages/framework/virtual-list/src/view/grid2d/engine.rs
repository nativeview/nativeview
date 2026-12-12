//! Internal engine state and zero-allocation synchronization for [`super::VirtualGrid2DController`].

use core::ops::Range;

use nativeview_reactive::{LocalSignal, batch, untrack};
use nativeview_view::PostDispatchHookId;

use crate::layout::{
    CellCoord, CellPin, InlineDirection, Grid2DLayout, PlacedCell, Viewport2D, VisibleWindow2D,
};
use crate::px::{Px16, Px16Sum};
use crate::view::engine::types::{ScrollCommand, advance_scroll_seq};
use crate::view::grid2d::controller::Grid2DControllerConfig;
use crate::view::sync_signal_vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CellBand {
    Body,
    FrozenRow,
    FrozenCol,
    FrozenCorner,
}

impl CellBand {
    #[inline(always)]
    pub(crate) const fn matches_pin(self, pin: CellPin) -> bool {
        matches!(
            (self, pin),
            (Self::Body, CellPin::Scrollable)
                | (Self::FrozenRow, CellPin::FrozenRow)
                | (Self::FrozenCol, CellPin::FrozenCol)
                | (Self::FrozenCorner, CellPin::FrozenCorner)
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CellSignals {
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
    pub visible_rows: LocalSignal<Range<usize>>,
    pub visible_cols: LocalSignal<Range<usize>>,
    pub row_count: LocalSignal<usize>,
    pub col_count: LocalSignal<usize>,
    pub frozen_rows_extent: LocalSignal<f32>,
    pub frozen_cols_extent: LocalSignal<f32>,
    pub scroll_cmd: LocalSignal<ScrollCommand>,
    pub body_keys: LocalSignal<Vec<CellCoord>>,
    pub frozen_row_keys: LocalSignal<Vec<CellCoord>>,
    pub frozen_col_keys: LocalSignal<Vec<CellCoord>>,
    pub frozen_corner_keys: LocalSignal<Vec<CellCoord>>,
}

pub(crate) struct Grid2DEngine {
    pub layout: Grid2DLayout,
    pub overscan_rows: usize,
    pub overscan_cols: usize,
    pub viewport_width_px16: Px16,
    pub viewport_height_px16: Px16,
    pub scroll_x_px16: Px16Sum,
    pub scroll_y_px16: Px16Sum,
    pub last_emitted_scroll: Option<(Px16Sum, Px16Sum)>,
    pub req_seq: u32,
    pub body_buf: Vec<PlacedCell>,
    pub frozen_buf: Vec<PlacedCell>,
    next_body_keys: Vec<CellCoord>,
    next_fr_keys: Vec<CellCoord>,
    next_fc_keys: Vec<CellCoord>,
    next_corner_keys: Vec<CellCoord>,
    pub mounted_cells: Vec<(CellBand, CellCoord, CellSignals)>,
    pub last_window: VisibleWindow2D,
    pub pending_measurement: bool,
    pub post_dispatch_hook: Option<PostDispatchHookId>,
    pub prepared_window_x: Option<(Px16Sum, Px16Sum)>,
    pub prepared_window_y: Option<(Px16Sum, Px16Sum)>,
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
            last_emitted_scroll: None,
            req_seq: 0,
            body_buf: Vec::with_capacity(128),
            frozen_buf: Vec::with_capacity(64),
            next_body_keys: Vec::with_capacity(128),
            next_fr_keys: Vec::with_capacity(32),
            next_fc_keys: Vec::with_capacity(32),
            next_corner_keys: Vec::with_capacity(8),
            mounted_cells: Vec::with_capacity(192),
            last_window: VisibleWindow2D::default(),
            pending_measurement: false,
            post_dispatch_hook: None,
            prepared_window_x: None,
            prepared_window_y: None,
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
        match cell.pin {
            CellPin::Scrollable => (cell.x_px16.to_f32(), cell.y_px16.to_f32()),
            CellPin::FrozenRow => (
                cell.x_px16.to_f32(),
                cell.y_px16.saturating_sub(pad_t).to_f32(),
            ),
            CellPin::FrozenCol => (
                cell.x_px16.saturating_sub(pad_l).to_f32(),
                cell.y_px16.to_f32(),
            ),
            CellPin::FrozenCorner => (
                cell.x_px16.saturating_sub(pad_l).to_f32(),
                cell.y_px16.saturating_sub(pad_t).to_f32(),
            ),
        }
    }

    pub(crate) fn find_placed(&self, coord: CellCoord) -> Option<PlacedCell> {
        self.body_buf
            .iter()
            .chain(self.frozen_buf.iter())
            .find(|c| c.coord == coord)
            .copied()
    }

    pub(crate) fn on_prepare_rect(
        &mut self,
        signals: Grid2DSignals,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) {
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
        if self.prepared_window_x == next_x && self.prepared_window_y == next_y {
            return;
        }
        self.prepared_window_x = next_x;
        self.prepared_window_y = next_y;
        if self.viewport_width_px16.raw() > 0 && self.viewport_height_px16.raw() > 0 {
            self.sync(signals, false, false);
        }
    }

    fn effective_overscan_tracks(
        scroll: Px16Sum,
        viewport: Px16,
        base_tracks: usize,
        default_track_px16: Px16,
        prepared: &mut Option<(Px16Sum, Px16Sum)>,
    ) -> usize {
        let (ov_b, ov_a, keep) =
            crate::view::engine::types::expand_overscan_with_prepared_window(
                scroll,
                viewport,
                Px16::ZERO,
                Px16::ZERO,
                *prepared,
            );
        if !keep {
            *prepared = None;
            return base_tracks;
        }
        let extra_px = ov_b.max(ov_a).raw();
        let step = default_track_px16.raw().max(Px16::MIN_ITEM.raw());
        let extra_tracks = (extra_px.saturating_add(step - 1) / step) as usize;
        base_tracks.max(extra_tracks)
    }

    pub(crate) fn sync(
        &mut self,
        signals: Grid2DSignals,
        emit_scroll_cmd: bool,
        allow_clamp_emit: bool,
    ) {
        self.pending_measurement = false;
        self.sync_count = self.sync_count.wrapping_add(1);
        let prev_x = self.scroll_x_px16;
        let prev_y = self.scroll_y_px16;
        self.clamp_scroll();
        let clamped = allow_clamp_emit
            && self.viewport_width_px16.raw() > 0
            && self.viewport_height_px16.raw() > 0
            && (self.scroll_x_px16 != prev_x || self.scroll_y_px16 != prev_y);
        let cfg = self.layout.config();
        let eff_ov_rows = Self::effective_overscan_tracks(
            self.scroll_y_px16,
            self.viewport_height_px16,
            self.overscan_rows,
            cfg.default_row_height_px16,
            &mut self.prepared_window_y,
        );
        let eff_ov_cols = Self::effective_overscan_tracks(
            self.scroll_x_px16,
            self.viewport_width_px16,
            self.overscan_cols,
            cfg.default_col_width_px16,
            &mut self.prepared_window_x,
        );
        let vp = Viewport2D::new(
            self.scroll_x_px16,
            self.scroll_y_px16,
            self.viewport_width_px16,
            self.viewport_height_px16,
            eff_ov_rows,
            eff_ov_cols,
        );
        self.last_window =
            self.layout
                .compute_visible(&vp, &mut self.body_buf, &mut self.frozen_buf);

        self.next_body_keys.clear();
        self.next_fr_keys.clear();
        self.next_fc_keys.clear();
        self.next_corner_keys.clear();

        for cell in &self.body_buf {
            self.next_body_keys.push(cell.coord);
        }
        for cell in &self.frozen_buf {
            match cell.pin {
                CellPin::FrozenCorner => self.next_corner_keys.push(cell.coord),
                CellPin::FrozenRow => self.next_fr_keys.push(cell.coord),
                CellPin::FrozenCol => self.next_fc_keys.push(cell.coord),
                CellPin::Scrollable => self.next_body_keys.push(cell.coord),
            }
        }

        let next_cmd = if emit_scroll_cmd || clamped {
            self.req_seq = advance_scroll_seq(self.req_seq);
            self.last_emitted_scroll = Some((self.scroll_x_px16, self.scroll_y_px16));
            let req_x = match self.layout.config().direction {
                InlineDirection::Ltr => self.scroll_x_px16.to_f32(),
                InlineDirection::Rtl => -self.scroll_x_px16.to_f32(),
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

            for &(band, coord, sigs) in &self.mounted_cells {
                if let Some(cell) = self.find_placed(coord)
                    && band.matches_pin(cell.pin)
                {
                    let (rx, ry) = self.cell_render_xy(&cell);
                    let rw = cell.width_px16.to_f32();
                    let rh = cell.height_px16.to_f32();
                    if (untrack(|| sigs.x.get()) - rx).abs() > 1e-4 {
                        sigs.x.set(rx);
                    }
                    if (untrack(|| sigs.y.get()) - ry).abs() > 1e-4 {
                        sigs.y.set(ry);
                    }
                    if (untrack(|| sigs.width.get()) - rw).abs() > 1e-4 {
                        sigs.width.set(rw);
                    }
                    if (untrack(|| sigs.height.get()) - rh).abs() > 1e-4 {
                        sigs.height.set(rh);
                    }
                }
            }

            sync_signal_vec(signals.body_keys, &self.next_body_keys);
            sync_signal_vec(signals.frozen_row_keys, &self.next_fr_keys);
            sync_signal_vec(signals.frozen_col_keys, &self.next_fc_keys);
            sync_signal_vec(signals.frozen_corner_keys, &self.next_corner_keys);
        });
    }
}
