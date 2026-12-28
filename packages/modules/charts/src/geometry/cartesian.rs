//! Cartesian bar, line, dual-axis composed, treemap, and heatmap geometry.

use crate::axes::{AxisLayout, AxisScale, PlotRect, compute_nice_axis};
use crate::desc::{AXIS_Y, AXIS_Y2, ChartKind, ChartSeriesKind, ChartYAxis};
use crate::model::{ChartSeries, ChartSpec};
use crate::palette::ChartColorSlot;
use crate::treemap::{TreemapGroupInput, TreemapLayout, TreemapTileInput, layout_treemap};

/// Number of discrete categories across `x_labels` and all `series`.
#[inline]
pub fn category_count(spec: &ChartSpec) -> usize {
    let max_pts = spec.series.iter().map(|s| s.points.len()).max().unwrap_or(0);
    max_pts.max(spec.x_labels.len())
}

fn series_matches_axis(spec: &ChartSpec, s: &ChartSeries, target: ChartYAxis) -> bool {
    if spec.kind == ChartKind::Composed {
        s.y_axis == target
    } else {
        target == ChartYAxis::Left
    }
}

fn compute_axis_for_side(spec: &ChartSpec, side: ChartYAxis, max_ticks: usize) -> AxisLayout {
    let (scale, format, forced_min, forced_max, ref_axis) = match side {
        ChartYAxis::Left => (spec.y_scale, spec.y_format, spec.y_min, spec.y_max, AXIS_Y),
        ChartYAxis::Right => (spec.y2_scale, spec.y2_format, spec.y2_min, spec.y2_max, AXIS_Y2),
    };
    let is_log = scale == AxisScale::Log10;
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;

    let has_stacked = spec.kind == ChartKind::StackedBar
        || (spec.kind == ChartKind::Composed
            && spec.series.iter().any(|s| {
                series_matches_axis(spec, s, side)
                    && s.resolved_kind(spec.kind) == ChartSeriesKind::StackedBar
            }));

    if has_stacked {
        let count = category_count(spec);
        for i in 0..count {
            let mut pos_sum = 0.0f32;
            let mut neg_sum = 0.0f32;
            let mut min_pos_item = f32::INFINITY;
            let mut any_stacked = false;
            for s in &spec.series {
                if !series_matches_axis(spec, s, side) {
                    continue;
                }
                if s.resolved_kind(spec.kind) != ChartSeriesKind::StackedBar {
                    continue;
                }
                if let Some(pt) = s.points.get(i)
                    && pt.y.is_finite()
                {
                    any_stacked = true;
                    if pt.y > 0.0 {
                        min_pos_item = min_pos_item.min(pt.y);
                        pos_sum += pt.y;
                    } else if pt.y < 0.0 {
                        neg_sum += pt.y;
                    }
                }
            }
            if any_stacked {
                if is_log {
                    if pos_sum > 0.0 {
                        let base = if min_pos_item.is_finite() { min_pos_item * 0.5 } else { pos_sum * 0.5 };
                        lo = lo.min(base);
                        hi = hi.max(pos_sum);
                    }
                } else {
                    lo = lo.min(neg_sum);
                    hi = hi.max(pos_sum);
                }
            }
        }
    }

    for s in &spec.series {
        if !series_matches_axis(spec, s, side) {
            continue;
        }
        if has_stacked && s.resolved_kind(spec.kind) == ChartSeriesKind::StackedBar {
            continue;
        }
        for pt in &s.points {
            if pt.y.is_finite() && (!is_log || pt.y > 0.0) {
                lo = lo.min(pt.y);
                hi = hi.max(pt.y);
            }
        }
    }

    for r in &spec.reference_lines {
        if r.axis == ref_axis && r.value.is_finite() && (!is_log || r.value > 0.0) {
            lo = lo.min(r.value);
            hi = hi.max(r.value);
        }
    }

    if !lo.is_finite() || !hi.is_finite() {
        lo = if is_log { 1.0 } else { 0.0 };
        hi = if is_log { 10.0 } else { 1.0 };
    }

    compute_nice_axis(lo, hi, scale, format, max_ticks, forced_min, forced_max)
}

/// Computes the primary (left) numeric value axis for Bar / StackedBar / Line / Area / Sparkline / Composed specs.
pub fn compute_value_axis(spec: &ChartSpec, max_ticks: usize) -> AxisLayout {
    compute_axis_for_side(spec, ChartYAxis::Left, max_ticks)
}

