//! Terminal (`TuiTableSystem`) leaf for `nativeview-date-text` (`nv.date_text`).
//!
//! Formats [`DateText`] rows into [`StackTextBuf`] (zero heap allocations) and paints them onto
//! [`TuiPainter`] honoring `Typography` color, font weight, font style, and horizontal alignment,
//! with cell-multiple intrinsic sizing via [`DateTextTuiMeasureHook`].
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_date_text_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    ensure_min_contrast, measure_single_line_cols, rgba_to_color, CellAttrs, CellMetrics,
    TuiBackend, TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_date_text::{DateText, StackTextBuf};
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{paint_watched_slots, FontStyle, Layout, TextAlign, TextDecoration, Typography, Visual};

const DEFAULT_FG_DARK: ColorRgba = ColorRgba::rgb(241, 245, 249);
const DEFAULT_FG_LIGHT: ColorRgba = ColorRgba::rgb(15, 23, 42);

#[inline]
fn has_explicit_inherited_color(store: &NodeStore, mut node: NodeId) -> bool {
    while let Some(parent) = store.parent(node) {
        if parent == node {
            break;
        }
        if store
            .try_row::<Typography>(parent)
            .is_some_and(|t| t.is_color_explicit())
            || store.semantic_color_bindings(parent).is_some()
        {
            return true;
        }
        node = parent;
    }
    false
}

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
        let (measured_cols, _) = measure_single_line_cols(ctx.text_measurer, text);
        let metrics = self.metrics.resolve_from_measurer(ctx.text_measurer);
        let cols = measured_cols.max(usize::from(!text.is_empty()));
        Some(Size {
            width: (cols as f32) * metrics.cell_width,
            height: metrics.cell_height,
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
        paint_watched_slots()
    }
}

impl TuiTableSystem for DateTextTuiSystem {
    #[inline]
    fn may_be_time_varying(&self) -> bool {
        true
    }

    #[inline]
    fn is_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        let Some(row) = store.try_row::<DateText>(node) else {
            return false;
        };
        if !row.is_time_varying() {
            return false;
        }
        let now_s = resolve_now_epoch_s(self.pinned_epoch_s);
        nativeview_date_text::next_date_text_change_ms_with_options(
            row.start_epoch_s(),
            row.target_epoch_s(),
            row.mode(),
            row.relative_style(),
            row.time_zone(),
            row.fallback().is_empty(),
            now_s.saturating_mul(1_000),
        )
        .is_some()
    }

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

        let inner = painter.content_rect(store, node);
        if inner.is_empty() {
            return false;
        }
        let ty = inner.y.saturating_add(inner.height.saturating_sub(1) / 2);

        let typo = store.try_row::<Typography>(node);
        let fg = if let Some(explicit) = typo.as_ref().filter(|t| t.is_color_explicit()) {
            rgba_to_color(explicit.color())
        } else {
            let base = {
                let inherited = painter.inherited_text_color();
                if inherited.a > 0 && has_explicit_inherited_color(store, node) {
                    inherited
                } else if painter.is_dark_color_scheme() {
                    DEFAULT_FG_DARK
                } else {
                    DEFAULT_FG_LIGHT
                }
            };
            ensure_min_contrast(base, painter.bg_rgba_at(inner.x, ty), 4.5)
        };

        let mut attrs = CellAttrs::NONE;
        let align = if let Some(t) = typo.as_ref() {
            if t.font_weight() >= 600 {
                attrs = attrs.union(CellAttrs::BOLD);
            }
            if matches!(t.font_style(), FontStyle::Italic | FontStyle::Oblique) {
                attrs = attrs.union(CellAttrs::ITALIC);
            }
            let deco = t.text_decoration();
            if deco.contains(TextDecoration::UNDERLINE) {
                attrs = attrs.union(CellAttrs::UNDERLINE);
            }
            if deco.contains(TextDecoration::LINE_THROUGH) {
                attrs = attrs.union(CellAttrs::STRIKE);
            }
            t.text_align()
        } else {
            TextAlign::Start
        };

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
mod tests;
