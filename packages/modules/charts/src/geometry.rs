//! Shared deterministic chart geometry consumed by both SVG (`svg`) and native Skia
//! (`nativeview-charts-skia`) renderers so plot margins, bars, polylines, treemaps, and heatmaps match
//! identically across every platform.

use crate::axes::{AxisLayout, AxisScale, PlotRect, compute_nice_axis};
use crate::desc::{AXIS_Y, ChartKind};
use crate::palette::ChartColorSlot;
use crate::model::ChartSpec;
use crate::treemap::{
    TreemapGroupInput, TreemapLayout, TreemapTileInput, layout_treemap,
};

/// Computed outer dimensions, inner plot rectangle, and optional legend baseline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartFrame {
    /// Clamped outer chart width in logical pixels.
    pub width: f32,
    /// Clamped outer chart height in logical pixels.
    pub height: f32,
    /// Inner plot drawing area after reserving axis, title, and legend margins.
    pub plot: PlotRect,
    /// Baseline Y coordinate of the top series legend when shown.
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

    let has_legend = spec.show_legend && !spec.series.is_empty() && spec.kind.is_cartesian();
    let top = if has_legend { 28.0 } else { 12.0 };
    let legend_y = has_legend.then_some(14.0);

    let (left, right, bottom) = match spec.kind {
        ChartKind::Treemap => (4.0, 4.0, 4.0),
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
            let b = if spec.show_axes {
                if !spec.x_title.is_empty() { 40.0 } else { 26.0 }
            } else {
                10.0
            };
            (l, 20.0, b)
        }
        _ => {
            let l = if spec.show_axes {
                if !spec.y_title.is_empty() { 68.0 } else { 54.0 }
            } else {
                10.0
            };
            let b = if spec.show_axes {
                if !spec.x_title.is_empty() { 40.0 } else { 28.0 }
            } else {
                10.0
            };
            (l, 16.0, b)
        }
    };

    let pw = (w - left - right).max(1.0);
    let ph = (h - top - bottom).max(1.0);
    ChartFrame {
        width: w,
        height: h,
        plot: PlotRect::new(left, top, pw, ph),
        legend_y,
    }
}

/// Computes the numeric value axis for Bar / StackedBar / Line / Area / Sparkline specs.
pub fn compute_value_axis(spec: &ChartSpec, max_ticks: usize) -> AxisLayout {
    let is_log = spec.y_scale == AxisScale::Log10;
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;

    if spec.kind == ChartKind::StackedBar {
        let count = category_count(spec);
        for i in 0..count {
            let mut pos_sum = 0.0f32;
            let mut neg_sum = 0.0f32;
            for s in &spec.series {
                if let Some(pt) = s.points.get(i)
                    && pt.y.is_finite()
                {
                    if pt.y >= 0.0 {
                        pos_sum += pt.y;
                    } else {
                        neg_sum += pt.y;
                    }
                }
            }
            if is_log {
                if pos_sum > 0.0 {
                    lo = lo.min(pos_sum);
                    hi = hi.max(pos_sum);
                }
            } else {
                lo = lo.min(neg_sum);
                hi = hi.max(pos_sum);
            }
        }
    } else {
        for s in &spec.series {
            for pt in &s.points {
                if pt.y.is_finite() && (!is_log || pt.y > 0.0) {
                    lo = lo.min(pt.y);
                    hi = hi.max(pt.y);
                }
            }
        }
    }

    for r in &spec.reference_lines {
        if r.axis == AXIS_Y && r.value.is_finite() && (!is_log || r.value > 0.0) {
            lo = lo.min(r.value);
            hi = hi.max(r.value);
        }
    }

    if !lo.is_finite() || !hi.is_finite() {
        lo = if is_log { 1.0 } else { 0.0 };
        hi = if is_log { 10.0 } else { 1.0 };
    }

    compute_nice_axis(
        lo,
        hi,
        spec.y_scale,
        spec.y_format,
        max_ticks,
        spec.y_min,
        spec.y_max,
    )
}

/// Number of discrete categories across `x_labels` and all `series`.
#[inline]
pub fn category_count(spec: &ChartSpec) -> usize {
    let max_pts = spec.series.iter().map(|s| s.points.len()).max().unwrap_or(0);
    max_pts.max(spec.x_labels.len())
}

