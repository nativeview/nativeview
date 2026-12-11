//! Terminal (`TuiTableSystem`) leaf for `nativeview-date-text` (`nv.date_text`).
//!
//! Formats [`DateText`] rows into [`StackTextBuf`] (zero heap allocations) and paints them onto
//! [`TuiPainter`] honoring `Typography` color, font weight, font style, and horizontal alignment,
//! with cell-multiple intrinsic sizing via [`DateTextTuiMeasureHook`].

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    rgba_to_color, str_display_width, CellAttrs, CellMetrics, TuiBackend, TuiPainter,
    TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_date_text::{DateText, StackTextBuf};
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{FontStyle, Layout, TextAlign, Typography, Visual};

const DEFAULT_FG_DARK: ColorRgba = ColorRgba::rgb(241, 245, 249);
const DEFAULT_FG_LIGHT: ColorRgba = ColorRgba::rgb(15, 23, 42);

#[inline]
fn resolve_now_epoch_s(pinned: Option<i64>) -> i64 {
    pinned.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64)
    })
}

/// Cell-multiple [`LeafMeasureHook`] for [`DateText`] (`nv.date_text`) nodes on terminal grids.
#[derive(Debug, Clone, Copy)]
pub struct DateTextTuiMeasureHook {
    metrics: CellMetrics,
    pinned_epoch_s: Option<i64>,
}

impl Default for DateTextTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl DateTextTuiMeasureHook {
    /// Creates a measure hook aligned to `metrics` reading the system wall clock.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self {
            metrics,
            pinned_epoch_s: None,
        }
    }

    /// Creates a measure hook pinned to `epoch_s` for deterministic layout and tests.
    #[inline]
    pub const fn with_fixed_now(metrics: CellMetrics, epoch_s: i64) -> Self {
        Self {
            metrics,
            pinned_epoch_s: Some(epoch_s),
        }
    }
}

impl LeafMeasureHook for DateTextTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let row = ctx.store.try_row::<DateText>(ctx.node)?;
        let now_s = resolve_now_epoch_s(self.pinned_epoch_s);
        let mut stack = StackTextBuf::new();
        let text = row.resolve_str(now_s, &mut stack);
        let cols = str_display_width(text, true).max(usize::from(!text.is_empty()));
        Some(Size {
            width: (cols as f32) * self.metrics.cell_width,
            height: self.metrics.cell_height,
        })
    }
}

/// [`TuiTableSystem`] plugin painting [`DateText`] (`nv.date_text`) strings onto terminal cell
/// grids with zero hot-path heap allocations.
#[derive(Debug, Default, Clone, Copy)]
pub struct DateTextTuiSystem {
    pinned_epoch_s: Option<i64>,
}

impl DateTextTuiSystem {
    /// Creates a plugin reading the system wall clock at paint time.
    #[inline]
    pub const fn new() -> Self {
        Self {
            pinned_epoch_s: None,
        }
    }

    /// Creates a plugin pinned to `epoch_s` for deterministic rendering and tests.
    #[inline]
    pub const fn with_fixed_now(epoch_s: i64) -> Self {
        Self {
            pinned_epoch_s: Some(epoch_s),
        }
    }

    /// Returns `true` when `node`'s [`DateText`] row depends on the live wall clock.
    #[inline]
    pub fn is_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        store
            .try_row::<DateText>(node)
            .is_some_and(|row| row.is_time_varying())
    }
}

impl CompositorTableSystem for DateTextTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        DateText::slot()
    }

    #[inline]
    fn suppresses_text_content(&self) -> bool {
        true
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Typography::slot().bit() | Visual::slot().bit() | Layout::slot().bit())
    }
}

