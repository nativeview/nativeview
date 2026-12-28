//! Skia chart painting helpers across all 10 [`ChartKind`] variants.

use std::cell::RefCell;

use nativeview_backend_skia::{to_skia_color, PluginCanvas, PluginTextStyle};
use nativeview_charts::axes::{
    AxisLayout, PlotRect, format_axis_value, select_x_tick_indices, truncate_label,
};
use nativeview_charts::geometry::{
    BarRect, CubicScratch, CubicSegment, category_count, compute_bar_rects_dual,
    compute_line_series_dual, compute_monotone_cubic_with_scratch, compute_secondary_value_axis,
    compute_value_axis, line_x_at,
};

thread_local! {
    static SKIA_CUBIC_SCRATCH: RefCell<(CubicScratch, Vec<CubicSegment>)> =
        RefCell::new((CubicScratch::default(), Vec::new()));
}
use nativeview_charts::{
    AXIS_Y, AXIS_Y2, ChartColorSlot, ChartKind, ChartPalette, ChartSelection, ChartSeries,
    ChartSeriesKind, ChartSpec, ChartYAxis,
};
use nativeview_store::Rgba;
use skia_safe::{Color, Paint, PaintCap, PaintJoin, PaintStyle, PathBuilder, PathEffect, RRect, Rect};

#[inline]
pub(crate) fn sk_color_alpha(c: Rgba, alpha_scale: f32) -> Color {
    let a = ((f32::from(c.a()) * alpha_scale).round().clamp(0.0, 255.0)) as u8;
    Color::from_argb(a, c.r(), c.g(), c.b())
}

pub(crate) fn fill_paint(color: Color) -> Paint {
    let mut p = Paint::default();
    p.set_anti_alias(true)
        .set_style(PaintStyle::Fill)
        .set_color(color);
    p
}

pub(crate) fn stroke_paint(color: Color, width: f32) -> Paint {
    let mut p = Paint::default();
    p.set_anti_alias(true)
        .set_style(PaintStyle::Stroke)
        .set_stroke_width(width)
        .set_stroke_cap(PaintCap::Round)
        .set_stroke_join(PaintJoin::Round)
        .set_color(color);
    p
}

pub(crate) fn paint_legend(
    spec: &ChartSpec,
    palette: &ChartPalette,
    start_x: f32,
    y: f32,
    target: &PluginCanvas<'_>,
) {
    let style = PluginTextStyle {
        font_size: 11.0,
        font_weight: 500,
        color: palette.text_muted,
        monospace: false,
    };
    let mut cx = start_x;
    if spec.kind.is_polar() {
        if let Some(first) = spec.series.first() {
            for (i, pt) in first.points.iter().enumerate() {
                if pt.label.is_empty() {
                    continue;
                }
                let slot = pt.color_slot.unwrap_or_else(|| ChartColorSlot::series(i));
                let swatch = fill_paint(to_skia_color(palette.color(slot)));
                target.canvas().draw_rrect(
                    RRect::new_rect_xy(Rect::from_xywh(cx, y - 4.0, 8.0, 8.0), 2.0, 2.0),
                    &swatch,
                );
                cx += 12.0;
                let (tw, th) = target.measure_text(&pt.label, style);
                target.draw_text(&pt.label, cx, y - th * 0.5, style);
                cx += tw + 14.0;
            }
        }
        return;
    }
    for s in &spec.series {
        if s.name.is_empty() {
            continue;
        }
        let swatch = fill_paint(to_skia_color(palette.color(s.color_slot)));
        target.canvas().draw_rrect(
            RRect::new_rect_xy(Rect::from_xywh(cx, y - 4.0, 8.0, 8.0), 2.0, 2.0),
            &swatch,
        );
        cx += 12.0;
        let (tw, th) = target.measure_text(&s.name, style);
        target.draw_text(&s.name, cx, y - th * 0.5, style);
        cx += tw + 14.0;
    }
}

