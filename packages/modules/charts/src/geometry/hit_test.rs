//! Unified deterministic hit-testing across all 10 [`ChartKind`] variants (Cartesian, Sparkline,
//! Composed, Pie, Donut, Treemap, and Heatmap) reusing the shared geometry engines.

use core::f32::consts::{FRAC_PI_2, TAU};

use crate::axes::PlotRect;
use crate::desc::{ChartKind, ChartYAxis};
use crate::geometry::cartesian::{
    BarRect, HeatmapLayout, category_count, compute_bar_rects_dual, compute_heatmap_layout,
    compute_line_series_dual, compute_secondary_value_axis, compute_treemap_for_spec,
    compute_value_axis, is_plottable_point,
};
use crate::geometry::compute_chart_frame;
use crate::geometry::pie::{PieLayout, compute_pie_layout};
use crate::model::ChartSpec;
use crate::treemap::TreemapLayout;
use crate::{ChartHoverEvent, ChartSelection};

/// Reusable zero-allocation hit-test geometry cache keyed by `(content_hash, width, height)`.
#[derive(Debug, Default, Clone)]
pub struct ChartHitCache {
    key: (u64, u32, u32),
    valid: bool,
    plot: PlotRect,
    bars: Vec<BarRect>,
    polylines: Vec<Vec<(f32, f32)>>,
    pie: PieLayout,
    treemap: TreemapLayout,
    heatmap: HeatmapLayout,
}

impl ChartHitCache {
    fn ensure(&mut self, spec: &ChartSpec, width: f32, height: f32) {
        let key = (spec.content_hash(), width.to_bits(), height.to_bits());
        if self.valid && self.key == key {
            return;
        }
        self.key = key;
        self.plot = compute_chart_frame(spec, width, height).plot;
        self.bars.clear();
        self.polylines.clear();
        match spec.kind {
            ChartKind::Treemap => self.treemap = compute_treemap_for_spec(spec, self.plot),
            ChartKind::Heatmap => self.heatmap = compute_heatmap_layout(spec, self.plot),
            ChartKind::Pie | ChartKind::Donut => self.pie = compute_pie_layout(spec, self.plot),
            ChartKind::Bar | ChartKind::StackedBar => {
                let axis = compute_value_axis(spec, 5);
                self.bars = compute_bar_rects_dual(spec, self.plot, &axis, &axis);
            }
            ChartKind::Line | ChartKind::Area | ChartKind::Sparkline => {
                let axis = compute_value_axis(spec, 5);
                self.polylines = compute_line_series_dual(spec, self.plot, &axis, &axis);
            }
            ChartKind::Composed => {
                let left = compute_value_axis(spec, 5);
                let right = compute_secondary_value_axis(spec, 5);
                self.bars = compute_bar_rects_dual(spec, self.plot, &left, &right);
                self.polylines = compute_line_series_dual(spec, self.plot, &left, &right);
            }
        }
        self.valid = true;
    }
}

/// Zero-allocation cached hit-test reusing geometry across repeated pointer moves on the same chart.
pub fn hit_test_chart_cached(
    spec: &ChartSpec,
    width: f32,
    height: f32,
    x: f32,
    y: f32,
    cache: &mut ChartHitCache,
) -> Option<ChartHit> {
    if !width.is_finite()
        || !height.is_finite()
        || width <= 1.0
        || height <= 1.0
        || !x.is_finite()
        || !y.is_finite()
    {
        return None;
    }
    cache.ensure(spec, width, height);
    let plot = cache.plot;
    match spec.kind {
        ChartKind::Treemap => hit_test_treemap_layout(spec, plot, &cache.treemap, x, y),
        ChartKind::Heatmap => hit_test_heatmap_layout(spec, &cache.heatmap, x, y),
        ChartKind::Pie | ChartKind::Donut => hit_test_pie_layout(spec, &cache.pie, x, y),
        ChartKind::Bar | ChartKind::StackedBar => find_bar_hit(spec, plot, &cache.bars, x, y),
        ChartKind::Line | ChartKind::Area | ChartKind::Sparkline => {
            find_line_hit(spec, plot, &cache.polylines, x, y, None)
        }
        ChartKind::Composed => find_line_hit(spec, plot, &cache.polylines, x, y, Some(14.0))
            .or_else(|| find_bar_hit(spec, plot, &cache.bars, x, y))
            .or_else(|| find_line_hit(spec, plot, &cache.polylines, x, y, None)),
    }
}

