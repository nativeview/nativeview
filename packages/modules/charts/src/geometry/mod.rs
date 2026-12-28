//! Shared deterministic chart geometry consumed by SVG, Skia, TUI, and native renderers so plot
//! margins, bars, curves, dual-axis composed charts, pies/donuts, treemaps, heatmaps, and
//! hit-testing match identically across every platform.

pub mod cartesian;
pub mod curve;
pub mod hit_test;
pub mod pie;

pub use cartesian::{
    BarRect, HeatmapCellRect, HeatmapLayout, category_count, compute_bar_rects,
    compute_bar_rects_dual, compute_heatmap_layout, compute_line_series, compute_line_series_dual,
    compute_line_series_into, compute_secondary_value_axis, compute_treemap_for_spec,
    compute_value_axis, line_x_at,
};
pub use curve::{
    CubicScratch, CubicSegment, compute_monotone_cubic_into, compute_monotone_cubic_segments,
    compute_monotone_cubic_with_scratch, sample_cubic_polyline,
};
pub use hit_test::{ChartHit, ChartHitCache, hit_test_chart, hit_test_chart_cached, hit_test_chart_detail};
pub use pie::{PieLayout, PieSliceArc, compute_pie_layout};

use crate::axes::PlotRect;
use crate::desc::ChartKind;
use crate::model::ChartSpec;

/// Computed outer dimensions, inner plot rectangle, and optional legend baseline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartFrame {
    /// Clamped outer chart width in logical pixels.
    pub width: f32,
    /// Clamped outer chart height in logical pixels.
    pub height: f32,
    /// Inner plot drawing area after reserving axis, title, and legend margins.
    pub plot: PlotRect,
    /// Baseline Y coordinate of the top series/slice legend when shown.
    pub legend_y: Option<f32>,
}

/// Computes plot margins and inner rectangle for `spec` inside `(width, height)`.
pub fn compute_chart_frame(spec: &ChartSpec, width: f32, height: f32) -> ChartFrame {
    let w = if width.is_finite() && width > 1.0 { width } else { 640.0 };
    let h = if height.is_finite() && height > 1.0 { height } else { 320.0 };

    if spec.kind == ChartKind::Sparkline {
        let pad = 2.0f32.min(w * 0.1).min(h * 0.1);
        return ChartFrame {
            width: w,
            height: h,
            plot: PlotRect::new(pad, pad, (w - pad * 2.0).max(1.0), (h - pad * 2.0).max(1.0)),
            legend_y: None,
        };
    }

    let has_legend = spec.show_legend
        && !spec.series.is_empty()
        && (spec.kind.is_cartesian() || spec.kind.is_polar());
    let top = if has_legend {
        28.0
    } else if spec.show_bar_labels && !spec.horizontal && spec.kind.is_cartesian() {
        20.0
    } else {
        12.0
    };
    let legend_y = has_legend.then_some(14.0);

    let (left, right, bottom) = match spec.kind {
        ChartKind::Treemap => (4.0, 4.0, 4.0),
        ChartKind::Pie | ChartKind::Donut => (12.0, 12.0, 12.0),
        ChartKind::Heatmap => {
            let l = if spec.y_labels.is_empty() { 12.0 } else { 72.0 }
                + if !spec.y_title.is_empty() { 14.0 } else { 0.0 };
            let b = if spec.x_labels.is_empty() { 12.0 } else { 26.0 }
                + if !spec.x_title.is_empty() { 14.0 } else { 0.0 };
            (l, 12.0, b)
        }
        ChartKind::Bar | ChartKind::StackedBar if spec.horizontal => {
            let l = if spec.show_axes && !spec.x_labels.is_empty() {
                84.0
            } else if spec.show_axes {
                44.0
            } else {
                12.0
            } + if spec.show_axes && !spec.y_title.is_empty() { 14.0 } else { 0.0 };
            let r = if spec.show_bar_labels { 44.0 } else { 20.0 };
            let b = if spec.show_axes {
                if !spec.x_title.is_empty() { 40.0 } else { 26.0 }
            } else {
                10.0
            };
            (l, r, b)
        }
        _ => {
            let l = if spec.show_axes {
                if !spec.y_title.is_empty() { 68.0 } else { 54.0 }
            } else {
                10.0
            };
            let r = if spec.show_axes && spec.has_secondary_y_axis() {
                if !spec.y2_title.is_empty() { 68.0 } else { 54.0 }
            } else {
                16.0
            };
            let b = if spec.show_axes {
                if !spec.x_title.is_empty() { 40.0 } else { 28.0 }
            } else {
                10.0
            };
            (l, r, b)
        }
    };

    let pw = (w - left - right).max(1.0);
    let ph = (h - top - bottom).max(1.0);
    ChartFrame { width: w, height: h, plot: PlotRect::new(left, top, pw, ph), legend_y }
}