/// One positioned bar rectangle in plot coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarRect {
    /// Source series index in `ChartSpec::series`.
    pub series_idx: usize,
    /// Source category / point index within the series.
    pub point_idx: usize,
    /// Left X origin in logical pixels.
    pub x: f32,
    /// Top Y origin in logical pixels.
    pub y: f32,
    /// Bar width in logical pixels.
    pub w: f32,
    /// Bar height in logical pixels.
    pub h: f32,
    /// Semantic fill color slot.
    pub color_slot: ChartColorSlot,
    /// Plotted numeric data value.
    pub value: f32,
}

/// Computes grouped or stacked bar rectangles (vertical or horizontal).
pub fn compute_bar_rects(spec: &ChartSpec, plot: PlotRect, axis: &AxisLayout) -> Vec<BarRect> {
    let cats = category_count(spec);
    let n_series = spec.series.len();
    if cats == 0 || n_series == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(cats * n_series);
    let stacked = spec.kind == ChartKind::StackedBar;
    let zero_frac = axis.map(0.0);

    if spec.horizontal {
        let slot_h = plot.h / cats as f32;
        let pad_y = (slot_h * 0.16).clamp(2.0, 10.0);
        let avail_h = (slot_h - pad_y * 2.0).max(2.0);
        let zero_x = plot.x + zero_frac * plot.w;

        for ci in 0..cats {
            let base_y = plot.y + ci as f32 * slot_h + pad_y;
            if stacked {
                let mut pos_acc = 0.0f32;
                let mut neg_acc = 0.0f32;
                for (si, s) in spec.series.iter().enumerate() {
                    let Some(pt) = s.points.get(ci) else { continue };
                    if !pt.y.is_finite() || pt.y == 0.0 { continue; }
                    let (v0, v1) = if pt.y >= 0.0 {
                        let a = pos_acc;
                        pos_acc += pt.y;
                        (a, pos_acc)
                    } else {
                        let a = neg_acc;
                        neg_acc += pt.y;
                        (neg_acc, a)
                    };
                    let x0 = plot.x + axis.map(v0) * plot.w;
                    let x1 = plot.x + axis.map(v1) * plot.w;
                    out.push(BarRect {
                        series_idx: si,
                        point_idx: ci,
                        x: x0.min(x1),
                        y: base_y,
                        w: (x1 - x0).abs().max(1.0),
                        h: avail_h,
                        color_slot: s.color_slot,
                        value: pt.y,
                    });
                }
            } else {
                let inner_gap = if n_series > 1 { 2.0 } else { 0.0 };
                let bar_h = ((avail_h - inner_gap * (n_series - 1) as f32) / n_series as f32).max(2.0);
                for (si, s) in spec.series.iter().enumerate() {
                    let Some(pt) = s.points.get(ci) else { continue };
                    if !pt.y.is_finite() { continue; }
                    let vx = plot.x + axis.map(pt.y) * plot.w;
                    let min_w = if pt.y == 0.0 { 0.0 } else { 3.0 };
                    let w = (vx - zero_x).abs().max(min_w);
                    let x = if pt.y >= 0.0 {
                        zero_x
                    } else {
                        (zero_x - w).max(plot.x)
                    };
                    out.push(BarRect {
                        series_idx: si,
                        point_idx: ci,
                        x,
                        y: base_y + si as f32 * (bar_h + inner_gap),
                        w,
                        h: bar_h,
                        color_slot: s.color_slot,
                        value: pt.y,
                    });
                }
            }
        }
    } else {
        let slot_w = plot.w / cats as f32;
        let pad_x = (slot_w * 0.16).clamp(2.0, 12.0);
        let avail_w = (slot_w - pad_x * 2.0).max(2.0);
        let zero_y = plot.bottom() - zero_frac * plot.h;

        for ci in 0..cats {
            let base_x = plot.x + ci as f32 * slot_w + pad_x;
            if stacked {
                let mut pos_acc = 0.0f32;
                let mut neg_acc = 0.0f32;
                for (si, s) in spec.series.iter().enumerate() {
                    let Some(pt) = s.points.get(ci) else { continue };
                    if !pt.y.is_finite() || pt.y == 0.0 { continue; }
                    let (v0, v1) = if pt.y >= 0.0 {
                        let a = pos_acc;
                        pos_acc += pt.y;
                        (a, pos_acc)
                    } else {
                        let a = neg_acc;
                        neg_acc += pt.y;
                        (neg_acc, a)
                    };
                    let y0 = plot.bottom() - axis.map(v0) * plot.h;
                    let y1 = plot.bottom() - axis.map(v1) * plot.h;
                    out.push(BarRect {
                        series_idx: si,
                        point_idx: ci,
                        x: base_x,
                        y: y0.min(y1),
                        w: avail_w,
                        h: (y1 - y0).abs().max(1.0),
                        color_slot: s.color_slot,
                        value: pt.y,
                    });
                }
            } else {
                let inner_gap = if n_series > 1 { 2.0 } else { 0.0 };
                let bar_w = ((avail_w - inner_gap * (n_series - 1) as f32) / n_series as f32).max(2.0);
                for (si, s) in spec.series.iter().enumerate() {
                    let Some(pt) = s.points.get(ci) else { continue };
                    if !pt.y.is_finite() { continue; }
                    let vy = plot.bottom() - axis.map(pt.y) * plot.h;
                    let min_h = if pt.y == 0.0 { 0.0 } else { 3.0 };
                    let h = (vy - zero_y).abs().max(min_h);
                    let y = if pt.y >= 0.0 {
                        (zero_y - h).max(plot.y)
                    } else {
                        zero_y
                    };
                    out.push(BarRect {
                        series_idx: si,
                        point_idx: ci,
                        x: base_x + si as f32 * (bar_w + inner_gap),
                        y,
                        w: bar_w,
                        h,
                        color_slot: s.color_slot,
                        value: pt.y,
                    });
                }
            }
        }
    }
    out
}