/// Detailed hit-test result returning both the canonical [`ChartSelection`] and plot-space anchor
/// coordinates + numeric value for cross-platform tooltips and crosshairs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartHit {
    /// Matched element `(group_idx, item_idx)` (series/point, `0`/slice, group/tile, or row/col).
    pub selection: ChartSelection,
    /// Enclosing chart visualization kind.
    pub kind: ChartKind,
    /// Chart-local X anchor coordinate in logical pixels.
    pub anchor_x: f32,
    /// Chart-local Y anchor coordinate in logical pixels.
    pub anchor_y: f32,
    /// Primary numeric value associated with this hit.
    pub value: f32,
    /// Discrete category / slice / item index.
    pub category_idx: usize,
}

impl ChartHit {
    /// Converts this hit into a wire-encodable [`ChartHoverEvent`].
    #[inline]
    pub const fn to_hover_event(self) -> ChartHoverEvent {
        ChartHoverEvent {
            selection: self.selection,
            anchor_x: self.anchor_x,
            anchor_y: self.anchor_y,
            value: self.value,
        }
    }
}

/// Hit-tests any chart kind at chart-local pixel coordinates `(x, y)` inside `(width, height)`,
/// returning the matched [`ChartSelection`].
pub fn hit_test_chart(
    spec: &ChartSpec,
    width: f32,
    height: f32,
    x: f32,
    y: f32,
) -> Option<ChartSelection> {
    hit_test_chart_detail(spec, width, height, x, y).map(|h| h.selection)
}

/// Hit-tests any chart kind at chart-local pixel coordinates `(x, y)` inside `(width, height)`,
/// returning rich anchor coordinates and value metadata in [`ChartHit`].
pub fn hit_test_chart_detail(
    spec: &ChartSpec,
    width: f32,
    height: f32,
    x: f32,
    y: f32,
) -> Option<ChartHit> {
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
        ChartKind::Treemap => hit_test_treemap(spec, plot, x, y),
        ChartKind::Heatmap => hit_test_heatmap(spec, plot, x, y),
        ChartKind::Pie | ChartKind::Donut => hit_test_pie(spec, plot, x, y),
        ChartKind::Bar | ChartKind::StackedBar => hit_test_bars(spec, plot, x, y),
        ChartKind::Line | ChartKind::Area | ChartKind::Sparkline => {
            hit_test_lines(spec, plot, x, y)
        }
        ChartKind::Composed => hit_test_composed(spec, plot, x, y),
    }
}

fn hit_test_treemap(spec: &ChartSpec, plot: PlotRect, x: f32, y: f32) -> Option<ChartHit> {
    let layout = compute_treemap_for_spec(spec, plot);
    hit_test_treemap_layout(spec, plot, &layout, x, y)
}

fn hit_test_treemap_layout(
    spec: &ChartSpec,
    plot: PlotRect,
    layout: &TreemapLayout,
    x: f32,
    y: f32,
) -> Option<ChartHit> {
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
            let value = spec
                .treemap_groups
                .get(tile.group_idx)
                .and_then(|g| g.items.get(tile.item_idx))
                .map_or(0.0, |it| it.weight);
            return Some(ChartHit {
                selection: ChartSelection::new(tile.group_idx as u16, tile.item_idx as u16),
                kind: ChartKind::Treemap,
                anchor_x: tx + tw * 0.5,
                anchor_y: ty + th * 0.5,
                value,
                category_idx: tile.item_idx,
            });
        }
    }
    None
}

fn hit_test_heatmap(spec: &ChartSpec, plot: PlotRect, x: f32, y: f32) -> Option<ChartHit> {
    let layout = compute_heatmap_layout(spec, plot);
    hit_test_heatmap_layout(spec, &layout, x, y)
}

