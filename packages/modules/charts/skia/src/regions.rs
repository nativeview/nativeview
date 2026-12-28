//! Skia polar (Pie/Donut), Treemap, and Heatmap chart painters shared by [`super`].

use nativeview_backend_skia::{to_skia_color, PluginCanvas, PluginTextStyle};
use nativeview_charts::axes::{PlotRect, truncate_label};
use nativeview_charts::geometry::{
    PieSliceArc, compute_heatmap_layout, compute_pie_layout, compute_treemap_for_spec,
};
use nativeview_charts::{ChartPalette, ChartSelection, ChartSpec, treemap_pill_vertical};
use skia_safe::{ClipOp, PathBuilder, RRect, Rect};

use crate::paint::{fill_paint, paint_axis_titles, sk_color_alpha, stroke_paint};

pub(crate) fn paint_pie(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    selected: Option<ChartSelection>,
    hovered: Option<ChartSelection>,
    target: &PluginCanvas<'_>,
) {
    let layout = compute_pie_layout(spec, plot);
    if layout.slices.is_empty() { return; }
    let (cx, cy, r_out, r_in) = (layout.cx, layout.cy, layout.outer_radius, layout.inner_radius);

    for slice in &layout.slices {
        let sel = (slice.slice_idx <= u16::MAX as usize)
            .then(|| ChartSelection::new(0, slice.slice_idx as u16));
        let is_selected = sel.is_some() && sel == selected;
        let is_hovered = sel.is_some() && sel == hovered;
        let fill = fill_paint(to_skia_color(palette.color(slice.color_slot)));

        if slice.is_full_circle {
            let mut pb = PathBuilder::new();
            pb.add_circle((cx, cy), r_out, None);
            if r_in > 0.5 { pb.add_circle((cx, cy), r_in, Some(skia_safe::PathDirection::CCW)); }
            let path = pb.detach();
            target.draw_path(&path, &fill);
            if is_selected || is_hovered {
                target.draw_path(&path, &stroke_paint(to_skia_color(palette.focus), if is_selected { 2.25 } else { 1.5 }));
            }
        } else {
            let start_deg = slice.start_angle.to_degrees();
            let sweep_deg = (slice.end_angle - slice.start_angle).to_degrees();
            let outer_rect = Rect::from_xywh(cx - r_out, cy - r_out, r_out * 2.0, r_out * 2.0);
            let mut pb = PathBuilder::new();
            let (ox0, oy0) = PieSliceArc::polar_point(cx, cy, r_out, slice.start_angle);
            if r_in > 0.5 {
                let inner_rect = Rect::from_xywh(cx - r_in, cy - r_in, r_in * 2.0, r_in * 2.0);
                pb.move_to((ox0, oy0));
                pb.arc_to(outer_rect, start_deg, sweep_deg, false);
                pb.arc_to(inner_rect, start_deg + sweep_deg, -sweep_deg, false);
                pb.close();
            } else {
                pb.move_to((cx, cy));
                pb.line_to((ox0, oy0));
                pb.arc_to(outer_rect, start_deg, sweep_deg, false);
                pb.close();
            }
            let path = pb.detach();
            target.draw_path(&path, &fill);
            if is_selected || is_hovered {
                target.draw_path(&path, &stroke_paint(to_skia_color(palette.focus), if is_selected { 2.25 } else { 1.5 }));
            }
        }
    }

    if r_in >= 18.0 && (!spec.center_metric.is_empty() || !spec.center_label.is_empty()) {
        let max_c = ((r_in * 1.65) / 7.5).floor().max(4.0) as usize;
        if !spec.center_metric.is_empty() {
            let m_style = PluginTextStyle { font_size: 15.0, font_weight: 700, color: palette.text, monospace: true };
            let short = truncate_label(&spec.center_metric, max_c);
            let (tw, th) = target.measure_text(&short, m_style);
            let y = if spec.center_label.is_empty() { cy - th * 0.5 } else { cy - th };
            target.draw_text(&short, cx - tw * 0.5, y, m_style);
        }
        if !spec.center_label.is_empty() {
            let l_style = PluginTextStyle { font_size: 10.0, font_weight: 500, color: palette.text_muted, monospace: false };
            let short = truncate_label(&spec.center_label, max_c + 4);
            let (tw, _) = target.measure_text(&short, l_style);
            let y = if spec.center_metric.is_empty() { cy - 5.0 } else { cy + 3.0 };
            target.draw_text(&short, cx - tw * 0.5, y, l_style);
        }
    }
}