/// Computes X coordinate for category index `idx` within `count` points for line/area/sparkline charts.
#[inline]
pub fn line_x_at(idx: usize, count: usize, plot: PlotRect) -> f32 {
    if count <= 1 {
        plot.x + plot.w * 0.5
    } else {
        plot.x + (idx as f32 / (count - 1) as f32) * plot.w
    }
}

/// Computes plotted `(x, y)` coordinates for every series in a Line / Area / Sparkline chart.
pub fn compute_line_series(
    spec: &ChartSpec,
    plot: PlotRect,
    axis: &AxisLayout,
) -> Vec<Vec<(f32, f32)>> {
    let cats = category_count(spec);
    spec.series
        .iter()
        .map(|s| {
            let count = cats.max(s.points.len());
            s.points
                .iter()
                .enumerate()
                .filter(|(_, pt)| pt.y.is_finite())
                .map(|(i, pt)| {
                    let px = line_x_at(i, count, plot);
                    let py = plot.bottom() - axis.map(pt.y) * plot.h;
                    (px, py)
                })
                .collect()
        })
        .collect()
}

/// Positioned cell inside a 2D heatmap / matrix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeatmapCellRect {
    /// Source cell index in `ChartSpec::heatmap_cells`.
    pub cell_idx: usize,
    /// 0-based grid row.
    pub row: usize,
    /// 0-based grid column.
    pub col: usize,
    /// Left X origin in logical pixels.
    pub x: f32,
    /// Top Y origin in logical pixels.
    pub y: f32,
    /// Cell width in logical pixels.
    pub w: f32,
    /// Cell height in logical pixels.
    pub h: f32,
    /// Semantic fill color slot.
    pub color_slot: ChartColorSlot,
}

/// Computed 2D heatmap grid layout.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeatmapLayout {
    /// Total number of grid rows.
    pub rows: usize,
    /// Total number of grid columns.
    pub cols: usize,
    /// Uniform cell width in logical pixels.
    pub cell_w: f32,
    /// Uniform cell height in logical pixels.
    pub cell_h: f32,
    /// Inter-cell gutter gap in logical pixels.
    pub gap: f32,
    /// Positioned heatmap cell rectangles.
    pub cells: Vec<HeatmapCellRect>,
}

