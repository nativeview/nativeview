//! Skia adapter for `nativeview-charts` (`SkiaTableSystem`).
//!
//! Paints Bar/StackedBar, Line/Area/Sparkline, Squarified Treemap, and Heatmap charts natively
//! onto [`PluginCanvas`] using `nativeview_charts::geometry` and `PluginCanvas::{measure_text, draw_text}`.
//! Recorded once into `PluginPictureCache` so warm frames replay with zero heap allocations.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nativeview_backend_skia::{to_skia_color, PluginCanvas, PluginTextStyle, SkiaTableSystem};
use nativeview_charts::axes::{AxisLayout, PlotRect, select_x_tick_indices, truncate_label};
use nativeview_charts::geometry::{
    category_count, compute_bar_rects, compute_chart_frame, compute_heatmap_layout,
    compute_line_series, compute_treemap_for_spec, compute_value_axis, line_x_at,
};
use nativeview_charts::{
    AXIS_Y, Chart, ChartKind, ChartPalette, ChartSelection, ChartSpec, chart_selection_of,
    treemap_pill_vertical,
};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSlot};
use skia_safe::{
    ClipOp, Color, Paint, PaintCap, PaintJoin, PaintStyle, PathBuilder, PathEffect, RRect, Rect,
};

/// `SkiaTableSystem` plugin drawing [`Chart`] (`nv.chart`) nodes natively via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct ChartSkiaSystem;

#[inline]
fn sk_color_alpha(c: Rgba, alpha_scale: f32) -> Color {
    let a = ((f32::from(c.a()) * alpha_scale).round().clamp(0.0, 255.0)) as u8;
    Color::from_argb(a, c.r(), c.g(), c.b())
}

fn fill_paint(color: Color) -> Paint {
    let mut p = Paint::default();
    p.set_anti_alias(true)
        .set_style(PaintStyle::Fill)
        .set_color(color);
    p
}

fn stroke_paint(color: Color, width: f32) -> Paint {
    let mut p = Paint::default();
    p.set_anti_alias(true)
        .set_style(PaintStyle::Stroke)
        .set_stroke_width(width)
        .set_stroke_cap(PaintCap::Round)
        .set_stroke_join(PaintJoin::Round)
        .set_color(color);
    p
}

impl SkiaTableSystem for ChartSkiaSystem {
    fn slot(&self) -> TableSlot {
        Chart::slot()
    }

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

        // Background surface
        let bg = fill_paint(to_skia_color(palette.bg.into()));
        target
            .canvas()
            .draw_rrect(RRect::new_rect_xy(Rect::from_wh(w, h), 6.0, 6.0), &bg);

        if let Some(ly) = frame.legend_y {
            paint_legend(&spec, &palette, plot.x, ly, target);
        }

        let selected = chart_selection_of(row);
        match spec.kind {
            ChartKind::Bar | ChartKind::StackedBar => paint_bars(&spec, &palette, plot, target),
            ChartKind::Line | ChartKind::Area | ChartKind::Sparkline => {
                paint_lines(&spec, &palette, plot, target)
            }
            ChartKind::Treemap => paint_treemap(&spec, &palette, plot, selected, target),
            ChartKind::Heatmap => paint_heatmap(&spec, &palette, plot, selected, target),
        }
        true
    }
}

