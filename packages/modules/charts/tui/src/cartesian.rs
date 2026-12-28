//! Cartesian chart rasterization (bars, lines, areas, sparklines, gridlines, reference lines,
//! and X/Y axis label stamps) for `nativeview-charts-tui`.

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    apply_opacity, rgba_to_color, str_display_width, truncate_to_display_cols,
};
use nativeview_charts::axes::{select_x_tick_indices, AxisLayout, PlotRect};
use nativeview_charts::geometry::{
    category_count, compute_bar_rects_dual, compute_line_series_dual,
    compute_monotone_cubic_with_scratch, line_x_at, CubicScratch, CubicSegment,
};
use nativeview_charts::{
    AXIS_Y, AXIS_Y2, ChartKind, ChartPalette, ChartSelection, ChartSeriesKind, ChartSpec,
    ChartYAxis,
};
use tiny_skia::{FillRule, PathBuilder, Pixmap, Transform};

use crate::render::{
    draw_segment, line_stroke, push_stamp, rounded_rect_path, solid_paint, ChartTextStamp,
    MarginLayout,
};

#[allow(clippy::too_many_arguments)]
pub(crate) fn rasterize_bars(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    axis: &AxisLayout,
    right_axis: Option<&AxisLayout>,
    margins: &MarginLayout,
    selected: Option<ChartSelection>,
    hovered: Option<ChartSelection>,
    cols: u16,
    rows: u16,
    muted_fg: ColorRgba,
    mode_2027: bool,
    pixmap: &mut Pixmap,
    labels: &mut Vec<ChartTextStamp>,
) {
    let has_bars = spec.kind != ChartKind::Composed
        || spec.series.iter().any(|s| matches!(s.resolved_kind(spec.kind), ChartSeriesKind::Bar | ChartSeriesKind::StackedBar));
    rasterize_cartesian_grid(spec, palette, plot, axis, has_bars, pixmap);
    stamp_cartesian_labels(
        spec, axis, right_axis, has_bars, margins, cols, rows, muted_fg, mode_2027, labels,
    );
    let bars = compute_bar_rects_dual(spec, plot, axis, right_axis.unwrap_or(axis));
    let focus_c = rgba_to_color(palette.focus);
    let sel_stroke = line_stroke(2.0, false);
    let hov_stroke = line_stroke(1.5, false);
    let cross_stroke = line_stroke(1.0, true);
    let horiz = spec.horizontal && matches!(spec.kind, ChartKind::Bar | ChartKind::StackedBar);
    for b in &bars {
        if b.w <= 0.0 || b.h <= 0.0 {
            continue;
        }
        let cur = (b.series_idx <= u16::MAX as usize && b.point_idx <= u16::MAX as usize)
            .then(|| ChartSelection::new(b.series_idx as u16, b.point_idx as u16));
        let is_sel = cur.is_some() && cur == selected;
        let is_hov = cur.is_some() && cur == hovered;
        let rx = b.w.min(b.h).min(2.5);
        if let Some(path) = rounded_rect_path(b.x, b.y, b.w, b.h, rx) {
            let paint = solid_paint(rgba_to_color(palette.color(b.color_slot)));
            pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            if is_sel || is_hov {
                let border = solid_paint(focus_c);
                pixmap.stroke_path(
                    &path,
                    &border,
                    if is_sel { &sel_stroke } else { &hov_stroke },
                    Transform::identity(),
                    None,
                );
            }
        }
        if is_hov && spec.show_crosshair {
            if horiz {
                let cy = b.y + b.h * 0.5;
                draw_segment(pixmap, plot.x, cy, plot.right(), cy, focus_c, &cross_stroke);
            } else {
                let cx = b.x + b.w * 0.5;
                draw_segment(pixmap, cx, plot.y, cx, plot.bottom(), focus_c, &cross_stroke);
            }
        }
    }
    if spec.kind != ChartKind::Composed {
        rasterize_reference_lines(spec, palette, plot, axis, right_axis, pixmap);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn rasterize_lines(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    axis: &AxisLayout,
    right_axis: Option<&AxisLayout>,
    margins: &MarginLayout,
    selected: Option<ChartSelection>,
    hovered: Option<ChartSelection>,
    cols: u16,
    rows: u16,
    px_w: u32,
    px_h: u32,
    muted_fg: ColorRgba,
    mode_2027: bool,
    pixmap: &mut Pixmap,
    labels: &mut Vec<ChartTextStamp>,
) {
    if spec.kind != ChartKind::Sparkline && spec.kind != ChartKind::Composed {
        rasterize_cartesian_grid(spec, palette, plot, axis, false, pixmap);
        stamp_cartesian_labels(
            spec, axis, right_axis, false, margins, cols, rows, muted_fg, mode_2027, labels,
        );
    }
    let polylines = compute_line_series_dual(spec, plot, axis, right_axis.unwrap_or(axis));
    let base_w = ((px_w.min(px_h) as f32) * 0.02).clamp(1.25, 3.0);
    let focus_c = rgba_to_color(palette.focus);
    let surface_c = rgba_to_color(palette.surface);
    let cross_stroke = line_stroke(1.0, true);
    let mut cubic_scratch = CubicScratch::default();
    let mut cubics: Vec<CubicSegment> = Vec::new();
    for (si, (s, pts)) in spec.series.iter().zip(&polylines).enumerate() {
        if pts.is_empty() {
            continue;
        }
        let color = rgba_to_color(palette.color(s.color_slot));
        let fill_area = spec.kind == ChartKind::Area
            || s.resolved_kind(spec.kind) == ChartSeriesKind::Area
            || s.area_fill;
        let use_smooth = s.smooth && pts.len() >= 3;
        cubics.clear();
        if use_smooth {
            compute_monotone_cubic_with_scratch(pts, &mut cubic_scratch, &mut cubics);
        }
        if fill_area && pts.len() >= 2 {
            let mut pb = PathBuilder::new();
            pb.move_to(pts[0].0, plot.bottom());
            pb.line_to(pts[0].0, pts[0].1);
            if use_smooth {
                for seg in &cubics {
                    pb.cubic_to(seg.c1.0, seg.c1.1, seg.c2.0, seg.c2.1, seg.p1.0, seg.p1.1);
                }
            } else {
                for &(x, y) in &pts[1..] {
                    pb.line_to(x, y);
                }
            }
            pb.line_to(pts[pts.len() - 1].0, plot.bottom());
            pb.close();
            if let Some(path) = pb.finish() {
                let paint = solid_paint(apply_opacity(color, 0.28));
                pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        if pts.len() >= 2 {
            let mut pb = PathBuilder::new();
            pb.move_to(pts[0].0, pts[0].1);
            if use_smooth {
                for seg in &cubics {
                    pb.cubic_to(seg.c1.0, seg.c1.1, seg.c2.0, seg.c2.1, seg.p1.0, seg.p1.1);
                }
            } else {
                for &(x, y) in &pts[1..] {
                    pb.line_to(x, y);
                }
            }
            if let Some(path) = pb.finish() {
                let paint = solid_paint(color);
                let stroke = line_stroke(base_w, s.dashed);
                pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }
        } else if let Some(dot) = PathBuilder::from_circle(pts[0].0, pts[0].1, base_w.max(2.0)) {
            let paint = solid_paint(color);
            pixmap.fill_path(&dot, &paint, FillRule::Winding, Transform::identity(), None);
        }
        let eff_scale = if spec.kind == ChartKind::Composed && s.y_axis == ChartYAxis::Right {
            right_axis.as_ref().map_or(axis.scale, |a| a.scale)
        } else {
            axis.scale
        };
        let mut pt_iter = s
            .points
            .iter()
            .enumerate()
            .filter(|(_, p)| nativeview_charts::geometry::cartesian::is_plottable_point(p.y, eff_scale));
        for &(px, py) in pts {
            if let Some((pi, _)) = pt_iter.next()
                && si <= u16::MAX as usize
                && pi <= u16::MAX as usize
            {
                let cur = ChartSelection::new(si as u16, pi as u16);
                let is_sel = selected == Some(cur);
                let is_hov = hovered == Some(cur);
                if is_hov && spec.show_crosshair {
                    draw_segment(pixmap, px, plot.y, px, plot.bottom(), focus_c, &cross_stroke);
                }
                if is_sel || is_hov {
                    let r_out = if is_sel { (base_w * 2.2).max(4.0) } else { (base_w * 1.8).max(3.2) };
                    if let Some(outer) = PathBuilder::from_circle(px, py, r_out) {
                        pixmap.fill_path(&outer, &solid_paint(focus_c), FillRule::Winding, Transform::identity(), None);
                    }
                    if let Some(inner) = PathBuilder::from_circle(px, py, (r_out * 0.5).max(1.5)) {
                        pixmap.fill_path(&inner, &solid_paint(surface_c), FillRule::Winding, Transform::identity(), None);
                    }
                }
            }
        }
    }
    if spec.kind != ChartKind::Sparkline {
        rasterize_reference_lines(spec, palette, plot, axis, right_axis, pixmap);
    }
}

fn rasterize_cartesian_grid(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    axis: &AxisLayout,
    is_bar: bool,
    pixmap: &mut Pixmap,
) {
    let grid_c = rgba_to_color(palette.grid);
    let axis_c = rgba_to_color(palette.axis);
    let thin = line_stroke(1.0, false);

    if spec.horizontal && is_bar {
        if spec.show_grid {
            for tick in &axis.ticks {
                let x = (plot.x + tick.position * plot.w)
                    .clamp(plot.x + 0.5, (plot.right() - 0.5).max(plot.x + 0.5));
                draw_segment(pixmap, x, plot.y, x, plot.bottom(), grid_c, &thin);
            }
        }
        if spec.show_axes {
            let ax = (plot.x + 0.5).min(plot.right().max(0.5));
            draw_segment(pixmap, ax, plot.y, ax, plot.bottom(), axis_c, &thin);
        }
    } else {
        if spec.show_grid {
            for tick in &axis.ticks {
                let y = (plot.bottom() - tick.position * plot.h)
                    .clamp(plot.y + 0.5, (plot.bottom() - 0.5).max(plot.y + 0.5));
                draw_segment(pixmap, plot.x, y, plot.right(), y, grid_c, &thin);
            }
        }
        if spec.show_axes {
            let by = (plot.bottom() - 0.5).max(plot.y + 0.5);
            draw_segment(pixmap, plot.x, by, plot.right(), by, axis_c, &thin);
        }
    }
}

fn rasterize_reference_lines(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    axis: &AxisLayout,
    right_axis: Option<&AxisLayout>,
    pixmap: &mut Pixmap,
) {
    for r in &spec.reference_lines {
        if (r.axis != AXIS_Y && r.axis != AXIS_Y2) || !r.value.is_finite() {
            continue;
        }
        let target_axis = if r.axis == AXIS_Y2 {
            right_axis.unwrap_or(axis)
        } else {
            axis
        };
        let color = rgba_to_color(palette.color(r.color_slot));
        let stroke = line_stroke(1.5, r.dashed);
        if spec.horizontal && matches!(spec.kind, ChartKind::Bar | ChartKind::StackedBar) {
            let x = (plot.x + target_axis.map(r.value) * plot.w)
                .clamp(plot.x + 0.5, (plot.right() - 0.5).max(plot.x + 0.5));
            draw_segment(pixmap, x, plot.y, x, plot.bottom(), color, &stroke);
        } else {
            let y = (plot.bottom() - target_axis.map(r.value) * plot.h)
                .clamp(plot.y + 0.5, (plot.bottom() - 0.5).max(plot.y + 0.5));
            draw_segment(pixmap, plot.x, y, plot.right(), y, color, &stroke);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stamp_cartesian_labels(
    spec: &ChartSpec,
    axis: &AxisLayout,
    right_axis: Option<&AxisLayout>,
    is_bar: bool,
    margins: &MarginLayout,
    cols: u16,
    rows: u16,
    muted_fg: ColorRgba,
    mode_2027: bool,
    labels: &mut Vec<ChartTextStamp>,
) {
    if !spec.show_axes {
        return;
    }
    let pr = margins.plot_rect;
    let cats = category_count(spec);
    let max_x_label_cols = usize::from(pr.width).min(8);

    if spec.horizontal && is_bar {
        if margins.left_label_cols >= 2 && cats > 0 {
            let max_c = usize::from(margins.left_label_cols - 1);
            let mut last_y: Option<u16> = None;
            for (ci, lbl) in spec.x_labels.iter().take(cats).enumerate() {
                let row_off =
                    (((ci as f32 + 0.5) / cats as f32) * f32::from(pr.height)).floor() as u16;
                let y = pr.y.saturating_add(row_off.min(pr.height.saturating_sub(1)));
                if last_y == Some(y) {
                    continue;
                }
                last_y = Some(y);
                let short = truncate_to_display_cols(lbl, max_c, mode_2027);
                let w = str_display_width(&short, mode_2027) as u16;
                let x = margins.left_label_cols.saturating_sub(w + 1);
                push_stamp(labels, x, y, cols, rows, muted_fg, false, short);
            }
        }
        if let Some(xy) = margins.bottom_x_row {
            let mut last_end: u16 = 0;
            for tick in &axis.ticks {
                let short = truncate_to_display_cols(&tick.label, max_x_label_cols, mode_2027);
                let w = str_display_width(&short, mode_2027) as u16;
                let cx =
                    pr.x + (tick.position * f32::from(pr.width.saturating_sub(1))).round() as u16;
                let max_x = cols.saturating_sub(w).max(pr.x);
                let tx = cx.saturating_sub(w / 2).clamp(pr.x, max_x);
                if tx >= last_end {
                    push_stamp(labels, tx, xy, cols, rows, muted_fg, false, short);
                    last_end = tx.saturating_add(w).saturating_add(1);
                }
            }
        }
        return;
    }

    if margins.left_label_cols >= 2 {
        let max_c = usize::from(margins.left_label_cols - 1);
        let mut used_rows: Vec<u16> = Vec::with_capacity(axis.ticks.len());
        for tick in &axis.ticks {
            let inv = (1.0 - tick.position).clamp(0.0, 1.0);
            let off = (inv * f32::from(pr.height.saturating_sub(1))).round() as u16;
            if used_rows.contains(&off) {
                continue;
            }
            used_rows.push(off);
            let short = truncate_to_display_cols(&tick.label, max_c, mode_2027);
            let w = str_display_width(&short, mode_2027) as u16;
            let x = margins.left_label_cols.saturating_sub(w + 1);
            push_stamp(labels, x, pr.y + off, cols, rows, muted_fg, false, short);
        }
    }

    if margins.right_label_cols >= 2
        && let Some(y2) = right_axis
    {
        let max_c = usize::from(margins.right_label_cols - 1);
        let rx = pr.x.saturating_add(pr.width).saturating_add(1);
        let mut used_rows: Vec<u16> = Vec::with_capacity(y2.ticks.len());
        for tick in &y2.ticks {
            let inv = (1.0 - tick.position).clamp(0.0, 1.0);
            let off = (inv * f32::from(pr.height.saturating_sub(1))).round() as u16;
            if used_rows.contains(&off) {
                continue;
            }
            used_rows.push(off);
            let short = truncate_to_display_cols(&tick.label, max_c, mode_2027);
            push_stamp(labels, rx, pr.y + off, cols, rows, muted_fg, false, short);
        }
    }

    if let Some(xy) = margins.bottom_x_row {
        let idxs = select_x_tick_indices(cats, f32::from(pr.width), 6.0);
        let unit_plot = PlotRect::new(0.0, 0.0, f32::from(pr.width), 1.0);
        let mut last_end: u16 = 0;
        for i in idxs {
            let Some(lbl) = spec.x_labels.get(i).filter(|s| !s.is_empty()) else {
                continue;
            };
            let short = truncate_to_display_cols(lbl, max_x_label_cols, mode_2027);
            let w = str_display_width(&short, mode_2027) as u16;
            let rel_x = if is_bar {
                (i as f32 + 0.5) * (f32::from(pr.width) / cats.max(1) as f32)
            } else {
                line_x_at(i, cats, unit_plot)
            };
            let max_x = cols.saturating_sub(w).max(pr.x);
            let tx = (pr.x as f32 + rel_x - f32::from(w) * 0.5)
                .round()
                .clamp(f32::from(pr.x), f32::from(max_x)) as u16;
            if tx >= last_end {
                push_stamp(labels, tx, xy, cols, rows, muted_fg, false, short);
                last_end = tx.saturating_add(w).saturating_add(1);
            }
        }
    }
}
