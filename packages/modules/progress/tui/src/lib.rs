//! TUI [`TuiTableSystem`] leaf adapter painting determinate and indeterminate [`Progress`]
//! (`nv.progress`) bars onto terminal cell grids with eighth-cell sub-block precision and zero
//! hot-path heap allocations.
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_progress_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    ensure_min_contrast, muted_glyph_color, rgba_to_color, CellAttrs, CellMetrics, TuiBackend,
    TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_progress::policy::progress_default_width;
use nativeview_progress::Progress;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{has_visual_children, Layout, Typography, Visual};

const PARTIAL_BLOCKS: [char; 9] = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉', '█'];
const RTL_PARTIAL_BLOCKS: [char; 9] = [' ', '▕', '▕', '▐', '▐', '▐', '█', '█', '█'];
const COMPACT_DETERMINATE: [char; 5] = ['○', '◔', '◑', '◕', '●'];
const SPINNER_FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

const DEFAULT_ACCENT: ColorRgba = ColorRgba::rgb(59, 130, 246);

/// Cell-multiple [`LeafMeasureHook`] for standalone `nv.progress` nodes on terminal grids.
pub struct ProgressTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for ProgressTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl ProgressTuiMeasureHook {
    /// Creates a progress measure hook aligned to `metrics`.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for ProgressTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        if has_visual_children(ctx.store, ctx.node) {
            return None;
        }
        let _row = ctx.store.try_row::<Progress>(ctx.node)?;
        let metrics = self.metrics.resolve_from_measurer(ctx.text_measurer);
        let cols = (progress_default_width() / metrics.cell_width)
            .round()
            .max(6.0);
        Some(Size {
            width: cols * metrics.cell_width,
            height: metrics.cell_height,
        })
    }
}

/// [`TuiTableSystem`] plugin painting standalone [`Progress`] (`nv.progress`) bars on a terminal
/// cell grid.
#[derive(Debug, Default, Clone, Copy)]
pub struct ProgressTuiSystem {
    fixed_now_ms: Option<i64>,
}

impl ProgressTuiSystem {
    /// Creates a plugin reading the system wall clock for timer-interval and indeterminate bars.
    #[inline]
    pub const fn new() -> Self {
        Self { fixed_now_ms: None }
    }

    /// Creates a plugin pinned to `epoch_ms` for deterministic rendering and tests.
    #[inline]
    pub const fn with_fixed_now_ms(epoch_ms: i64) -> Self {
        Self {
            fixed_now_ms: Some(epoch_ms),
        }
    }

    #[inline]
    fn current_epoch_ms(&self) -> i64 {
        if let Some(fixed) = self.fixed_now_ms {
            return fixed;
        }
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64)
    }
}

impl CompositorTableSystem for ProgressTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Progress::slot()
    }

    #[inline]
    fn invalidates_on_children(&self) -> bool {
        true
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Visual::slot().bit() | Typography::slot().bit() | Layout::slot().bit())
    }
}

impl TuiTableSystem for ProgressTuiSystem {
    #[inline]
    fn may_be_time_varying(&self) -> bool {
        true
    }