fn paint_cartesian_axes(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    axis: &AxisLayout,
    right_axis: Option<&AxisLayout>,
    is_bar: bool,
    target: &PluginCanvas<'_>,
) {
    let grid_p = stroke_paint(to_skia_color(palette.grid), 1.0);
    let axis_p = stroke_paint(to_skia_color(palette.axis), 1.0);
    let tick_style = PluginTextStyle {
        font_size: 10.0,
        font_weight: 400,
        color: palette.text_muted,
        monospace: true,
    };
    let label_style = PluginTextStyle {
        font_size: 11.0,
        font_weight: 400,
        color: palette.text_muted,
        monospace: false,
    };

    if spec.horizontal && is_bar {
        for tick in &axis.ticks {
            let x = plot.x + tick.position * plot.w;
            if spec.show_grid {
                target.canvas().draw_line((x, plot.y), (x, plot.bottom()), &grid_p);
            }
            if spec.show_axes {
                let (tw, _) = target.measure_text(&tick.label, tick_style);
                target.draw_text(&tick.label, x - tw * 0.5, plot.bottom() + 4.0, tick_style);
            }
        }
        if spec.show_axes {
            let cats = category_count(spec);
            let slot_h = if cats > 0 { plot.h / cats as f32 } else { plot.h };
            for (ci, lbl) in spec.x_labels.iter().enumerate() {
                let short = truncate_label(lbl, 12);
                let (tw, th) = target.measure_text(&short, label_style);
                let cy = plot.y + (ci as f32 + 0.5) * slot_h - th * 0.5;
                target.draw_text(&short, (plot.x - 8.0 - tw).max(2.0), cy, label_style);
            }
            paint_axis_titles(spec, palette, plot, target);
        }
        return;
    }

    for tick in &axis.ticks {
        let y = plot.bottom() - tick.position * plot.h;
        if spec.show_grid {
            target.canvas().draw_line((plot.x, y), (plot.right(), y), &grid_p);
        }
        if spec.show_axes {
            let (tw, th) = target.measure_text(&tick.label, tick_style);
            target.draw_text(&tick.label, (plot.x - 8.0 - tw).max(2.0), y - th * 0.5, tick_style);
        }
    }

    if let Some(ra) = right_axis
        && spec.show_axes
    {
        for tick in &ra.ticks {
            let y = plot.bottom() - tick.position * plot.h;
            let (_, th) = target.measure_text(&tick.label, tick_style);
            target.draw_text(&tick.label, plot.right() + 8.0, y - th * 0.5, tick_style);
        }
    }

    if spec.show_axes {
        target
            .canvas()
            .draw_line((plot.x, plot.bottom()), (plot.right(), plot.bottom()), &axis_p);
        let cats = category_count(spec);
        let idxs = select_x_tick_indices(cats, plot.w, 64.0);
        for i in idxs {
            let Some(lbl) = spec.x_labels.get(i).filter(|s| !s.is_empty()) else {
                continue;
            };
            let cx = if is_bar {
                plot.x + (i as f32 + 0.5) * (plot.w / cats.max(1) as f32)
            } else {
                line_x_at(i, cats, plot)
            };
            let (tw, _) = target.measure_text(lbl, tick_style);
            let tx = if !is_bar && i == 0 {
                cx
            } else if !is_bar && i + 1 == cats {
                (cx - tw).max(plot.x)
            } else {
                (cx - tw * 0.5).clamp(plot.x, (plot.right() - tw).max(plot.x))
            };
            target.draw_text(lbl, tx, plot.bottom() + 4.0, tick_style);
        }
        paint_axis_titles(spec, palette, plot, target);
    }
}

pub(crate) fn paint_axis_titles(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    target: &PluginCanvas<'_>,
) {
    let title_style = PluginTextStyle {
        font_size: 11.0,
        font_weight: 500,
        color: palette.text_muted,
        monospace: false,
    };
    if !spec.x_title.is_empty() {
        let (tw, _) = target.measure_text(&spec.x_title, title_style);
        target.draw_text(
            &spec.x_title,
            plot.x + (plot.w - tw) * 0.5,
            plot.bottom() + 20.0,
            title_style,
        );
    }
    if !spec.y_title.is_empty() {
        let (tw, th) = target.measure_text(&spec.y_title, title_style);
        let cy = plot.y + plot.h * 0.5;
        let canvas = target.canvas();
        canvas.save();
        canvas.translate((13.0, cy));
        canvas.rotate(-90.0, None);
        target.draw_text(&spec.y_title, -tw * 0.5, -th * 0.5, title_style);
        canvas.restore();
    }
    if !spec.y2_title.is_empty() && spec.has_secondary_y_axis() {
        let (tw, th) = target.measure_text(&spec.y2_title, title_style);
        let cy = plot.y + plot.h * 0.5;
        let canvas = target.canvas();
        canvas.save();
        canvas.translate((plot.right() + 52.0, cy));
        canvas.rotate(90.0, None);
        target.draw_text(&spec.y2_title, -tw * 0.5, -th * 0.5, title_style);
        canvas.restore();
    }
}

