//! TUI [`TuiTableSystem`] leaf adapter painting determinate and indeterminate [`Progress`]
//! (`nv.progress`) bars onto terminal cell grids with eighth-cell sub-block precision and zero
//! hot-path heap allocations.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    CellAttrs, CellMetrics, TuiBackend, TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_progress::policy::progress_default_width;
use nativeview_progress::Progress;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{has_visual_children, Layout, Typography, Visual};

const PARTIAL_BLOCKS: [char; 9] = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉', '█'];
const COMPACT_DETERMINATE: [char; 5] = ['○', '◔', '◑', '◕', '●'];
const SPINNER_FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

const DEFAULT_ACCENT: ColorRgba = ColorRgba::rgb(59, 130, 246);
const TRACK_DARK: ColorRgba = ColorRgba::rgb(71, 85, 105);
const TRACK_LIGHT: ColorRgba = ColorRgba::rgb(203, 213, 225);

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
        let cols = (progress_default_width() / self.metrics.cell_width)
            .round()
            .max(6.0);
        Some(Size {
            width: cols * self.metrics.cell_width,
            height: self.metrics.cell_height,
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
        let fg = row
            .tint()
            .map(|c| ColorRgba::from_u32(c.to_word()))
            .unwrap_or_else(|| {
            let inherited = painter.inherited_text_color();
            if inherited.a > 0 {
                inherited
            } else {
                DEFAULT_ACCENT
            }
        });
        let track_fg = if painter.is_dark_color_scheme() {
            TRACK_DARK
        } else {
            TRACK_LIGHT
        };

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
                let total_eighths = ((clamped * f32::from(bar_w) * 8.0).round() as usize)
                    .min(usize::from(bar_w) * 8);
                let full_cells = total_eighths / 8;
                let rem_eighths = total_eighths % 8;

                for i in 0..usize::from(bar_w) {
                    let x = bar_x.saturating_add(i as u16);
                    if i < full_cells {
                        painter.put_char(x, row_y, '█', fg, None, CellAttrs::NONE);
                    } else if i == full_cells && rem_eighths > 0 {
                        painter.put_char(
                            x,
                            row_y,
                            PARTIAL_BLOCKS[rem_eighths],
                            fg,
                            None,
                            CellAttrs::NONE,
                        );
                    } else {
                        painter.put_char(x, row_y, '░', track_fg, None, CellAttrs::NONE);
                    }
                }
            }
            None => {
                let bw = usize::from(bar_w);
                let pulse_w = (bw / 3).max(1);
                let travel = bw.saturating_sub(pulse_w);
                let pulse_start = if travel == 0 {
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
}