pub(crate) fn paint_treemap(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    selected: Option<ChartSelection>,
    hovered: Option<ChartSelection>,
    target: &PluginCanvas<'_>,
) {
    let layout = compute_treemap_for_spec(spec, plot);
    let canvas = target.canvas();
    let group_fill = fill_paint(to_skia_color(palette.surface));
    let group_stroke = stroke_paint(to_skia_color(palette.grid), 1.0);
    let hdr_style = PluginTextStyle { font_size: 10.0, font_weight: 600, color: palette.text, monospace: false };
    let tile_title_style = PluginTextStyle { font_size: 11.0, font_weight: 600, color: palette.text, monospace: false };
    let tile_detail_style = PluginTextStyle { font_size: 10.0, font_weight: 400, color: palette.text_muted, monospace: true };

    for g in &layout.groups {
        let (gx, gy, gw, gh) = g.rect.to_pixels(plot.x, plot.y, plot.w, plot.h);
        if gw < 1.0 || gh < 1.0 { continue; }
        let rr = RRect::new_rect_xy(Rect::from_xywh(gx, gy, gw, gh), 6.0, 6.0);
        canvas.draw_rrect(rr, &group_fill);
        canvas.draw_rrect(rr, &group_stroke);
        if g.show_header && let Some(gm) = spec.treemap_groups.get(g.group_idx) {
            let (hx, hy, hw, hh) = g.header_rect.to_pixels(plot.x, plot.y, plot.w, plot.h);
            let max_c = ((hw - 16.0) / 6.5).floor().max(1.0) as usize;
            let lbl = truncate_label(&gm.label, max_c);
            let (tw, th) = target.measure_text(&lbl, hdr_style);
            let pill_w = (tw + 14.0).min((hw - 6.0).max(20.0));
            let (pill_y, pill_h) = treemap_pill_vertical(hy, hh);
            let pill_rect = Rect::from_xywh(hx + 4.0, pill_y, pill_w, pill_h);
            canvas.draw_rrect(RRect::new_rect_xy(pill_rect, pill_h * 0.5, pill_h * 0.5), &fill_paint(sk_color_alpha(palette.color(g.color_slot), 0.20)));
            canvas.save();
            canvas.clip_rect(pill_rect, ClipOp::Intersect, true);
            target.draw_text(&lbl, hx + 11.0, pill_y + (pill_h - th) * 0.5, hdr_style);
            canvas.restore();
        }
    }

    for tile in &layout.tiles {
        let Some(item) = spec.treemap_groups.get(tile.group_idx).and_then(|g| g.items.get(tile.item_idx)) else { continue };
        let (tx, ty, tw, th) = tile.rect.to_pixels(plot.x, plot.y, plot.w, plot.h);
        if tw < 1.0 || th < 1.0 { continue; }
        let cur = (tile.group_idx <= u16::MAX as usize && tile.item_idx <= u16::MAX as usize)
            .then(|| ChartSelection::new(tile.group_idx as u16, tile.item_idx as u16));
        let is_selected = cur.is_some() && cur == selected;
        let is_hovered = cur.is_some() && cur == hovered;
        let color = palette.color(tile.color_slot);
        let rr = RRect::new_rect_xy(Rect::from_xywh(tx, ty, tw, th), 4.0, 4.0);
        let alpha = if is_selected { 0.38 } else if is_hovered { 0.34 } else { 0.22 };
        canvas.draw_rrect(rr, &fill_paint(sk_color_alpha(color, alpha)));
        if tile.hatched {
            let hatch_p = stroke_paint(sk_color_alpha(color, 0.38), 1.5);
            canvas.save();
            canvas.clip_rrect(rr, ClipOp::Intersect, true);
            let mut offset = -th;
            while offset < tw + th {
                canvas.draw_line((tx + offset, ty + th), (tx + offset + th, ty), &hatch_p);
                offset += 10.0;
            }
            canvas.restore();
        }
        let border = if is_selected {
            stroke_paint(to_skia_color(palette.focus), 2.25)
        } else if is_hovered {
            stroke_paint(to_skia_color(palette.focus), 1.5)
        } else {
            stroke_paint(sk_color_alpha(color, 0.75), 1.0)
        };
        canvas.draw_rrect(rr, &border);
        if tile.show_label || tile.show_detail {
            canvas.save();
            canvas.clip_rect(Rect::from_xywh(tx, ty, tw, th), ClipOp::Intersect, true);
            if tile.show_label {
                let max_c = ((tw - 10.0) / 6.5).floor().max(1.0) as usize;
                target.draw_text(&truncate_label(&item.label, max_c), tx + 6.0, ty + 4.0, tile_title_style);
            }
            if tile.show_detail {
                let max_c = ((tw - 10.0) / 6.0).floor().max(1.0) as usize;
                target.draw_text(&truncate_label(&item.detail, max_c), tx + 6.0, ty + 18.0, tile_detail_style);
            }
            canvas.restore();
        }
    }
}