fn paint_reference_lines(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    left_axis: &AxisLayout,
    right_axis: Option<&AxisLayout>,
    target: &PluginCanvas<'_>,
) {
    for r in &spec.reference_lines {
        if (r.axis != AXIS_Y && r.axis != AXIS_Y2) || !r.value.is_finite() {
            continue;
        }
        let axis = if r.axis == AXIS_Y2 {
            right_axis.unwrap_or(left_axis)
        } else {
            left_axis
        };
        let color = palette.color(r.color_slot);
        let mut paint = stroke_paint(to_skia_color(color), 1.5);
        if r.dashed {
            paint.set_path_effect(PathEffect::dash(&[5.0, 4.0], 0.0));
        }
        let lbl_style = PluginTextStyle {
            font_size: 10.0,
            font_weight: 500,
            color,
            monospace: true,
        };
        if spec.horizontal && matches!(spec.kind, ChartKind::Bar | ChartKind::StackedBar) {
            let x = plot.x + axis.map(r.value) * plot.w;
            target.canvas().draw_line((x, plot.y), (x, plot.bottom()), &paint);
            if !r.label.is_empty() {
                target.draw_text(&r.label, (x + 4.0).min(plot.right() - 40.0), plot.y + 2.0, lbl_style);
            }
        } else {
            let y = plot.bottom() - axis.map(r.value) * plot.h;
            target.canvas().draw_line((plot.x, y), (plot.right(), y), &paint);
            if !r.label.is_empty() {
                let (tw, th) = target.measure_text(&r.label, lbl_style);
                target.draw_text(
                    &r.label,
                    (plot.right() - 4.0 - tw).max(plot.x),
                    (y - th - 2.0).max(plot.y),
                    lbl_style,
                );
            }
        }
    }
}