    fn is_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Progress>(node) else {
            return false;
        };
        if row.indeterminate() {
            return true;
        }
        row.has_timer_interval() && self.current_epoch_ms().div_euclid(1_000) < row.timer_end_s()
    }

    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Progress>(node) else {
            return false;
        };
        if painter.width() == 0 || painter.height() == 0 {
            return false;
        }

        let inner = painter.content_rect(store, node);
        let row_y = inner.y.saturating_add(inner.height.saturating_sub(1) / 2);
        let cell_bg = painter.bg_rgba_at(inner.x, row_y);
        let raw_fg = row.tint().map(rgba_to_color).unwrap_or_else(|| {
            let inherited = painter.inherited_text_color();
            if inherited.a > 0 {
                inherited
            } else {
                DEFAULT_ACCENT
            }
        });
        let fg = ensure_min_contrast(raw_fg, cell_bg, 3.0);
        let track_fg = ensure_min_contrast(
            muted_glyph_color(painter.is_dark_color_scheme()),
            cell_bg,
            3.0,
        );
        let is_rtl = painter.is_rtl(store, node);

        let now_ms = self.current_epoch_ms();
        let now_s = now_ms.div_euclid(1_000);
        let frac = row.fraction_at(now_s);

        // Compact / circular indicator when constrained to 1–2 columns.
        if inner.width <= 2 {
            let ch = match frac {
                Some(f) => {
                    let idx = ((f.clamp(0.0, 1.0) * 4.0).round() as usize).min(4);
                    COMPACT_DETERMINATE[idx]
                }
                None => {
                    let step = (now_ms.div_euclid(100)).rem_euclid(SPINNER_FRAMES.len() as i64);
                    SPINNER_FRAMES[step as usize]
                }
            };
            painter.put_char(inner.x, row_y, ch, fg, None, CellAttrs::BOLD);
            return true;
        }

        let framed = inner.width >= 6;
        let (bar_x, bar_w) = if framed {
            painter.put_char(inner.x, row_y, '▕', track_fg, None, CellAttrs::NONE);
            painter.put_char(
                inner.x.saturating_add(inner.width - 1),
                row_y,
                '▏',
                track_fg,
                None,
                CellAttrs::NONE,
            );
            (inner.x.saturating_add(1), inner.width - 2)
        } else {
            (inner.x, inner.width)
        };

        match frac {
            Some(f) => {
                let clamped = f.clamp(0.0, 1.0);
                let bw = usize::from(bar_w);
                let total_eighths =
                    ((clamped * f32::from(bar_w) * 8.0).round() as usize).min(bw * 8);
                let full_cells = total_eighths / 8;
                let rem_eighths = total_eighths % 8;

                for i in 0..bw {
                    let x = bar_x.saturating_add(i as u16);
                    let logical_i = if is_rtl { bw - 1 - i } else { i };
                    if logical_i < full_cells {
                        painter.put_char(x, row_y, '█', fg, None, CellAttrs::NONE);
                    } else if logical_i == full_cells && rem_eighths > 0 {
                        let glyph = if is_rtl {
                            RTL_PARTIAL_BLOCKS[rem_eighths]
                        } else {
                            PARTIAL_BLOCKS[rem_eighths]
                        };
                        painter.put_char(x, row_y, glyph, fg, None, CellAttrs::NONE);
                    } else {
                        painter.put_char(x, row_y, '░', track_fg, None, CellAttrs::NONE);
                    }
                }
            }
            None => {
                let bw = usize::from(bar_w);
                let pulse_w = (bw / 3).max(1);
                let travel = bw.saturating_sub(pulse_w);
                let raw_start = if travel == 0 {
                    0
                } else {
                    let period = travel * 2;
                    let step = (now_ms.div_euclid(100)).rem_euclid(period as i64) as usize;
                    if step <= travel {
                        step
                    } else {
                        period - step
                    }
                };
                let pulse_start = if is_rtl {
                    travel.saturating_sub(raw_start)
                } else {
                    raw_start
                };
                for i in 0..bw {
                    let x = bar_x.saturating_add(i as u16);
                    if i >= pulse_start && i < pulse_start + pulse_w {
                        painter.put_char(x, row_y, '▓', fg, None, CellAttrs::BOLD);
                    } else {
                        painter.put_char(x, row_y, '░', track_fg, None, CellAttrs::NONE);
                    }
                }
            }
        }

        true
    }
}

/// Registers [`ProgressTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(ProgressTuiSystem::new());
}

