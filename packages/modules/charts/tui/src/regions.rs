//! Treemap and heatmap `tiny-skia` rasterizers and cell-label stampers for [`super::ChartsTuiSystem`].

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{ensure_min_contrast, rgba_to_color, scale_alpha, CellRect};
use nativeview_charts::axes::{truncate_label, PlotRect};
use nativeview_charts::geometry::{compute_heatmap_layout, compute_treemap_for_spec};
use nativeview_charts::{ChartPalette, ChartSelection, ChartSpec};
use tiny_skia::{FillRule, Pixmap, Transform};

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
    allow_inner_text: bool,
    cols: u16,
    rows: u16,
    pixmap: &mut Pixmap,
    labels: &mut Vec<ChartTextStamp>,
) {
    let layout = compute_treemap_for_spec(spec, plot);
    let surface_c = rgba_to_color(palette.surface);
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
        let is_selected = tile.group_idx <= u16::MAX as usize
            && tile.item_idx <= u16::MAX as usize
            && selected == Some(ChartSelection::new(tile.group_idx as u16, tile.item_idx as u16));
        let base_c = rgba_to_color(palette.color(tile.color_slot));
        let fill_c = scale_alpha(base_c, if is_selected { 0.55 } else { 0.30 });
        if let Some(path) = rounded_rect_path(tx, ty, tw, th, 2.0) {
            let fill = solid_paint(fill_c);
            pixmap.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
            if tile.hatched && tw >= 4.0 && th >= 4.0 {
                let hatch_c = scale_alpha(base_c, 0.55);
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
            let border = solid_paint(if is_selected {
                focus_c
            } else {
                scale_alpha(base_c, 0.85)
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
                let text_fg =
                    ensure_min_contrast(rgba_to_color(palette.text), rgba_to_color(palette.bg), 4.5);
                let short = truncate_label(&item.label, usize::from(cell_w.saturating_sub(1)));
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
    allow_inner_text: bool,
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
    let focus_c = rgba_to_color(palette.focus);
    let stroke_1 = line_stroke(1.0, false);
    let stroke_sel = line_stroke(2.25, false);

    if margins.left_label_cols >= 2 {
        let max_c = usize::from(margins.left_label_cols - 1);
        for (ri, lbl) in spec.y_labels.iter().take(layout.rows).enumerate() {
            let y = pr.y
                + (((ri as f32 + 0.5) / layout.rows as f32) * f32::from(pr.height)).floor() as u16;
            let short = truncate_label(lbl, max_c);
            let x = margins
                .left_label_cols
                .saturating_sub(short.chars().count() as u16 + 1);
            push_stamp(
                labels,
                x,
                y.min(pr.bottom().saturating_sub(1)),
                cols,
                rows,
                muted_fg,
                false,
                short,
            );
        }
    }
    if let Some(xy) = margins.bottom_x_row {
        for (ci, lbl) in spec.x_labels.iter().take(layout.cols).enumerate() {
            let short = truncate_label(lbl, 6);
            let w = short.chars().count() as u16;
            let cx = pr.x
                + (((ci as f32 + 0.5) / layout.cols as f32) * f32::from(pr.width)).floor() as u16;
            let tx = cx.saturating_sub(w / 2).max(pr.x).min(cols.saturating_sub(w));
            push_stamp(labels, tx, xy, cols, rows, muted_fg, false, short);
        }
    }

    let text_fg = ensure_min_contrast(rgba_to_color(palette.text), rgba_to_color(palette.bg), 4.5);
    for cell in &layout.cells {
        let is_selected = cell.row <= u16::MAX as usize
            && cell.col <= u16::MAX as usize
            && selected == Some(ChartSelection::new(cell.row as u16, cell.col as u16));
        let base_c = rgba_to_color(palette.color(cell.color_slot));
        let fill_c = scale_alpha(base_c, if is_selected { 0.65 } else { 0.40 });
        if let Some(path) = rounded_rect_path(cell.x, cell.y, cell.w, cell.h, 2.0) {
            let fill = solid_paint(fill_c);
            pixmap.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
            let border = solid_paint(if is_selected {
                focus_c
            } else {
                scale_alpha(base_c, 0.85)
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
                let short = truncate_label(&data.label, usize::from(cell_w));
                let cx = pr.x
                    + (((cell.x + cell.w * 0.5) / plot.w) * f32::from(pr.width)).floor() as u16;
                let cy = pr.y
                    + (((cell.y + cell.h * 0.5) / plot.h) * f32::from(pr.height)).floor() as u16;
                let tx = cx.saturating_sub((short.chars().count() as u16) / 2);
                push_stamp(labels, tx, cy, cols, rows, text_fg, true, short);
            }
        }
    }
}