fn paint_bar_rects(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    bars: &[BarRect],
    selected: Option<ChartSelection>,
    hovered: Option<ChartSelection>,
    target: &PluginCanvas<'_>,
) {
    let horiz = spec.horizontal && matches!(spec.kind, ChartKind::Bar | ChartKind::StackedBar);
    let lbl_style = PluginTextStyle {
        font_size: 10.0,
        font_weight: 500,
        color: palette.text_muted,
        monospace: true,
    };
    for b in bars {
        if b.w <= 0.0 || b.h <= 0.0 {
            continue;
        }
        let rx = b.w.min(b.h).min(3.0);
        let fill = fill_paint(to_skia_color(palette.color(b.color_slot)));
        let rr = RRect::new_rect_xy(Rect::from_xywh(b.x, b.y, b.w, b.h), rx, rx);
        target.canvas().draw_rrect(rr, &fill);

        let sel = (b.series_idx <= u16::MAX as usize && b.point_idx <= u16::MAX as usize)
            .then(|| ChartSelection::new(b.series_idx as u16, b.point_idx as u16));
        if sel.is_some() && (sel == selected || sel == hovered) {
            let bw = if sel == selected { 2.25 } else { 1.5 };
            let border = stroke_paint(to_skia_color(palette.focus), bw);
            target.canvas().draw_rrect(rr, &border);
        }

        if spec.show_bar_labels {
            let fmt = match b.y_axis {
                ChartYAxis::Left => spec.y_format,
                ChartYAxis::Right => spec.y2_format,
            };
            let pt_lbl = spec
                .series
                .get(b.series_idx)
                .and_then(|s| s.points.get(b.point_idx))
                .map(|p| p.label.as_str())
                .filter(|l| !l.is_empty());
            let formatted;
            let text = if let Some(l) = pt_lbl {
                l
            } else {
                formatted = format_axis_value(f64::from(b.value), fmt);
                formatted.as_str()
            };
            let (tw, th) = target.measure_text(text, lbl_style);
            if horiz {
                target.draw_text(text, b.x + b.w + 4.0, b.y + (b.h - th) * 0.5, lbl_style);
            } else if b.w >= 14.0 {
                let ly = if b.value >= 0.0 {
                    (b.y - th - 2.0).max(plot.y - th)
                } else {
                    b.y + b.h + 2.0
                };
                target.draw_text(text, b.x + (b.w - tw) * 0.5, ly, lbl_style);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_series_curve(
    series_idx: usize,
    s: &ChartSeries,
    pts: &[(f32, f32)],
    scale: nativeview_charts::AxisScale,
    force_area: bool,
    stroke_w: f32,
    plot: PlotRect,
    palette: &ChartPalette,
    selected: Option<ChartSelection>,
    target: &PluginCanvas<'_>,
) {
    if pts.is_empty() {
        return;
    }
    let color = palette.color(s.color_slot);
    let fill_area = force_area || s.area_fill;
    let use_smooth = s.smooth && pts.len() >= 3;
    SKIA_CUBIC_SCRATCH.with_borrow_mut(|(scratch, segs)| {
        segs.clear();
        if use_smooth {
            compute_monotone_cubic_with_scratch(pts, scratch, segs);
        }

        if fill_area && pts.len() >= 2 {
            let mut pb = PathBuilder::new();
            pb.move_to((pts[0].0, plot.bottom()));
            pb.line_to(pts[0]);
            if use_smooth {
                for seg in segs.iter() {
                    pb.cubic_to(seg.c1, seg.c2, seg.p1);
                }
            } else {
                for &pt in &pts[1..] {
                    pb.line_to(pt);
                }
            }
            pb.line_to((pts[pts.len() - 1].0, plot.bottom()));
            pb.close();
            let path = pb.detach();
            target.draw_path(&path, &fill_paint(sk_color_alpha(color, 0.16)));
        }
        if pts.len() >= 2 {
            let mut pb = PathBuilder::new();
            pb.move_to(pts[0]);
            if use_smooth {
                for seg in segs.iter() {
                    pb.cubic_to(seg.c1, seg.c2, seg.p1);
                }
            } else {
                for &pt in &pts[1..] {
                    pb.line_to(pt);
                }
            }
            let path = pb.detach();
            let mut stroke = stroke_paint(to_skia_color(color), stroke_w);
            if s.dashed {
                stroke.set_path_effect(PathEffect::dash(&[5.0, 3.0], 0.0));
            }
            target.draw_path(&path, &stroke);

            let mut pt_iter = s
                .points
                .iter()
                .enumerate()
                .filter(|(_, p)| nativeview_charts::geometry::cartesian::is_plottable_point(p.y, scale));
            for &pt in pts {
                if let Some((pi, dp)) = pt_iter.next() {
                    if let Some(override_slot) = dp.color_slot {
                        target
                            .canvas()
                            .draw_circle(pt, 3.5, &fill_paint(to_skia_color(palette.color(override_slot))));
                    }
                    if selected.is_some_and(|sel| usize::from(sel.group_idx) == series_idx && usize::from(sel.item_idx) == pi) {
                        target.canvas().draw_circle(pt, 5.0, &fill_paint(to_skia_color(palette.focus)));
                        target.canvas().draw_circle(pt, 2.5, &fill_paint(to_skia_color(palette.surface)));
                    }
                }
            }
        } else {
            let pt_opt = s
                .points
                .iter()
                .enumerate()
                .find(|(_, p)| nativeview_charts::geometry::cartesian::is_plottable_point(p.y, scale));
            let slot = pt_opt.and_then(|(_, p)| p.color_slot).unwrap_or(s.color_slot);
            target
                .canvas()
                .draw_circle(pts[0], 3.0, &fill_paint(to_skia_color(palette.color(slot))));
            if let Some((pi, _)) = pt_opt
                && selected.is_some_and(|sel| usize::from(sel.group_idx) == series_idx && usize::from(sel.item_idx) == pi)
            {
                target.canvas().draw_circle(pts[0], 5.0, &fill_paint(to_skia_color(palette.focus)));
                target.canvas().draw_circle(pts[0], 2.5, &fill_paint(to_skia_color(palette.surface)));
            }
        }
    });
}

fn paint_hover_crosshair(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    bars: &[BarRect],
    polylines: &[Vec<(f32, f32)>],
    hovered: Option<ChartSelection>,
    target: &PluginCanvas<'_>,
) {
    if !spec.show_crosshair {
        return;
    }
    let Some(h) = hovered else { return };
    let mut rule = stroke_paint(to_skia_color(palette.focus), 1.0);
    rule.set_path_effect(PathEffect::dash(&[3.0, 3.0], 0.0));
    if let Some(pts) = polylines.get(h.group_idx as usize)
        && let Some(s) = spec.series.get(h.group_idx as usize)
    {
        let sc = if spec.kind == ChartKind::Composed && s.y_axis == ChartYAxis::Right {
            spec.y2_scale
        } else {
            spec.y_scale
        };
        let mut pt_iter = s
            .points
            .iter()
            .enumerate()
            .filter(|(_, p)| nativeview_charts::geometry::cartesian::is_plottable_point(p.y, sc));
        if let Some(&(hx, hy)) = pts.iter().zip(&mut pt_iter).find_map(|(xy, (pi, _))| {
            (pi == usize::from(h.item_idx)).then_some(xy)
        }) {
            target.canvas().draw_line((hx, plot.y), (hx, plot.bottom()), &rule);
            target.canvas().draw_circle((hx, hy), 4.0, &fill_paint(to_skia_color(palette.focus)));
            return;
        }
    }
    let horiz = spec.horizontal && matches!(spec.kind, ChartKind::Bar | ChartKind::StackedBar);
    if let Some(b) = bars
        .iter()
        .find(|b| b.series_idx == h.group_idx as usize && b.point_idx == h.item_idx as usize)
    {
        if horiz {
            let cy = b.y + b.h * 0.5;
            let tip_x = if b.value >= 0.0 { b.x + b.w } else { b.x };
            target.canvas().draw_line((plot.x, cy), (plot.right(), cy), &rule);
            target.canvas().draw_circle((tip_x, cy), 4.0, &fill_paint(to_skia_color(palette.focus)));
        } else {
            let cx = b.x + b.w * 0.5;
            let tip_y = if b.value >= 0.0 { b.y } else { b.y + b.h };
            target.canvas().draw_line((cx, plot.y), (cx, plot.bottom()), &rule);
            target.canvas().draw_circle((cx, tip_y), 4.0, &fill_paint(to_skia_color(palette.focus)));
        }
    }
}

pub(crate) fn paint_bars(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    selected: Option<ChartSelection>,
    hovered: Option<ChartSelection>,
    target: &PluginCanvas<'_>,
) {
    let axis = compute_value_axis(spec, 5);
    paint_cartesian_axes(spec, palette, plot, &axis, None, true, target);
    let bars = compute_bar_rects_dual(spec, plot, &axis, &axis);
    paint_bar_rects(spec, palette, plot, &bars, selected, hovered, target);
    paint_reference_lines(spec, palette, plot, &axis, None, target);
    paint_hover_crosshair(spec, palette, plot, &bars, &[], hovered, target);
}

pub(crate) fn paint_lines(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    selected: Option<ChartSelection>,
    hovered: Option<ChartSelection>,
    target: &PluginCanvas<'_>,
) {
    let axis = compute_value_axis(spec, 5);
    if spec.kind != ChartKind::Sparkline {
        paint_cartesian_axes(spec, palette, plot, &axis, None, false, target);
    }
    let polylines = compute_line_series_dual(spec, plot, &axis, &axis);
    let stroke_w = if spec.kind == ChartKind::Sparkline { 1.75 } else { 2.0 };
    for (si, (s, pts)) in spec.series.iter().zip(&polylines).enumerate() {
        paint_series_curve(si, s, pts, axis.scale, spec.kind == ChartKind::Area, stroke_w, plot, palette, selected, target);
    }
    if spec.kind != ChartKind::Sparkline {
        paint_reference_lines(spec, palette, plot, &axis, None, target);
        paint_hover_crosshair(spec, palette, plot, &[], &polylines, hovered, target);
    }
}

pub(crate) fn paint_composed(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    selected: Option<ChartSelection>,
    hovered: Option<ChartSelection>,
    target: &PluginCanvas<'_>,
) {
    let left_axis = compute_value_axis(spec, 5);
    let right_axis = spec
        .has_secondary_y_axis()
        .then(|| compute_secondary_value_axis(spec, 5));
    let has_bars = spec.series.iter().any(|s| {
        matches!(s.resolved_kind(spec.kind), ChartSeriesKind::Bar | ChartSeriesKind::StackedBar)
    });
    paint_cartesian_axes(spec, palette, plot, &left_axis, right_axis.as_ref(), has_bars, target);
    let ra_ref = right_axis.as_ref().unwrap_or(&left_axis);
    let bars = compute_bar_rects_dual(spec, plot, &left_axis, ra_ref);
    paint_bar_rects(spec, palette, plot, &bars, selected, hovered, target);

    let polylines = compute_line_series_dual(spec, plot, &left_axis, ra_ref);
    for (si, (s, pts)) in spec.series.iter().zip(&polylines).enumerate() {
        if pts.is_empty() {
            continue;
        }
        let sc = match s.y_axis { ChartYAxis::Left => left_axis.scale, ChartYAxis::Right => ra_ref.scale };
        let force_area = s.resolved_kind(spec.kind) == ChartSeriesKind::Area;
        paint_series_curve(si, s, pts, sc, force_area, 2.0, plot, palette, selected, target);
    }
    paint_reference_lines(spec, palette, plot, &left_axis, right_axis.as_ref(), target);
    paint_hover_crosshair(spec, palette, plot, &bars, &polylines, hovered, target);
}