impl TuiTableSystem for DateTextTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let Some(row) = store.try_row::<DateText>(node) else {
            return false;
        };
        if painter.width() == 0 || painter.height() == 0 {
            return false;
        }

        let now_s = resolve_now_epoch_s(self.pinned_epoch_s);
        let mut stack = StackTextBuf::new();
        let text = row.resolve_str(now_s, &mut stack);
        if text.is_empty() {
            return false;
        }

        let typo = store.try_row::<Typography>(node);
        let fg = typo
            .as_ref()
            .filter(|t| t.is_color_explicit())
            .map(|t| rgba_to_color(t.color()))
            .unwrap_or_else(|| {
                let inherited = painter.inherited_text_color();
                if inherited.a > 0 {
                    inherited
                } else if painter.is_dark_color_scheme() {
                    DEFAULT_FG_DARK
                } else {
                    DEFAULT_FG_LIGHT
                }
            });

        let mut attrs = CellAttrs::NONE;
        let align = if let Some(t) = typo.as_ref() {
            if t.font_weight() >= 600 {
                attrs = attrs.union(CellAttrs::BOLD);
            }
            if matches!(t.font_style(), FontStyle::Italic | FontStyle::Oblique) {
                attrs = attrs.union(CellAttrs::ITALIC);
            }
            t.text_align()
        } else {
            TextAlign::Start
        };

        let inner = painter.content_rect(store, node);
        if inner.is_empty() {
            return false;
        }

        let is_rtl = painter.is_rtl(store, node);
        let text_cols = painter.measure_text_cols(text).min(usize::from(u16::MAX)) as u16;
        let slack = inner.width.saturating_sub(text_cols);
        let offset_x = match align {
            TextAlign::Center => slack / 2,
            TextAlign::Right => slack,
            TextAlign::Left | TextAlign::Justify => 0,
            TextAlign::Start => {
                if is_rtl {
                    slack
                } else {
                    0
                }
            }
            TextAlign::End => {
                if is_rtl {
                    0
                } else {
                    slack
                }
            }
        };

        let tx = inner.x.saturating_add(offset_x);
        let ty = inner.y.saturating_add(inner.height.saturating_sub(1) / 2);
        painter.with_clip(inner, |p| p.draw_text(tx, ty, text, fg, attrs));
        true
    }
}

/// Registers [`DateTextTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(DateTextTuiSystem::new());
}

/// Registers both [`DateTextTuiSystem`] and [`DateTextTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    let metrics = backend.metrics();
    backend.register_table_system(DateTextTuiSystem::new());
    backend.register_measure_hook(
        DateText::slot(),
        Arc::new(DateTextTuiMeasureHook::new(metrics)),
    );
}