fn hit_test_heatmap_layout(
    spec: &ChartSpec,
    layout: &HeatmapLayout,
    x: f32,
    y: f32,
) -> Option<ChartHit> {
    for cell in &layout.cells {
        if x >= cell.x
            && x <= cell.x + cell.w
            && y >= cell.y
            && y <= cell.y + cell.h
            && cell.row <= u16::MAX as usize
            && cell.col <= u16::MAX as usize
        {
            let value = spec.heatmap_cells.get(cell.cell_idx).map_or(0.0, |c| c.value);
            return Some(ChartHit {
                selection: ChartSelection::new(cell.row as u16, cell.col as u16),
                kind: ChartKind::Heatmap,
                anchor_x: cell.x + cell.w * 0.5,
                anchor_y: cell.y + cell.h * 0.5,
                value,
                category_idx: cell.col,
            });
        }
    }
    None
}

fn hit_test_pie(spec: &ChartSpec, plot: PlotRect, x: f32, y: f32) -> Option<ChartHit> {
    let layout = compute_pie_layout(spec, plot);
    hit_test_pie_layout(spec, &layout, x, y)
}

fn hit_test_pie_layout(
    spec: &ChartSpec,
    layout: &PieLayout,
    x: f32,
    y: f32,
) -> Option<ChartHit> {
    if layout.slices.is_empty() {
        return None;
    }
    let dx = x - layout.cx;
    let dy = y - layout.cy;
    let dist = dx.hypot(dy);
    if dist < layout.inner_radius || dist > layout.outer_radius {
        return None;
    }
    // Normalize angle clockwise from `-PI/2` into `[0, TAU)`.
    let mut rel = (dy.atan2(dx) + FRAC_PI_2).rem_euclid(TAU);
    if rel >= TAU {
        rel = 0.0;
    }
    for slice in &layout.slices {
        if slice.slice_idx > u16::MAX as usize {
            continue;
        }
        let sweep = (slice.end_angle - slice.start_angle).max(0.0);
        let s0 = (slice.start_angle + FRAC_PI_2).rem_euclid(TAU);
        let delta = (rel - s0).rem_euclid(TAU);
        let matched = slice.is_full_circle || (sweep > 0.0 && delta <= sweep);
        if matched {
            let (ax, ay) = slice.mid_anchor(
                layout.cx,
                layout.cy,
                layout.inner_radius,
                layout.outer_radius,
            );
            return Some(ChartHit {
                selection: ChartSelection::new(0, slice.slice_idx as u16),
                kind: spec.kind,
                anchor_x: ax,
                anchor_y: ay,
                value: slice.value,
                category_idx: slice.slice_idx,
            });
        }
    }
    None
}

fn bar_hit_from_rect(kind: ChartKind, horizontal: bool, b: &BarRect) -> Option<ChartHit> {
    if b.series_idx > u16::MAX as usize || b.point_idx > u16::MAX as usize {
        return None;
    }
    let (ax, ay) = if horizontal {
        (if b.value >= 0.0 { b.x + b.w } else { b.x }, b.y + b.h * 0.5)
    } else {
        (b.x + b.w * 0.5, if b.value >= 0.0 { b.y } else { b.y + b.h })
    };
    Some(ChartHit {
        selection: ChartSelection::new(b.series_idx as u16, b.point_idx as u16),
        kind,
        anchor_x: ax,
        anchor_y: ay,
        value: b.value,
        category_idx: b.point_idx,
    })
}

fn find_bar_hit(
    spec: &ChartSpec,
    plot: PlotRect,
    bars: &[BarRect],
    x: f32,
    y: f32,
) -> Option<ChartHit> {
    if bars.is_empty() {
        return None;
    }
    let horiz = spec.horizontal && matches!(spec.kind, ChartKind::Bar | ChartKind::StackedBar);
    // 1. Exact bar rectangle containment first.
    for b in bars.iter().rev() {
        if b.w > 0.0
            && b.h > 0.0
            && x >= b.x
            && x <= b.x + b.w
            && y >= b.y
            && y <= b.y + b.h
        {
            return bar_hit_from_rect(spec.kind, horiz, b);
        }
    }
    // 2. Fallback within plot bounds: nearest bar inside the pointer's category band.
    if x < plot.x || x > plot.right() || y < plot.y || y > plot.bottom() {
        return None;
    }
    let cats = category_count(spec);
    if cats == 0 {
        return None;
    }
    let cat_idx = if horiz {
        (((y - plot.y) / plot.h) * cats as f32).floor().clamp(0.0, (cats - 1) as f32) as usize
    } else {
        (((x - plot.x) / plot.w) * cats as f32).floor().clamp(0.0, (cats - 1) as f32) as usize
    };
    let mut best: Option<(&BarRect, f32)> = None;
    for b in bars {
        if b.point_idx != cat_idx || b.w <= 0.0 || b.h <= 0.0 {
            continue;
        }
        let cx = b.x + b.w * 0.5;
        let cy = b.y + b.h * 0.5;
        let dist2 = (x - cx) * (x - cx) + (y - cy) * (y - cy);
        if best.is_none_or(|(_, d)| dist2 < d) {
            best = Some((b, dist2));
        }
    }
    best.and_then(|(b, _)| bar_hit_from_rect(spec.kind, horiz, b))
}

