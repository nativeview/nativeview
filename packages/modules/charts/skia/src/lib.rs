//! Skia adapter for `nativeview-charts` (`SkiaTableSystem`).
//!
//! Paints Bar, StackedBar, Line, Area, Sparkline, Composed (dual Y-axis), Pie, Donut, Squarified
//! Treemap, and Heatmap charts natively onto [`PluginCanvas`] using `nativeview_charts::geometry`
//! and `PluginCanvas::{measure_text, draw_text}`.

use nativeview_backend_skia::{
    to_skia_color, CompositorTableSystem, PluginCanvas, SkiaTableSystem,
};
use nativeview_charts::geometry::compute_chart_frame;
use nativeview_charts::{
    Chart, ChartKind, ChartPalette, ChartSpec, chart_hover_of, chart_selection_of,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use skia_safe::{RRect, Rect};

mod paint;
mod regions;

/// `SkiaTableSystem` plugin drawing [`Chart`] (`nv.chart`) nodes natively via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct ChartSkiaSystem;

impl CompositorTableSystem for ChartSkiaSystem {
    fn slot(&self) -> TableSlot {
        Chart::slot()
    }
}

impl SkiaTableSystem for ChartSkiaSystem {

    fn composites_src_over(&self) -> bool {
        true
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let Some(row) = store.try_row::<Chart>(node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }
        let Some(spec_view) = store.resource::<ChartSpec>(row.spec()) else {
            return false;
        };
        let spec = spec_view.to_owned();
        let palette = store
            .resource::<ChartPalette>(row.palette())
            .unwrap_or_default();
        let frame = compute_chart_frame(&spec, w, h);
        let plot = frame.plot;

        let bg = paint::fill_paint(to_skia_color(palette.bg));
        target
            .canvas()
            .draw_rrect(RRect::new_rect_xy(Rect::from_wh(w, h), 6.0, 6.0), &bg);

        if let Some(ly) = frame.legend_y {
            paint::paint_legend(&spec, &palette, plot.x, ly, target);
        }

        let selected = chart_selection_of(row);
        let hovered = chart_hover_of(row);
        match spec.kind {
            ChartKind::Bar | ChartKind::StackedBar => {
                paint::paint_bars(&spec, &palette, plot, selected, hovered, target);
            }
            ChartKind::Line | ChartKind::Area | ChartKind::Sparkline => {
                paint::paint_lines(&spec, &palette, plot, selected, hovered, target);
            }
            ChartKind::Composed => {
                paint::paint_composed(&spec, &palette, plot, selected, hovered, target);
            }
            ChartKind::Pie | ChartKind::Donut => {
                regions::paint_pie(&spec, &palette, plot, selected, hovered, target);
            }
            ChartKind::Treemap => {
                regions::paint_treemap(&spec, &palette, plot, selected, hovered, target);
            }
            ChartKind::Heatmap => {
                regions::paint_heatmap(&spec, &palette, plot, selected, hovered, target);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;