/// Registers both [`ProgressTuiSystem`] and [`ProgressTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    let metrics = backend.metrics();
    backend.register_table_system(ProgressTuiSystem::new());
    backend.register_measure_hook(
        Progress::slot(),
        Arc::new(ProgressTuiMeasureHook::new(metrics)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_engine::StoreBackend;
    use nativeview_progress::ProgressValue;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{FlexDirection, Layout};

    #[test]
    fn determinate_subblock_compact_and_indeterminate_render_cleanly() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(20.0 * 8.0))
                .height(Length::points(6.0 * 16.0));

            // 50% on 10 cells -> ▕████░░░░▏
            let p50 = tx.create();
            tx.edit::<Layout>(p50)
                .width(Length::points(10.0 * 8.0))
                .height(Length::points(16.0));
            ProgressValue {
                value: 0.5,
                total: 1.0,
                ..Default::default()
            }
            .write(&mut tx, p50);

            // 53.125% on 10 cells (8 inner -> 4.25 cells -> 4 full + ▎)
            let p_frac = tx.create();
            tx.edit::<Layout>(p_frac)
                .width(Length::points(10.0 * 8.0))
                .height(Length::points(16.0));
            ProgressValue {
                value: 4.25,
                total: 8.0,
                ..Default::default()
            }
            .write(&mut tx, p_frac);

            // Compact 1-cell circular at 50% -> ◑
            let p_compact = tx.create();
            tx.edit::<Layout>(p_compact)
                .width(Length::points(8.0))
                .height(Length::points(16.0));
            ProgressValue {
                value: 0.5,
                total: 1.0,
                ..Default::default()
            }
            .write(&mut tx, p_compact);

            // Indeterminate 10-cell bar
            let p_ind = tx.create();
            tx.edit::<Layout>(p_ind)
                .width(Length::points(10.0 * 8.0))
                .height(Length::points(16.0));
            ProgressValue {
                indeterminate: true,
                ..Default::default()
            }
            .write(&mut tx, p_ind);

            tx.set_children(NodeId::ROOT, &[p50, p_frac, p_compact, p_ind]);
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(20, 6);
        backend.register_table_system(ProgressTuiSystem::with_fixed_now_ms(0));
        backend.register_measure_hook(
            Progress::slot(),
            Arc::new(ProgressTuiMeasureHook::new(backend.metrics())),
        );
        backend.commit(&store, &changes).expect("commit");
        let t0 = backend.snapshot_text();
        assert!(t0.contains("▕████░░░░▏"), "expected 50% bar in:\n{t0}");
        assert!(t0.contains("▕████▎░░░▏"), "expected fractional sub-block bar in:\n{t0}");
        assert!(t0.contains('◑'), "expected compact 50% glyph in:\n{t0}");
        assert!(t0.contains("▕▓▓░░░░░░▏"), "expected indeterminate bar at t=0 in:\n{t0}");

        // Advance fixed clock by 300ms -> pulse glides right.
        backend.register_table_system(ProgressTuiSystem::with_fixed_now_ms(300));
        backend.paint_with_store(&store);
        let t1 = backend.snapshot_text();
        assert!(t1.contains("▕░░░▓▓░░░▏"), "expected shifted indeterminate pulse in:\n{t1}");
    }

    #[test]
    fn rtl_time_varying_ticking_and_light_mode_contrast() {
        use nativeview_backend_tui::contrast_ratio;
        use nativeview_store::Rgba;
        use nativeview_tables::tables::Direction;

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (det_id, ind_id, timer_id, rtl_id);
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(20.0 * 8.0))
                .height(Length::points(6.0 * 16.0));
            tx.edit::<Visual>(NodeId::ROOT).background(Rgba::from(ColorRgba::WHITE));

            det_id = tx.create();
            tx.edit::<Layout>(det_id)
                .width(Length::points(10.0 * 8.0))
                .height(Length::points(16.0));
            ProgressValue {
                value: 0.5,
                total: 1.0,
                tint: Some(Rgba::from(ColorRgba::rgb(0x11, 0xBF, 0xF0))),
                ..Default::default()
            }
            .write(&mut tx, det_id);

            rtl_id = tx.create();
            tx.edit::<Layout>(rtl_id)
                .direction(Direction::Rtl)
                .width(Length::points(10.0 * 8.0))
                .height(Length::points(16.0));
            ProgressValue {
                value: 0.5,
                total: 1.0,
                ..Default::default()
            }
            .write(&mut tx, rtl_id);

            ind_id = tx.create();
            tx.edit::<Layout>(ind_id)
                .direction(Direction::Rtl)
                .width(Length::points(10.0 * 8.0))
                .height(Length::points(16.0));
            ProgressValue {
                indeterminate: true,
                ..Default::default()
            }
            .write(&mut tx, ind_id);

            timer_id = tx.create();
            tx.edit::<Layout>(timer_id)
                .width(Length::points(10.0 * 8.0))
                .height(Length::points(16.0));
            ProgressValue {
                timer_start_s: 1_000,
                timer_end_s: 1_010,
                ..Default::default()
            }
            .write(&mut tx, timer_id);

            tx.set_children(NodeId::ROOT, &[det_id, rtl_id]);
            tx.commit_into(&mut changes);
        }

        let sys_mid = ProgressTuiSystem::with_fixed_now_ms(1_005_000);
        let sys_done = ProgressTuiSystem::with_fixed_now_ms(1_010_000);
        assert!(!sys_mid.is_time_varying(&store, det_id));
        assert!(sys_mid.is_time_varying(&store, ind_id));
        assert!(sys_mid.is_time_varying(&store, timer_id));
        assert!(!sys_done.is_time_varying(&store, timer_id));

        // Only determinate bars -> needs_next_frame() is false (0% idle CPU).
        let mut backend = TuiBackend::new(20, 6);
        backend.set_default_bg(ColorRgba::WHITE);
        backend.register_table_system(ProgressTuiSystem::with_fixed_now_ms(0));
        backend.commit(&store, &changes).expect("commit det");
        assert!(!backend.needs_next_frame(), "determinate bars must not request ticks");

        let text = backend.snapshot_text();
        assert!(text.contains("▕░░░░████▏"), "RTL 50% bar must fill right-to-left:\n{text}");

        // Light mode contrast for both cyan tint (#11BFF0) and unfilled track against #FFFFFF >= 3.0:1.
        let fill_cell = backend.grid().get(1, 0).expect("fill cell");
        let track_cell = backend.grid().get(8, 0).expect("track cell");
        let fg_fill = fill_cell.fg.to_rgb().expect("rgb fill");
        let fg_track = track_cell.fg.to_rgb().expect("rgb track");
        assert!(
            contrast_ratio(ColorRgba::rgb(fg_fill.0, fg_fill.1, fg_fill.2), ColorRgba::WHITE) >= 3.0,
            "Light progress fill must meet >= 3.0:1 contrast"
        );
        assert!(
            contrast_ratio(ColorRgba::rgb(fg_track.0, fg_track.1, fg_track.2), ColorRgba::WHITE) >= 3.0,
            "Light progress track must meet >= 3.0:1 contrast"
        );

        // Attach indeterminate bar -> needs_next_frame() becomes true, RTL pulse starts on right.
        {
            let mut tx = store.tx();
            tx.set_children(NodeId::ROOT, &[det_id, rtl_id, ind_id]);
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("commit ind");
        assert!(backend.needs_next_frame(), "indeterminate bar must request animation ticks");
        let rtl_ind = backend.snapshot_text();
        assert!(rtl_ind.contains("▕░░░░░░▓▓▏"), "RTL indeterminate pulse starts on right:\n{rtl_ind}");
        assert!(backend.advance_animations(&store, 0.1));
    }
}