pub(crate) fn paint_heatmap(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    selected: Option<ChartSelection>,
    hovered: Option<ChartSelection>,
    target: &PluginCanvas<'_>,
) {
    let layout = compute_heatmap_layout(spec, plot);
    if layout.rows == 0 || layout.cols == 0 { return; }
    let (cell_w, cell_h, gap) = (layout.cell_w, layout.cell_h, layout.gap);
    let axis_style = PluginTextStyle { font_size: 10.0, font_weight: 400, color: palette.text_muted, monospace: true };
    let cell_style = PluginTextStyle { font_size: 10.0, font_weight: 600, color: palette.text, monospace: true };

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
        let Some(data) = spec.heatmap_cells.get(cell.cell_idx) else { continue };
        let cur = (cell.row <= u16::MAX as usize && cell.col <= u16::MAX as usize)
            .then(|| ChartSelection::new(cell.row as u16, cell.col as u16));
        let is_selected = cur.is_some() && cur == selected;
        let is_hovered = cur.is_some() && cur == hovered;
        let color = palette.color(cell.color_slot);
        let rr = RRect::new_rect_xy(Rect::from_xywh(cell.x, cell.y, cell.w, cell.h), 4.0, 4.0);
        let alpha = if is_selected { 0.42 } else if is_hovered { 0.36 } else { 0.28 };
        canvas.draw_rrect(rr, &fill_paint(sk_color_alpha(color, alpha)));
        let border = if is_selected {
            stroke_paint(to_skia_color(palette.focus), 2.25)
        } else if is_hovered {
            stroke_paint(to_skia_color(palette.focus), 1.5)
        } else {
            stroke_paint(sk_color_alpha(color, 0.8), 1.0)
        };
        canvas.draw_rrect(rr, &border);
        if !data.label.is_empty() && cell.w >= 26.0 && cell.h >= 18.0 {
            let max_c = ((cell.w - 6.0) / 6.0).floor().max(1.0) as usize;
            let short = truncate_label(&data.label, max_c);
            let (tw, th) = target.measure_text(&short, cell_style);
            target.draw_text(&short, cell.x + (cell.w - tw) * 0.5, cell.y + (cell.h - th) * 0.5, cell_style);
        }
    }
    paint_axis_titles(spec, palette, plot, target);
}
