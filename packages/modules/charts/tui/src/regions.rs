//! Treemap and heatmap `tiny-skia` rasterizers and cell-label stampers for [`super::ChartsTuiSystem`].

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    blend_over, ensure_min_contrast, rgba_to_color, apply_opacity, str_display_width,
    truncate_to_display_cols, CellRect,
};
use nativeview_charts::axes::{select_x_tick_indices, PlotRect};
use nativeview_charts::geometry::{
    PieSliceArc, compute_heatmap_layout, compute_pie_layout, compute_treemap_for_spec,
};
use nativeview_charts::{ChartPalette, ChartSelection, ChartSpec};
use tiny_skia::{FillRule, PathBuilder, Pixmap, Transform};

use crate::render::{
    draw_segment, line_stroke, push_stamp, rounded_rect_path, solid_paint, ChartTextStamp,
    MarginLayout,
};

#[allow(clippy::too_many_arguments)]
pub(crate) fn rasterize_treemap(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    plot_rect: CellRect,
    selected: Option<ChartSelection>,
    hovered: Option<ChartSelection>,
    allow_inner_text: bool,
    mode_2027: bool,
    cols: u16,
    rows: u16,
    pixmap: &mut Pixmap,
    labels: &mut Vec<ChartTextStamp>,
) {
    let layout = compute_treemap_for_spec(spec, plot);
    let bg = rgba_to_color(palette.bg);
    let surface_c = rgba_to_color(palette.surface);
    let group_bg = blend_over(surface_c, bg);
    let grid_c = rgba_to_color(palette.grid);
    let focus_c = rgba_to_color(palette.focus);
    let stroke_1 = line_stroke(1.0, false);
    let stroke_sel = line_stroke(2.25, false);

    for g in &layout.groups {
        let (gx, gy, gw, gh) = g.rect.to_pixels(plot.x, plot.y, plot.w, plot.h);
        if let Some(path) = rounded_rect_path(gx, gy, gw, gh, 3.0) {
            let fill = solid_paint(surface_c);
            let border = solid_paint(grid_c);
            pixmap.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
            pixmap.stroke_path(&path, &border, &stroke_1, Transform::identity(), None);
        }
    }

    for tile in &layout.tiles {
        let (tx, ty, tw, th) = tile.rect.to_pixels(plot.x, plot.y, plot.w, plot.h);
        if tw < 1.0 || th < 1.0 {
            continue;
        }
        let cur = (tile.group_idx <= u16::MAX as usize && tile.item_idx <= u16::MAX as usize)
            .then(|| ChartSelection::new(tile.group_idx as u16, tile.item_idx as u16));
        let is_selected = cur.is_some() && cur == selected;
        let is_hovered = cur.is_some() && cur == hovered;
        let base_c = rgba_to_color(palette.color(tile.color_slot));
        let fill_c = apply_opacity(base_c, if is_selected { 0.55 } else if is_hovered { 0.44 } else { 0.30 });
        if let Some(path) = rounded_rect_path(tx, ty, tw, th, 2.0) {
            let fill = solid_paint(fill_c);
            pixmap.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
            if tile.hatched && tw >= 4.0 && th >= 4.0 {
                let hatch_c = apply_opacity(base_c, 0.55);
                let step = (tw.min(th) * 0.25).clamp(4.0, 12.0);
                let mut offset = -th;
                while offset < tw + th {
                    let x0 = (tx + offset).clamp(tx, tx + tw);
                    let y0 = (ty + th - (x0 - (tx + offset))).clamp(ty, ty + th);
                    let x1 = (tx + offset + th).clamp(tx, tx + tw);
                    let y1 = (ty + th - (x1 - (tx + offset))).clamp(ty, ty + th);
                    draw_segment(pixmap, x0, y0, x1, y1, hatch_c, &stroke_1);
                    offset += step;
                }
            }
            let border = solid_paint(if is_selected || is_hovered {
                focus_c
            } else {
                apply_opacity(base_c, 0.85)
            });
            pixmap.stroke_path(
                &path,
                &border,
                if is_selected { &stroke_sel } else { &stroke_1 },
                Transform::identity(),
                None,
            );
        }

        if allow_inner_text
            && let Some(item) = spec
                .treemap_groups
                .get(tile.group_idx)
                .and_then(|g| g.items.get(tile.item_idx))
        {
            let cell_x =
                plot_rect.x + ((tx / plot.w) * f32::from(plot_rect.width)).round() as u16;
            let cell_y =
                plot_rect.y + ((ty / plot.h) * f32::from(plot_rect.height)).round() as u16;
            let cell_w = ((tw / plot.w) * f32::from(plot_rect.width)).floor() as u16;
            let cell_h = ((th / plot.h) * f32::from(plot_rect.height)).floor() as u16;
            if cell_w >= 4 && cell_h >= 1 && !item.label.is_empty() {
                let tile_bg = blend_over(fill_c, group_bg);
                let text_fg = ensure_min_contrast(rgba_to_color(palette.text), tile_bg, 4.5);
                let short = truncate_to_display_cols(
                    &item.label,
                    usize::from(cell_w.saturating_sub(1)),
                    mode_2027,
                );
                push_stamp(labels, cell_x, cell_y, cols, rows, text_fg, true, short);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn rasterize_heatmap(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    margins: &MarginLayout,
    selected: Option<ChartSelection>,
    hovered: Option<ChartSelection>,
    allow_inner_text: bool,
    mode_2027: bool,
    cols: u16,
    rows: u16,
    muted_fg: ColorRgba,
    pixmap: &mut Pixmap,
    labels: &mut Vec<ChartTextStamp>,
) {
    let layout = compute_heatmap_layout(spec, plot);
    if layout.rows == 0 || layout.cols == 0 {
        return;
    }
    let pr = margins.plot_rect;
    let bg = rgba_to_color(palette.bg);
    let focus_c = rgba_to_color(palette.focus);
    let stroke_1 = line_stroke(1.0, false);
    let stroke_sel = line_stroke(2.25, false);

    if margins.left_label_cols >= 2 {
        let max_c = usize::from(margins.left_label_cols - 1);
        let mut last_y: Option<u16> = None;
        for (ri, lbl) in spec.y_labels.iter().take(layout.rows).enumerate() {
            let raw_y = pr.y
                + (((ri as f32 + 0.5) / layout.rows as f32) * f32::from(pr.height)).floor() as u16;
            let y = raw_y.min(pr.bottom().saturating_sub(1));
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
        let max_lbl_cols = usize::from(pr.width).min(6);
        let idxs = select_x_tick_indices(layout.cols, f32::from(pr.width), 5.0);
        let mut last_end: u16 = 0;
        for ci in idxs {
            let Some(lbl) = spec.x_labels.get(ci).filter(|s| !s.is_empty()) else {
                continue;
            };
            let short = truncate_to_display_cols(lbl, max_lbl_cols, mode_2027);
            let w = str_display_width(&short, mode_2027) as u16;
            let cx = pr.x
                + (((ci as f32 + 0.5) / layout.cols as f32) * f32::from(pr.width)).floor() as u16;
            let max_x = cols.saturating_sub(w).max(pr.x);
            let tx = cx.saturating_sub(w / 2).clamp(pr.x, max_x);
            if tx >= last_end {
                push_stamp(labels, tx, xy, cols, rows, muted_fg, false, short);
                last_end = tx.saturating_add(w).saturating_add(1);
            }
        }
    }

    for cell in &layout.cells {
        let cur = (cell.row <= u16::MAX as usize && cell.col <= u16::MAX as usize)
            .then(|| ChartSelection::new(cell.row as u16, cell.col as u16));
        let is_selected = cur.is_some() && cur == selected;
        let is_hovered = cur.is_some() && cur == hovered;
        let base_c = rgba_to_color(palette.color(cell.color_slot));
        let fill_c = apply_opacity(base_c, if is_selected { 0.65 } else if is_hovered { 0.52 } else { 0.40 });
        if let Some(path) = rounded_rect_path(cell.x, cell.y, cell.w, cell.h, 2.0) {
            let fill = solid_paint(fill_c);
            pixmap.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
            let border = solid_paint(if is_selected || is_hovered {
                focus_c
            } else {
                apply_opacity(base_c, 0.85)
            });
            pixmap.stroke_path(
                &path,
                &border,
                if is_selected { &stroke_sel } else { &stroke_1 },
                Transform::identity(),
                None,
            );
        }
        if allow_inner_text
            && let Some(data) = spec.heatmap_cells.get(cell.cell_idx)
            && !data.label.is_empty()
        {
            let cell_w = ((cell.w / plot.w) * f32::from(pr.width)).floor() as u16;
            let cell_h = ((cell.h / plot.h) * f32::from(pr.height)).floor() as u16;
            if cell_w >= 3 && cell_h >= 1 {
                let cell_bg = blend_over(fill_c, bg);
                let cell_text_fg =
                    ensure_min_contrast(rgba_to_color(palette.text), cell_bg, 4.5);
                let short = truncate_to_display_cols(&data.label, usize::from(cell_w), mode_2027);
                let w = str_display_width(&short, mode_2027) as u16;
                let cx = pr.x
                    + (((cell.x + cell.w * 0.5) / plot.w) * f32::from(pr.width)).floor() as u16;
                let cy = pr.y
                    + (((cell.y + cell.h * 0.5) / plot.h) * f32::from(pr.height)).floor() as u16;
                let tx = cx.saturating_sub(w / 2);
                push_stamp(labels, tx, cy, cols, rows, cell_text_fg, true, short);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn rasterize_pie(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    plot_rect: CellRect,
    selected: Option<ChartSelection>,
    hovered: Option<ChartSelection>,
    allow_inner_text: bool,
    mode_2027: bool,
    cols: u16,
    rows: u16,
    pixmap: &mut Pixmap,
    labels: &mut Vec<ChartTextStamp>,
) {
    let layout = compute_pie_layout(spec, plot);
    if layout.slices.is_empty() {
        return;
    }
    let bg = rgba_to_color(palette.bg);
    let focus_c = rgba_to_color(palette.focus);
    let stroke_sel = line_stroke(2.0, false);
    let stroke_hov = line_stroke(1.4, false);
    for slice in &layout.slices {
        let cur = (slice.slice_idx <= u16::MAX as usize)
            .then(|| ChartSelection::new(0, slice.slice_idx as u16));
        let is_selected = cur.is_some() && cur == selected;
        let is_hovered = cur.is_some() && cur == hovered;
        let steps = (((slice.end_angle - slice.start_angle).abs() / 0.12).ceil() as usize).clamp(4, 64);
        let full_donut = layout.slices.len() == 1
            && layout.inner_radius > 0.5
            && (slice.end_angle - slice.start_angle).abs() >= core::f32::consts::TAU - 1e-3;
        let mut pb = PathBuilder::new();
        let (ox0, oy0) = PieSliceArc::polar_point(layout.cx, layout.cy, layout.outer_radius, slice.start_angle);
        if full_donut {
            pb.push_circle(layout.cx, layout.cy, layout.outer_radius);
            pb.push_circle(layout.cx, layout.cy, layout.inner_radius);
        } else if layout.inner_radius > 0.5 {
            pb.move_to(ox0, oy0);
            for k in 1..=steps {
                let a = slice.start_angle + (slice.end_angle - slice.start_angle) * (k as f32 / steps as f32);
                let (x, y) = PieSliceArc::polar_point(layout.cx, layout.cy, layout.outer_radius, a);
                pb.line_to(x, y);
            }
            for k in (0..=steps).rev() {
                let a = slice.start_angle + (slice.end_angle - slice.start_angle) * (k as f32 / steps as f32);
                let (x, y) = PieSliceArc::polar_point(layout.cx, layout.cy, layout.inner_radius, a);
                pb.line_to(x, y);
            }
            pb.close();
        } else {
            pb.move_to(layout.cx, layout.cy);
            pb.line_to(ox0, oy0);
            for k in 1..=steps {
                let a = slice.start_angle + (slice.end_angle - slice.start_angle) * (k as f32 / steps as f32);
                let (x, y) = PieSliceArc::polar_point(layout.cx, layout.cy, layout.outer_radius, a);
                pb.line_to(x, y);
            }
            pb.close();
        }
        if let Some(path) = pb.finish() {
            let paint = solid_paint(rgba_to_color(palette.color(slice.color_slot)));
            let fill_rule = if full_donut { FillRule::EvenOdd } else { FillRule::Winding };
            pixmap.fill_path(&path, &paint, fill_rule, Transform::identity(), None);
            if is_selected || is_hovered {
                let border = solid_paint(focus_c);
                pixmap.stroke_path(
                    &path,
                    &border,
                    if is_selected { &stroke_sel } else { &stroke_hov },
                    Transform::identity(),
                    None,
                );
            }
        }
    }
    if allow_inner_text && !spec.center_metric.is_empty() && layout.inner_radius > 4.0 {
        let fg = ensure_min_contrast(rgba_to_color(palette.text), bg, 4.5);
        let short = truncate_to_display_cols(&spec.center_metric, usize::from(plot_rect.width / 2).max(4), mode_2027);
        let w = str_display_width(&short, mode_2027) as u16;
        let cx = plot_rect.x + plot_rect.width / 2;
        let cy = plot_rect.y + plot_rect.height / 2;
        push_stamp(labels, cx.saturating_sub(w / 2), cy, cols, rows, fg, true, short);
    }
}