/// Computes pixel cell rectangles for a 2D heatmap.
pub fn compute_heatmap_layout(spec: &ChartSpec, plot: PlotRect) -> HeatmapLayout {
    let max_row = spec
        .heatmap_cells
        .iter()
        .map(|c| (c.row as usize).saturating_add(1))
        .max()
        .unwrap_or(0)
        .max(spec.y_labels.len());
    let max_col = spec
        .heatmap_cells
        .iter()
        .map(|c| (c.col as usize).saturating_add(1))
        .max()
        .unwrap_or(0)
        .max(spec.x_labels.len());
    if max_row == 0 || max_col == 0 {
        return HeatmapLayout::default();
    }
    let gap = 2.0f32;
    let cell_w = ((plot.w - gap * (max_col - 1) as f32) / max_col as f32).max(2.0);
    let cell_h = ((plot.h - gap * (max_row - 1) as f32) / max_row as f32).max(2.0);
    let cells = spec
        .heatmap_cells
        .iter()
        .enumerate()
        .map(|(idx, c)| {
            let r = c.row as usize;
            let col = c.col as usize;
            HeatmapCellRect {
                cell_idx: idx,
                row: r,
                col,
                x: plot.x + col as f32 * (cell_w + gap),
                y: plot.y + r as f32 * (cell_h + gap),
                w: cell_w,
                h: cell_h,
                color_slot: c.color_slot,
            }
        })
        .collect();
    HeatmapLayout { rows: max_row, cols: max_col, cell_w, cell_h, gap, cells }
}

/// Bridges [`ChartSpec::treemap_groups`] into [`layout_treemap`] for `plot`.
pub fn compute_treemap_for_spec(spec: &ChartSpec, plot: PlotRect) -> TreemapLayout {
    let groups: Vec<TreemapGroupInput<'_>> = spec
        .treemap_groups
        .iter()
        .enumerate()
        .map(|(gi, g)| TreemapGroupInput {
            group_idx: gi,
            color_slot: g.color_slot,
            label: &g.label,
        })
        .collect();
    let mut items = Vec::new();
    for (gi, g) in spec.treemap_groups.iter().enumerate() {
        for (ii, it) in g.items.iter().enumerate() {
            items.push(TreemapTileInput {
                group_idx: gi,
                item_idx: ii,
                weight: it.weight,
                color_slot: it.color_slot,
                hatched: it.hatched,
                label: &it.label,
                detail: &it.detail,
            });
        }
    }
    layout_treemap(&groups, &items, spec.weighting, plot.w, plot.h)
}

/// Hit-tests a treemap or heatmap chart at chart-local pixel coordinates `(x, y)` inside
/// `(width, height)`, returning the matching [`crate::ChartSelection`].
pub fn hit_test_chart(
    spec: &ChartSpec,
    width: f32,
    height: f32,
    x: f32,
    y: f32,
) -> Option<crate::ChartSelection> {
    if !width.is_finite()
        || !height.is_finite()
        || width <= 1.0
        || height <= 1.0
        || !x.is_finite()
        || !y.is_finite()
    {
        return None;
    }
    let frame = compute_chart_frame(spec, width, height);
    let plot = frame.plot;
    match spec.kind {
        ChartKind::Treemap => {
            let layout = compute_treemap_for_spec(spec, plot);
            for tile in &layout.tiles {
                let (tx, ty, tw, th) = tile.rect.to_pixels(plot.x, plot.y, plot.w, plot.h);
                if tw >= 1.0
                    && th >= 1.0
                    && x >= tx
                    && x <= tx + tw
                    && y >= ty
                    && y <= ty + th
                    && tile.group_idx <= u16::MAX as usize
                    && tile.item_idx <= u16::MAX as usize
                {
                    return Some(crate::ChartSelection::new(
                        tile.group_idx as u16,
                        tile.item_idx as u16,
                    ));
                }
            }
            None
        }
        ChartKind::Heatmap => {
            let layout = compute_heatmap_layout(spec, plot);
            for cell in &layout.cells {
                if x >= cell.x
                    && x <= cell.x + cell.w
                    && y >= cell.y
                    && y <= cell.y + cell.h
                    && cell.row <= u16::MAX as usize
                    && cell.col <= u16::MAX as usize
                {
                    return Some(crate::ChartSelection::new(
                        cell.row as u16,
                        cell.col as u16,
                    ));
                }
            }
            None
        }
        ChartKind::Bar
        | ChartKind::StackedBar
        | ChartKind::Line
        | ChartKind::Area
        | ChartKind::Sparkline => None,
    }
}