fn paint_legend(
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
    for s in &spec.series {
        if s.name.is_empty() {
            continue;
        }
        let swatch = fill_paint(to_skia_color(palette.color(s.color_slot).into()));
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
    is_bar: bool,
    target: &PluginCanvas<'_>,
) {
    let grid_p = stroke_paint(to_skia_color(palette.grid.into()), 1.0);
    let axis_p = stroke_paint(to_skia_color(palette.axis.into()), 1.0);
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

fn paint_axis_titles(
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
}

fn paint_reference_lines(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    axis: &AxisLayout,
    target: &PluginCanvas<'_>,
) {
    for r in &spec.reference_lines {
        if r.axis != AXIS_Y || !r.value.is_finite() {
            continue;
        }
        let color = palette.color(r.color_slot);
        let mut paint = stroke_paint(to_skia_color(color.into()), 1.5);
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

fn paint_bars(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    target: &PluginCanvas<'_>,
) {
    let axis = compute_value_axis(spec, 5);
    paint_cartesian_axes(spec, palette, plot, &axis, true, target);
    let bars = compute_bar_rects(spec, plot, &axis);
    for b in &bars {
        if b.w <= 0.0 || b.h <= 0.0 {
            continue;
        }
        let rx = b.w.min(b.h).min(3.0);
        let fill = fill_paint(to_skia_color(palette.color(b.color_slot).into()));
        let rr = RRect::new_rect_xy(Rect::from_xywh(b.x, b.y, b.w, b.h), rx, rx);
        target.canvas().draw_rrect(rr, &fill);
    }
    paint_reference_lines(spec, palette, plot, &axis, target);
}

fn paint_lines(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    target: &PluginCanvas<'_>,
) {
    let axis = compute_value_axis(spec, 5);
    if spec.kind != ChartKind::Sparkline {
        paint_cartesian_axes(spec, palette, plot, &axis, false, target);
    }
    let polylines = compute_line_series(spec, plot, &axis);
    let stroke_w = if spec.kind == ChartKind::Sparkline { 1.75 } else { 2.0 };

    for (s, pts) in spec.series.iter().zip(&polylines) {
        if pts.is_empty() {
            continue;
        }
        let color = palette.color(s.color_slot);
        let fill_area = spec.kind == ChartKind::Area || s.area_fill;
        if fill_area && pts.len() >= 2 {
            let mut pb = PathBuilder::new();
            pb.move_to((pts[0].0, plot.bottom()));
            for &(x, y) in pts {
                pb.line_to((x, y));
            }
            pb.line_to((pts[pts.len() - 1].0, plot.bottom()));
            pb.close();
            let path = pb.detach();
            let area_paint = fill_paint(sk_color_alpha(color, 0.16));
            target.draw_path(&path, &area_paint);
        }
        if pts.len() >= 2 {
            let mut pb = PathBuilder::new();
            pb.move_to(pts[0]);
            for &pt in &pts[1..] {
                pb.line_to(pt);
            }
            let path = pb.detach();
            let mut stroke = stroke_paint(to_skia_color(color.into()), stroke_w);
            if s.dashed {
                stroke.set_path_effect(PathEffect::dash(&[5.0, 3.0], 0.0));
            }
            target.draw_path(&path, &stroke);
        } else {
            let dot = fill_paint(to_skia_color(color.into()));
            target.canvas().draw_circle(pts[0], 3.0, &dot);
        }
    }
    if spec.kind != ChartKind::Sparkline {
        paint_reference_lines(spec, palette, plot, &axis, target);
    }
}

fn paint_treemap(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    selected: Option<ChartSelection>,
    target: &PluginCanvas<'_>,
) {
    let layout = compute_treemap_for_spec(spec, plot);
    let canvas = target.canvas();
    let group_fill = fill_paint(to_skia_color(palette.surface.into()));
    let group_stroke = stroke_paint(to_skia_color(palette.grid.into()), 1.0);
    let hdr_style = PluginTextStyle {
        font_size: 10.0,
        font_weight: 600,
        color: palette.text,
        monospace: false,
    };
    let tile_title_style = PluginTextStyle {
        font_size: 11.0,
        font_weight: 600,
        color: palette.text,
        monospace: false,
    };
    let tile_detail_style = PluginTextStyle {
        font_size: 10.0,
        font_weight: 400,
        color: palette.text_muted,
        monospace: true,
    };

    for g in &layout.groups {
        let (gx, gy, gw, gh) = g.rect.to_pixels(plot.x, plot.y, plot.w, plot.h);
        if gw < 1.0 || gh < 1.0 {
            continue;
        }
        let rr = RRect::new_rect_xy(Rect::from_xywh(gx, gy, gw, gh), 6.0, 6.0);
        canvas.draw_rrect(rr, &group_fill);
        canvas.draw_rrect(rr, &group_stroke);

        if g.show_header
            && let Some(gm) = spec.treemap_groups.get(g.group_idx)
        {
            let (hx, hy, hw, hh) = g.header_rect.to_pixels(plot.x, plot.y, plot.w, plot.h);
            let max_c = ((hw - 16.0) / 6.5).floor().max(1.0) as usize;
            let lbl = truncate_label(&gm.label, max_c);
            let (tw, th) = target.measure_text(&lbl, hdr_style);
            let pill_w = (tw + 14.0).min((hw - 6.0).max(20.0));
            let (pill_y, pill_h) = treemap_pill_vertical(hy, hh);
            let pill_rect = Rect::from_xywh(hx + 4.0, pill_y, pill_w, pill_h);
            let pill = fill_paint(sk_color_alpha(palette.color(g.color_slot), 0.20));
            canvas.draw_rrect(
                RRect::new_rect_xy(pill_rect, pill_h * 0.5, pill_h * 0.5),
                &pill,
            );
            canvas.save();
            canvas.clip_rect(pill_rect, ClipOp::Intersect, true);
            target.draw_text(&lbl, hx + 11.0, pill_y + (pill_h - th) * 0.5, hdr_style);
            canvas.restore();
        }
    }

    for tile in &layout.tiles {
        let Some(item) = spec
            .treemap_groups
            .get(tile.group_idx)
            .and_then(|g| g.items.get(tile.item_idx))
        else {
            continue;
        };
        let (tx, ty, tw, th) = tile.rect.to_pixels(plot.x, plot.y, plot.w, plot.h);
        if tw < 1.0 || th < 1.0 {
            continue;
        }
        let is_selected = tile.group_idx <= u16::MAX as usize
            && tile.item_idx <= u16::MAX as usize
            && selected == Some(ChartSelection::new(tile.group_idx as u16, tile.item_idx as u16));
        let color = palette.color(tile.color_slot);
        let rr = RRect::new_rect_xy(Rect::from_xywh(tx, ty, tw, th), 4.0, 4.0);
        canvas.draw_rrect(rr, &fill_paint(sk_color_alpha(color, if is_selected { 0.38 } else { 0.22 })));
        if tile.hatched {
            let hatch_p = stroke_paint(sk_color_alpha(color, 0.38), 1.5);
            canvas.save();
            canvas.clip_rrect(rr, ClipOp::Intersect, true);
            let step = 10.0f32;
            let mut offset = -th;
            while offset < tw + th {
                canvas.draw_line((tx + offset, ty + th), (tx + offset + th, ty), &hatch_p);
                offset += step;
            }
            canvas.restore();
        }
        let border = if is_selected {
            stroke_paint(to_skia_color(palette.focus.into()), 2.25)
        } else {
            stroke_paint(sk_color_alpha(color, 0.75), 1.0)
        };
        canvas.draw_rrect(rr, &border);

        if tile.show_label || tile.show_detail {
            canvas.save();
            canvas.clip_rect(Rect::from_xywh(tx, ty, tw, th), ClipOp::Intersect, true);
            if tile.show_label {
                let max_c = ((tw - 10.0) / 6.5).floor().max(1.0) as usize;
                let short = truncate_label(&item.label, max_c);
                target.draw_text(&short, tx + 6.0, ty + 4.0, tile_title_style);
            }
            if tile.show_detail {
                let max_c = ((tw - 10.0) / 6.0).floor().max(1.0) as usize;
                let short = truncate_label(&item.detail, max_c);
                target.draw_text(&short, tx + 6.0, ty + 18.0, tile_detail_style);
            }
            canvas.restore();
        }
    }
}

fn paint_heatmap(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    selected: Option<ChartSelection>,
    target: &PluginCanvas<'_>,
) {
    let layout = compute_heatmap_layout(spec, plot);
    if layout.rows == 0 || layout.cols == 0 {
        return;
    }
    let (cell_w, cell_h, gap) = (layout.cell_w, layout.cell_h, layout.gap);
    let axis_style = PluginTextStyle {
        font_size: 10.0,
        font_weight: 400,
        color: palette.text_muted,
        monospace: true,
    };
    let cell_style = PluginTextStyle {
        font_size: 10.0,
        font_weight: 600,
        color: palette.text,
        monospace: true,
    };

    for (ri, lbl) in spec.y_labels.iter().take(layout.rows).enumerate() {
        let short = truncate_label(lbl, 10);
        let (tw, th) = target.measure_text(&short, axis_style);
        let cy = plot.y + ri as f32 * (cell_h + gap) + (cell_h - th) * 0.5;
        target.draw_text(&short, (plot.x - 8.0 - tw).max(2.0), cy, axis_style);
    }
    for (ci, lbl) in spec.x_labels.iter().take(layout.cols).enumerate() {
        let short = truncate_label(lbl, 8);
        let (tw, _) = target.measure_text(&short, axis_style);
        let cx = plot.x + ci as f32 * (cell_w + gap) + (cell_w - tw) * 0.5;
        target.draw_text(&short, cx, plot.bottom() + 4.0, axis_style);
    }

    let canvas = target.canvas();
    for cell in &layout.cells {
        let Some(data) = spec.heatmap_cells.get(cell.cell_idx) else {
            continue;
        };
        let is_selected = cell.row <= u16::MAX as usize
            && cell.col <= u16::MAX as usize
            && selected == Some(ChartSelection::new(cell.row as u16, cell.col as u16));
        let color = palette.color(cell.color_slot);
        let rr = RRect::new_rect_xy(Rect::from_xywh(cell.x, cell.y, cell.w, cell.h), 4.0, 4.0);
        canvas.draw_rrect(rr, &fill_paint(sk_color_alpha(color, if is_selected { 0.42 } else { 0.28 })));
        let border = if is_selected {
            stroke_paint(to_skia_color(palette.focus.into()), 2.25)
        } else {
            stroke_paint(sk_color_alpha(color, 0.8), 1.0)
        };
        canvas.draw_rrect(rr, &border);
        if !data.label.is_empty() && cell.w >= 26.0 && cell.h >= 18.0 {
            let max_c = ((cell.w - 6.0) / 6.0).floor().max(1.0) as usize;
            let short = truncate_label(&data.label, max_c);
            let (tw, th) = target.measure_text(&short, cell_style);
            target.draw_text(
                &short,
                cell.x + (cell.w - tw) * 0.5,
                cell.y + (cell.h - th) * 0.5,
                cell_style,
            );
        }
    }
    paint_axis_titles(spec, palette, plot, target);
}

#[cfg(test)]
mod tests;