fn hit_test_bars(spec: &ChartSpec, plot: PlotRect, x: f32, y: f32) -> Option<ChartHit> {
    let axis = compute_value_axis(spec, 5);
    let bars = compute_bar_rects_dual(spec, plot, &axis, &axis);
    find_bar_hit(spec, plot, &bars, x, y)
}

fn find_line_hit(
    spec: &ChartSpec,
    plot: PlotRect,
    polylines: &[Vec<(f32, f32)>],
    x: f32,
    y: f32,
    max_dist_px: Option<f32>,
) -> Option<ChartHit> {
    let margin = 6.0f32;
    if x < plot.x - margin
        || x > plot.right() + margin
        || y < plot.y - margin
        || y > plot.bottom() + margin
    {
        return None;
    }
    let mut best_dx = f32::INFINITY;
    let mut best_dist2 = f32::INFINITY;
    let mut best: Option<ChartHit> = None;

    for (si, (s, pts)) in spec.series.iter().zip(polylines).enumerate() {
        if pts.is_empty() || si > u16::MAX as usize {
            continue;
        }
        let scale = if spec.kind == ChartKind::Composed && s.y_axis == ChartYAxis::Right {
            spec.y2_scale
        } else {
            spec.y_scale
        };
        let mut pt_iter = s
            .points
            .iter()
            .enumerate()
            .filter(|(_, p)| is_plottable_point(p.y, scale));
        for &(px, py) in pts {
            let Some((pi, pt)) = pt_iter.next() else { break };
            if pi > u16::MAX as usize {
                continue;
            }
            let dx = (x - px).abs();
            let dy = (y - py).abs();
            let dist2 = dx * dx + dy * dy;
            if let Some(limit) = max_dist_px
                && dist2 > limit * limit
            {
                continue;
            }
            // Prefer closest X column (snapping crosshair), then closest Y among series at that X.
            let better = if max_dist_px.is_some() {
                dist2 < best_dist2
            } else {
                dx + 1e-3 < best_dx || ((dx - best_dx).abs() <= 1e-3 && dist2 < best_dist2)
            };
            if better {
                best_dx = dx;
                best_dist2 = dist2;
                best = Some(ChartHit {
                    selection: ChartSelection::new(si as u16, pi as u16),
                    kind: spec.kind,
                    anchor_x: px,
                    anchor_y: py,
                    value: pt.y,
                    category_idx: pi,
                });
            }
        }
    }
    best
}

fn hit_test_lines(spec: &ChartSpec, plot: PlotRect, x: f32, y: f32) -> Option<ChartHit> {
    let axis = compute_value_axis(spec, 5);
    let polylines = compute_line_series_dual(spec, plot, &axis, &axis);
    find_line_hit(spec, plot, &polylines, x, y, None)
}

fn hit_test_composed(spec: &ChartSpec, plot: PlotRect, x: f32, y: f32) -> Option<ChartHit> {
    let left_axis = compute_value_axis(spec, 5);
    let right_axis = compute_secondary_value_axis(spec, 5);
    let polylines = compute_line_series_dual(spec, plot, &left_axis, &right_axis);
    // 1. Direct proximity hit on foreground line/area points (rendered on top of bars).
    if let Some(line_hit) = find_line_hit(spec, plot, &polylines, x, y, Some(14.0)) {
        return Some(line_hit);
    }
    // 2. Bar rect or category band hit.
    let bars = compute_bar_rects_dual(spec, plot, &left_axis, &right_axis);
    if let Some(bar_hit) = find_bar_hit(spec, plot, &bars, x, y) {
        return Some(bar_hit);
    }
    // 3. Nearest line/area point in category column.
    find_line_hit(spec, plot, &polylines, x, y, None)
}