/// Registers deterministic [`DateTextTuiSystem`] and [`DateTextTuiMeasureHook`] pinned to
/// `epoch_s` on `backend` (for tests and deterministic snapshots).
pub fn register_on_with_fixed_now<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>, epoch_s: i64) {
    let metrics = backend.metrics();
    backend.register_table_system(DateTextTuiSystem::with_fixed_now(epoch_s));
    backend.register_measure_hook(
        DateText::slot(),
        Arc::new(DateTextTuiMeasureHook::with_fixed_now(metrics, epoch_s)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_tui::TermColor;
    use nativeview_date_text::{DateTextMode, DateTextValue};
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
    use nativeview_tables::tables::{AlignItems, FlexDirection};

    #[test]
    fn paints_all_six_modes_cell_multiples_typography_and_untruncated_long_fallback() {
        let long_fb = format!("{}TAIL", "x".repeat(70));
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (countdown, timer, rel, off, time_n, date_n, styled, fb_node);
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .width(Length::points(80.0 * 8.0))
                .height(Length::points(10.0 * 16.0));

            countdown = tx.create();
            DateTextValue {
                start_epoch_s: 1_000,
                target_epoch_s: 1_095,
                mode: DateTextMode::BoundedCountdown,
                fallback: "0:00".into(),
            }
            .write(&mut tx, countdown);

            timer = tx.create();
            DateTextValue {
                start_epoch_s: 1_000,
                target_epoch_s: 0,
                mode: DateTextMode::Timer,
                fallback: String::new(),
            }
            .write(&mut tx, timer);

            rel = tx.create();
            DateTextValue {
                start_epoch_s: 0,
                target_epoch_s: 1_030 + 135 * 60,
                mode: DateTextMode::Relative,
                fallback: String::new(),
            }
            .write(&mut tx, rel);

            off = tx.create();
            DateTextValue {
                start_epoch_s: 0,
                target_epoch_s: 1_030 - 300,
                mode: DateTextMode::Offset,
                fallback: String::new(),
            }
            .write(&mut tx, off);

            time_n = tx.create();
            DateTextValue {
                start_epoch_s: 0,
                target_epoch_s: 1_709_215_509, // 2024-02-29T14:05:09Z
                mode: DateTextMode::Time,
                fallback: String::new(),
            }
            .write(&mut tx, time_n);

            date_n = tx.create();
            DateTextValue {
                start_epoch_s: 0,
                target_epoch_s: 1_709_215_509,
                mode: DateTextMode::Date,
                fallback: String::new(),
            }
            .write(&mut tx, date_n);

            styled = tx.create();
            tx.edit::<Layout>(styled)
                .width(Length::points(20.0 * 8.0))
                .height(Length::points(16.0));
            tx.edit::<Typography>(styled)
                .font_weight(700)
                .font_style(FontStyle::Italic)
                .text_align(TextAlign::Right)
                .color(Rgba::rgb(255, 80, 40));
            DateTextValue {
                start_epoch_s: 0,
                target_epoch_s: 1_709_215_509,
                mode: DateTextMode::Time,
                fallback: String::new(),
            }
            .write(&mut tx, styled);

            fb_node = tx.create();
            DateTextValue {
                start_epoch_s: 0,
                target_epoch_s: 0,
                mode: DateTextMode::Timer,
                fallback: long_fb.clone(),
            }
            .write(&mut tx, fb_node);

            tx.set_children(
                NodeId::ROOT,
                &[countdown, timer, rel, off, time_n, date_n, styled, fb_node],
            );
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(80, 10);
        register_on_with_fixed_now(&mut backend, 1_030);
        backend.commit(&store, &changes).expect("commit");

        // Measure hook returns exact cell multiples matching formatted display width.
        let cd_rect = backend.layout_of(countdown).expect("countdown rect");
        assert_eq!(cd_rect.width, 4.0 * 8.0, "1:05 is 4 cells wide");
        assert_eq!(cd_rect.height, 16.0, "single row height");
        let date_rect = backend.layout_of(date_n).expect("date rect");
        assert_eq!(date_rect.width, 10.0 * 8.0, "2024-02-29 is 10 cells wide");

        let snap = backend.snapshot_text();
        assert!(snap.contains("1:05"), "expected countdown 1:05:\n{snap}");
        assert!(snap.contains("0:30"), "expected elapsed timer 0:30:\n{snap}");
        assert!(snap.contains("2h 15m"), "expected relative 2h 15m:\n{snap}");
        assert!(snap.contains("-5m"), "expected offset -5m:\n{snap}");
        assert!(snap.contains("14:05"), "expected UTC time 14:05:\n{snap}");
        assert!(snap.contains("2024-02-29"), "expected UTC date:\n{snap}");
        assert!(snap.contains(&long_fb), "expected untruncated >64 B fallback:\n{snap}");

        // Right-aligned styled row (row 6, width 20, "14:05" width 5 -> starts at col 15) has
        // explicit color, BOLD, and ITALIC attributes.
        let cell = backend.grid().get(15, 6).expect("styled cell");
        assert_eq!(backend.grid().glyph_str(15, 6), "1");
        assert_eq!(cell.fg, TermColor::Rgb(255, 80, 40));
        assert!(cell.attrs.contains(CellAttrs::BOLD));
        assert!(cell.attrs.contains(CellAttrs::ITALIC));

        // Time-varying classification matches DateText contract.
        let sys = DateTextTuiSystem::with_fixed_now(1_030);
        assert!(sys.is_time_varying(&store, countdown));
        assert!(!sys.is_time_varying(&store, date_n));
        assert!(!sys.is_time_varying(&store, fb_node));
    }
}