/// Computes the secondary (right) numeric value axis for dual-axis [`ChartKind::Composed`] charts.
pub fn compute_secondary_value_axis(spec: &ChartSpec, max_ticks: usize) -> AxisLayout {
    compute_axis_for_side(spec, ChartYAxis::Right, max_ticks)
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
    /// Resolved semantic fill color slot (per-point override or series default).
    pub color_slot: ChartColorSlot,
    /// Plotted numeric data value.
    pub value: f32,
    /// Target Y-axis side used to scale this bar.
    pub y_axis: ChartYAxis,
}

/// Computes grouped or stacked bar rectangles using a single primary value axis.
pub fn compute_bar_rects(spec: &ChartSpec, plot: PlotRect, axis: &AxisLayout) -> Vec<BarRect> {
    compute_bar_rects_dual(spec, plot, axis, axis)
}

/// Computes grouped or stacked bar rectangles supporting dual left/right Y-axes (for [`ChartKind::Composed`]).
pub fn compute_bar_rects_dual(
    spec: &ChartSpec,
    plot: PlotRect,
    left_axis: &AxisLayout,
    right_axis: &AxisLayout,
) -> Vec<BarRect> {
    let cats = category_count(spec);
    if cats == 0 || spec.series.is_empty() {
        return Vec::new();
    }

    let mut grouped_indices = Vec::new();
    let mut stacked_indices = Vec::new();
    for (si, s) in spec.series.iter().enumerate() {
        match s.resolved_kind(spec.kind) {
            ChartSeriesKind::Bar => grouped_indices.push(si),
            ChartSeriesKind::StackedBar => stacked_indices.push(si),
            _ => {}
        }
    }
    if grouped_indices.is_empty() && stacked_indices.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(cats * (grouped_indices.len() + stacked_indices.len()));
    let horizontal = spec.horizontal && matches!(spec.kind, ChartKind::Bar | ChartKind::StackedBar);

    if horizontal {
        let slot_h = plot.h / cats as f32;
        let pad_y = (slot_h * 0.16).clamp(2.0, 10.0);
        let avail_h = (slot_h - pad_y * 2.0).max(2.0);
        let is_log = left_axis.scale == AxisScale::Log10;
        let zero_x = if is_log { plot.x } else { plot.x + left_axis.map(0.0) * plot.w };

        for ci in 0..cats {
            let base_y = plot.y + ci as f32 * slot_h + pad_y;
            if !stacked_indices.is_empty() {
                let mut pos_acc = 0.0f32;
                let mut neg_acc = 0.0f32;
                for &si in &stacked_indices {
                    let s = &spec.series[si];
                    let Some(pt) = s.points.get(ci) else { continue };
                    if !is_plottable_point(pt.y, left_axis.scale) || pt.y == 0.0 { continue; }
                    let (v0, v1) = if pt.y >= 0.0 {
                        let a = if is_log && pos_acc == 0.0 { left_axis.min } else { pos_acc };
                        pos_acc += pt.y;
                        (a, pos_acc)
                    } else {
                        let a = neg_acc;
                        neg_acc += pt.y;
                        (neg_acc, a)
                    };
                    let x0 = plot.x + left_axis.map(v0) * plot.w;
                    let x1 = plot.x + left_axis.map(v1) * plot.w;
                    out.push(BarRect {
                        series_idx: si,
                        point_idx: ci,
                        x: x0.min(x1),
                        y: base_y,
                        w: (x1 - x0).abs().max(1.0),
                        h: avail_h,
                        color_slot: pt.color_slot.unwrap_or(s.color_slot),
                        value: pt.y,
                        y_axis: ChartYAxis::Left,
                    });
                }
            }
            if !grouped_indices.is_empty() {
                let n = grouped_indices.len();
                let inner_gap = if n > 1 { 2.0 } else { 0.0 };
                let bar_h = ((avail_h - inner_gap * (n - 1) as f32) / n as f32).max(2.0);
                for (gi, &si) in grouped_indices.iter().enumerate() {
                    let s = &spec.series[si];
                    let Some(pt) = s.points.get(ci) else { continue };
                    if !is_plottable_point(pt.y, left_axis.scale) { continue; }
                    let vx = plot.x + left_axis.map(pt.y) * plot.w;
                    let min_w = if pt.y == 0.0 { 0.0 } else { 3.0 };
                    let w = (vx - zero_x).abs().max(min_w);
                    let x = if pt.y >= 0.0 { zero_x } else { (zero_x - w).max(plot.x) };
                    out.push(BarRect {
                        series_idx: si,
                        point_idx: ci,
                        x,
                        y: base_y + gi as f32 * (bar_h + inner_gap),
                        w,
                        h: bar_h,
                        color_slot: pt.color_slot.unwrap_or(s.color_slot),
                        value: pt.y,
                        y_axis: ChartYAxis::Left,
                    });
                }
            }
        }
        return out;
    }

    let slot_w = plot.w / cats as f32;
    let pad_x = (slot_w * 0.16).clamp(2.0, 12.0);
    let avail_w = (slot_w - pad_x * 2.0).max(2.0);

    for ci in 0..cats {
        let base_x = plot.x + ci as f32 * slot_w + pad_x;
        let has_left_stack = stacked_indices.iter().any(|&si| {
            spec.kind != ChartKind::Composed || spec.series[si].y_axis == ChartYAxis::Left
        });
        let has_right_stack = spec.kind == ChartKind::Composed
            && stacked_indices.iter().any(|&si| spec.series[si].y_axis == ChartYAxis::Right);
        let total_lanes = usize::from(has_left_stack) + usize::from(has_right_stack) + grouped_indices.len();
        let inner_gap = if total_lanes > 1 { 2.0 } else { 0.0 };
        let lane_w = ((avail_w - inner_gap * total_lanes.saturating_sub(1) as f32) / total_lanes.max(1) as f32).max(2.0);
        let mut next_lane = 0usize;
        let left_stack_lane = if has_left_stack { let l = next_lane; next_lane += 1; l } else { 0 };
        let right_stack_lane = if has_right_stack { let l = next_lane; next_lane += 1; l } else { 0 };

        if !stacked_indices.is_empty() {
            let mut pos_l = 0.0f32;
            let mut neg_l = 0.0f32;
            let mut pos_r = 0.0f32;
            let mut neg_r = 0.0f32;
            for &si in &stacked_indices {
                let s = &spec.series[si];
                let Some(pt) = s.points.get(ci) else { continue };
                let eff_side = if spec.kind == ChartKind::Composed { s.y_axis } else { ChartYAxis::Left };
                let (axis, pos_acc, neg_acc, lane) = match eff_side {
                    ChartYAxis::Left => (left_axis, &mut pos_l, &mut neg_l, left_stack_lane),
                    ChartYAxis::Right => (right_axis, &mut pos_r, &mut neg_r, right_stack_lane),
                };
                if !is_plottable_point(pt.y, axis.scale) || pt.y == 0.0 { continue; }
                let is_log = axis.scale == AxisScale::Log10;
                let (v0, v1) = if pt.y >= 0.0 {
                    let a = if is_log && *pos_acc == 0.0 { axis.min } else { *pos_acc };
                    *pos_acc += pt.y;
                    (a, *pos_acc)
                } else {
                    let a = *neg_acc;
                    *neg_acc += pt.y;
                    (*neg_acc, a)
                };
                let y0 = plot.bottom() - axis.map(v0) * plot.h;
                let y1 = plot.bottom() - axis.map(v1) * plot.h;
                out.push(BarRect {
                    series_idx: si,
                    point_idx: ci,
                    x: base_x + lane as f32 * (lane_w + inner_gap),
                    y: y0.min(y1),
                    w: lane_w,
                    h: (y1 - y0).abs().max(1.0),
                    color_slot: pt.color_slot.unwrap_or(s.color_slot),
                    value: pt.y,
                    y_axis: eff_side,
                });
            }
        }
        if !grouped_indices.is_empty() {
            for (gi, &si) in grouped_indices.iter().enumerate() {
                let s = &spec.series[si];
                let Some(pt) = s.points.get(ci) else { continue };
                let eff_side = if spec.kind == ChartKind::Composed { s.y_axis } else { ChartYAxis::Left };
                let axis = match eff_side {
                    ChartYAxis::Left => left_axis,
                    ChartYAxis::Right => right_axis,
                };
                if !is_plottable_point(pt.y, axis.scale) { continue; }
                let zero_y = if axis.scale == AxisScale::Log10 {
                    plot.bottom()
                } else {
                    plot.bottom() - axis.map(0.0) * plot.h
                };
                let vy = plot.bottom() - axis.map(pt.y) * plot.h;
                let min_h = if pt.y == 0.0 { 0.0 } else { 3.0 };
                let h = (vy - zero_y).abs().max(min_h);
                let y = if pt.y >= 0.0 { (zero_y - h).max(plot.y) } else { zero_y };
                let lane = next_lane + gi;
                out.push(BarRect {
                    series_idx: si,
                    point_idx: ci,
                    x: base_x + lane as f32 * (lane_w + inner_gap),
                    y,
                    w: lane_w,
                    h,
                    color_slot: pt.color_slot.unwrap_or(s.color_slot),
                    value: pt.y,
                    y_axis: eff_side,
                });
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

/// Computes X coordinate for category index `idx` inside a [`ChartKind::Composed`] chart (aligning
/// line points over bar centers when bars are present).
#[inline]
pub fn composed_x_at(idx: usize, count: usize, plot: PlotRect, has_bars: bool) -> f32 {
    if has_bars && count > 0 {
        plot.x + (idx as f32 + 0.5) * (plot.w / count as f32)
    } else {
        line_x_at(idx, count, plot)
    }
}

/// Computes plotted `(x, y)` coordinates for every series in a Line / Area / Sparkline chart.
pub fn compute_line_series(
    spec: &ChartSpec,
    plot: PlotRect,
    axis: &AxisLayout,
) -> Vec<Vec<(f32, f32)>> {
    compute_line_series_dual(spec, plot, axis, axis)
}

/// Returns `true` when `y` can be plotted on `scale` (finite, and strictly positive on `Log10`).
#[inline]
pub fn is_plottable_point(y: f32, scale: AxisScale) -> bool {
    y.is_finite() && (scale != AxisScale::Log10 || y > 0.0)
}

/// Computes plotted `(x, y)` coordinates for every line/area series supporting dual Y-axes.
/// Non-line series in [`ChartKind::Composed`] yield an empty vector so indices stay aligned.
pub fn compute_line_series_dual(
    spec: &ChartSpec,
    plot: PlotRect,
    left_axis: &AxisLayout,
    right_axis: &AxisLayout,
) -> Vec<Vec<(f32, f32)>> {
    let cats = category_count(spec);
    let has_bars = spec.kind == ChartKind::Composed
        && spec.series.iter().any(|s| {
            matches!(s.resolved_kind(spec.kind), ChartSeriesKind::Bar | ChartSeriesKind::StackedBar)
        });
    spec.series
        .iter()
        .map(|s| {
            if spec.kind == ChartKind::Composed
                && !matches!(s.resolved_kind(spec.kind), ChartSeriesKind::Line | ChartSeriesKind::Area)
            {
                return Vec::new();
            }
            let eff_side = if spec.kind == ChartKind::Composed { s.y_axis } else { ChartYAxis::Left };
            let axis = match eff_side {
                ChartYAxis::Left => left_axis,
                ChartYAxis::Right => right_axis,
            };
            let count = cats.max(s.points.len());
            s.points
                .iter()
                .enumerate()
                .filter(|(_, pt)| is_plottable_point(pt.y, axis.scale))
                .map(|(i, pt)| {
                    let px = composed_x_at(i, count, plot, has_bars);
                    let py = plot.bottom() - axis.map(pt.y) * plot.h;
                    (px, py)
                })
                .collect()
        })
        .collect()
}

/// Zero-allocation scratch helper computing plotted `(x, y)` points for one series into `out`.
pub fn compute_line_series_into(
    s: &ChartSeries,
    cats: usize,
    plot: PlotRect,
    axis: &AxisLayout,
    align_to_bar_centers: bool,
    out: &mut Vec<(f32, f32)>,
) {
    out.clear();
    let count = cats.max(s.points.len());
    for (i, pt) in s.points.iter().enumerate() {
        if !is_plottable_point(pt.y, axis.scale) {
            continue;
        }
        let px = composed_x_at(i, count, plot, align_to_bar_centers);
        let py = plot.bottom() - axis.map(pt.y) * plot.h;
        out.push((px, py));
    }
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
