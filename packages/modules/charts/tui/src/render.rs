//! Cell-margin layout and `tiny-skia` plot rasterizer for [`super::ChartsTuiSystem`].

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    ensure_min_contrast, rgba_to_color, apply_opacity, str_display_width, truncate_to_display_cols,
    CellRect,
};
use nativeview_charts::axes::{select_x_tick_indices, AxisLayout, PlotRect};
use nativeview_charts::geometry::{
    category_count, compute_bar_rects, compute_line_series, compute_value_axis, line_x_at,
};
use nativeview_charts::{AXIS_Y, ChartKind, ChartPalette, ChartSelection, ChartSpec};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke,
    StrokeDash, Transform,
};

use crate::regions::{rasterize_heatmap, rasterize_treemap};

/// Upper pixel edge cap for a single terminal chart raster surface.
pub(crate) const MAX_CHART_EDGE: u32 = 2048;

pub(crate) struct ChartTextStamp {
    pub x: u16,
    pub y: u16,
    pub color: ColorRgba,
    pub bold: bool,
    pub text: Box<str>,
}

pub(crate) struct CachedChartSurface {
    pub plot_rect: CellRect,
    pub px_w: u32,
    pub px_h: u32,
    pub rgba: Vec<u8>,
    pub labels: Vec<ChartTextStamp>,
}

impl CachedChartSurface {
    pub fn byte_cost(&self) -> usize {
        let label_bytes: usize = self
            .labels
            .iter()
            .map(|l| l.text.len() + std::mem::size_of::<ChartTextStamp>())
            .sum();
        self.rgba.len() + label_bytes + 64
    }
}

pub(crate) struct ChartRenderParams<'a> {
    pub spec: &'a ChartSpec,
    pub palette: &'a ChartPalette,
    pub selected: Option<ChartSelection>,
    pub title: &'a str,
    pub cols: u16,
    pub rows: u16,
    pub rec_px_w: u32,
    pub rec_px_h: u32,
    pub allow_inner_text: bool,
    pub mode_2027: bool,
}

#[inline]
fn ts_color(c: ColorRgba) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a)
}

#[inline]
pub(crate) fn solid_paint(c: ColorRgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(ts_color(c));
    p.anti_alias = true;
    p
}

#[inline]
pub(crate) fn line_stroke(width: f32, dashed: bool) -> Stroke {
    Stroke {
        width: width.max(0.75),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        dash: if dashed {
            StrokeDash::new(vec![(width * 3.0).max(3.0), (width * 2.0).max(2.0)], 0.0)
        } else {
            None
        },
        ..Stroke::default()
    }
}

pub(crate) fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = radius.clamp(0.0, (w * 0.5).min(h * 0.5));
    let mut pb = PathBuilder::new();
    if r <= 0.25 {
        pb.push_rect(Rect::from_xywh(x, y, w, h)?);
        return pb.finish();
    }
    let k = r * 0.552_284_8;
    let x1 = x + w;
    let y1 = y + h;
    pb.move_to(x + r, y);
    pb.line_to(x1 - r, y);
    pb.cubic_to(x1 - r + k, y, x1, y + r - k, x1, y + r);
    pb.line_to(x1, y1 - r);
    pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
    pb.line_to(x + r, y1);
    pb.cubic_to(x + r - k, y1, x, y1 - r + k, x, y1 - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

pub(crate) fn draw_segment(pixmap: &mut Pixmap, x0: f32, y0: f32, x1: f32, y1: f32, c: ColorRgba, stroke: &Stroke) {
    let mut pb = PathBuilder::new();
    pb.move_to(x0, y0);
    pb.line_to(x1, y1);
    if let Some(path) = pb.finish() {
        let paint = solid_paint(c);
        pixmap.stroke_path(&path, &paint, stroke, Transform::identity(), None);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn push_stamp(
    labels: &mut Vec<ChartTextStamp>,
    x: u16,
    y: u16,
    cols: u16,
    rows: u16,
    color: ColorRgba,
    bold: bool,
    text: String,
) {
    if text.is_empty() || x >= cols || y >= rows {
        return;
    }
    labels.push(ChartTextStamp {
        x,
        y,
        color,
        bold,
        text: text.into_boxed_str(),
    });
}

pub(crate) struct MarginLayout {
    pub plot_rect: CellRect,
    pub top_title_row: Option<u16>,
    pub legend_row: Option<u16>,
    pub left_label_cols: u16,
    pub bottom_x_row: Option<u16>,
    pub bottom_title_row: Option<u16>,
}

fn compute_cell_margins(
    spec: &ChartSpec,
    title: &str,
    cols: u16,
    rows: u16,
    axis: Option<&AxisLayout>,
    mode_2027: bool,
) -> MarginLayout {
    if spec.kind == ChartKind::Sparkline || cols < 4 || rows < 2 {
        return MarginLayout {
            plot_rect: CellRect::new(0, 0, cols, rows),
            top_title_row: None,
            legend_row: None,
            left_label_cols: 0,
            bottom_x_row: None,
            bottom_title_row: None,
        };
    }

    let mut top: u16 = 0;
    let mut top_title_row = None;
    let mut legend_row = None;

    if !title.is_empty() && rows >= 4 {
        top_title_row = Some(top);
        top += 1;
    }
    let has_legend = spec.show_legend
        && spec.kind.is_cartesian()
        && spec.series.iter().any(|s| !s.name.is_empty());
    if has_legend && rows.saturating_sub(top) >= 4 {
        legend_row = Some(top);
        top += 1;
    }

    let mut bottom: u16 = 0;
    let mut bottom_title_row = None;
    let mut bottom_x_row = None;

    let wants_x_axis = match spec.kind {
        ChartKind::Heatmap => !spec.x_labels.is_empty(),
        ChartKind::Treemap | ChartKind::Sparkline => false,
        _ => spec.show_axes,
    };
    if wants_x_axis && rows.saturating_sub(top + bottom) >= 3 {
        bottom += 1;
        bottom_x_row = Some(rows - bottom);
    }
    if !spec.x_title.is_empty() && wants_x_axis && rows.saturating_sub(top + bottom) >= 4 {
        bottom_title_row = Some(rows - 1);
        bottom_x_row = Some(rows - 2);
        bottom = 2;
    }

    let raw_left: u16 = match spec.kind {
        ChartKind::Treemap | ChartKind::Sparkline => 0,
        ChartKind::Heatmap => {
            if spec.y_labels.is_empty() {
                0
            } else {
                spec.y_labels
                    .iter()
                    .map(|l| str_display_width(l, mode_2027).min(8))
                    .max()
                    .unwrap_or(0) as u16
                    + 1
            }
        }
        ChartKind::Bar | ChartKind::StackedBar if spec.horizontal => {
            if spec.show_axes && !spec.x_labels.is_empty() {
                spec.x_labels
                    .iter()
                    .map(|l| str_display_width(l, mode_2027).min(10))
                    .max()
                    .unwrap_or(0) as u16
                    + 1
            } else {
                0
            }
        }
        _ => {
            if spec.show_axes {
                axis.map_or(0, |a| {
                    a.ticks
                        .iter()
                        .map(|t| str_display_width(&t.label, mode_2027).min(8))
                        .max()
                        .unwrap_or(0) as u16
                        + 1
                })
            } else {
                0
            }
        }
    };
    let max_left = cols.saturating_sub(4).min(cols / 3);
    let left_label_cols = raw_left.min(max_left);

    let plot_w = cols.saturating_sub(left_label_cols).max(1);
    let plot_h = rows.saturating_sub(top + bottom).max(1);
    MarginLayout {
        plot_rect: CellRect::new(left_label_cols, top, plot_w, plot_h),
        top_title_row,
        legend_row,
        left_label_cols,
        bottom_x_row,
        bottom_title_row,
    }
}

pub(crate) fn render_chart_surface(params: ChartRenderParams<'_>) -> Option<CachedChartSurface> {
    let ChartRenderParams {
        spec,
        palette,
        selected,
        title,
        cols,
        rows,
        rec_px_w,
        rec_px_h,
        allow_inner_text,
        mode_2027,
    } = params;

    let bg = rgba_to_color(palette.bg);
    let text_fg = ensure_min_contrast(rgba_to_color(palette.text), bg, 4.5);
    let muted_fg = ensure_min_contrast(rgba_to_color(palette.text_muted), bg, 3.0);

    let needs_axis = spec.kind.is_cartesian() || spec.kind == ChartKind::Sparkline;
    let axis_opt = needs_axis.then(|| {
        let max_ticks = usize::from((rows / 2).clamp(2, 6));
        compute_value_axis(spec, max_ticks)
    });

    let margins = compute_cell_margins(spec, title, cols, rows, axis_opt.as_ref(), mode_2027);
    let plot_rect = margins.plot_rect;
    let mut labels = Vec::new();

    if let Some(ty) = margins.top_title_row {
        let short = truncate_to_display_cols(title, usize::from(cols), mode_2027);
        push_stamp(&mut labels, 0, ty, cols, rows, text_fg, true, short);
    }

    if let Some(ly) = margins.legend_row {
        let mut cx = plot_rect.x;
        for s in &spec.series {
            if s.name.is_empty() {
                continue;
            }
            let swatch_fg = ensure_min_contrast(rgba_to_color(palette.color(s.color_slot)), bg, 3.0);
            if cx + 2 >= cols {
                break;
            }
            push_stamp(&mut labels, cx, ly, cols, rows, swatch_fg, true, "■".to_owned());
            cx = cx.saturating_add(2);
            let avail = usize::from(cols.saturating_sub(cx));
            if avail == 0 {
                break;
            }
            let name = truncate_to_display_cols(&s.name, avail.min(16), mode_2027);
            let name_len = str_display_width(&name, mode_2027) as u16;
            push_stamp(&mut labels, cx, ly, cols, rows, muted_fg, false, name);
            cx = cx.saturating_add(name_len).saturating_add(2);
        }
    }

    if let Some(xty) = margins.bottom_title_row {
        let short = truncate_to_display_cols(&spec.x_title, usize::from(plot_rect.width), mode_2027);
        let short_w = str_display_width(&short, mode_2027) as u16;
        let pad = plot_rect.width.saturating_sub(short_w) / 2;
        push_stamp(&mut labels, plot_rect.x + pad, xty, cols, rows, muted_fg, false, short);
    }

    // Scale full-content aspect-preserving pixel dimensions proportionally into `plot_rect`
    // without asymmetric clamping so line strokes, dots, and hatches keep physical isotropy.
    let scale_x = f64::from(rec_px_w.max(1)) / f64::from(cols.max(1));
    let scale_y = f64::from(rec_px_h.max(1)) / f64::from(rows.max(1));
    let px_w = ((f64::from(plot_rect.width) * scale_x).round() as u32).clamp(1, MAX_CHART_EDGE);
    let px_h = ((f64::from(plot_rect.height) * scale_y).round() as u32).clamp(1, MAX_CHART_EDGE);

    let mut pixmap = Pixmap::new(px_w, px_h)?;
    pixmap.fill(ts_color(bg));

    let plot = PlotRect::new(0.0, 0.0, px_w as f32, px_h as f32);

    match spec.kind {
        ChartKind::Bar | ChartKind::StackedBar => {
            if let Some(axis) = axis_opt.as_ref() {
                rasterize_cartesian_grid(spec, palette, plot, axis, true, &mut pixmap);
                stamp_cartesian_labels(
                    spec,
                    axis,
                    true,
                    &margins,
                    cols,
                    rows,
                    muted_fg,
                    mode_2027,
                    &mut labels,
                );
                let bars = compute_bar_rects(spec, plot, axis);
                for b in &bars {
                    if b.w <= 0.0 || b.h <= 0.0 {
                        continue;
                    }
                    let rx = b.w.min(b.h).min(2.5);
                    if let Some(path) = rounded_rect_path(b.x, b.y, b.w, b.h, rx) {
                        let paint = solid_paint(rgba_to_color(palette.color(b.color_slot)));
                        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
                    }
                }
                rasterize_reference_lines(spec, palette, plot, axis, &mut pixmap);
            }
        }
        ChartKind::Line | ChartKind::Area | ChartKind::Sparkline => {
            if let Some(axis) = axis_opt.as_ref() {
                if spec.kind != ChartKind::Sparkline {
                    rasterize_cartesian_grid(spec, palette, plot, axis, false, &mut pixmap);
                    stamp_cartesian_labels(
                        spec,
                        axis,
                        false,
                        &margins,
                        cols,
                        rows,
                        muted_fg,
                        mode_2027,
                        &mut labels,
                    );
                }
                let polylines = compute_line_series(spec, plot, axis);
                let base_w = ((px_w.min(px_h) as f32) * 0.02).clamp(1.25, 3.0);
                for (s, pts) in spec.series.iter().zip(&polylines) {
                    if pts.is_empty() {
                        continue;
                    }
                    let color = rgba_to_color(palette.color(s.color_slot));
                    let fill_area = spec.kind == ChartKind::Area || s.area_fill;
                    if fill_area && pts.len() >= 2 {
                        let mut pb = PathBuilder::new();
                        pb.move_to(pts[0].0, plot.bottom());
                        for &(x, y) in pts {
                            pb.line_to(x, y);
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
                        for &(x, y) in &pts[1..] {
                            pb.line_to(x, y);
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
                }
                if spec.kind != ChartKind::Sparkline {
                    rasterize_reference_lines(spec, palette, plot, axis, &mut pixmap);
                }
            }
        }
        ChartKind::Treemap => {
            rasterize_treemap(
                spec,
                palette,
                plot,
                plot_rect,
                selected,
                allow_inner_text,
                mode_2027,
                cols,
                rows,
                &mut pixmap,
                &mut labels,
            );
        }
        ChartKind::Heatmap => {
            rasterize_heatmap(
                spec,
                palette,
                plot,
                &margins,
                selected,
                allow_inner_text,
                mode_2027,
                cols,
                rows,
                muted_fg,
                &mut pixmap,
                &mut labels,
            );
        }
    }

    let rgba: Vec<u8> = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();

    Some(CachedChartSurface {
        plot_rect,
        px_w,
        px_h,
        rgba,
        labels,
    })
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
                let x = (plot.x + tick.position * plot.w).clamp(0.5, (plot.w - 0.5).max(0.5));
                draw_segment(pixmap, x, plot.y, x, plot.bottom(), grid_c, &thin);
            }
        }
        if spec.show_axes {
            draw_segment(pixmap, 0.5, plot.y, 0.5, plot.bottom(), axis_c, &thin);
        }
    } else {
        if spec.show_grid {
            for tick in &axis.ticks {
                let y = (plot.bottom() - tick.position * plot.h).clamp(0.5, (plot.h - 0.5).max(0.5));
                draw_segment(pixmap, plot.x, y, plot.right(), y, grid_c, &thin);
            }
        }
        if spec.show_axes {
            let by = (plot.bottom() - 0.5).max(0.5);
            draw_segment(pixmap, plot.x, by, plot.right(), by, axis_c, &thin);
        }
    }
}

fn rasterize_reference_lines(
    spec: &ChartSpec,
    palette: &ChartPalette,
    plot: PlotRect,
    axis: &AxisLayout,
    pixmap: &mut Pixmap,
) {
    for r in &spec.reference_lines {
        if r.axis != AXIS_Y || !r.value.is_finite() {
            continue;
        }
        let color = rgba_to_color(palette.color(r.color_slot));
        let stroke = line_stroke(1.5, r.dashed);
        if spec.horizontal && matches!(spec.kind, ChartKind::Bar | ChartKind::StackedBar) {
            let x = (plot.x + axis.map(r.value) * plot.w).clamp(0.5, (plot.w - 0.5).max(0.5));
            draw_segment(pixmap, x, plot.y, x, plot.bottom(), color, &stroke);
        } else {
            let y = (plot.bottom() - axis.map(r.value) * plot.h).clamp(0.5, (plot.h - 0.5).max(0.5));
            draw_segment(pixmap, plot.x, y, plot.right(), y, color, &stroke);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stamp_cartesian_labels(
    spec: &ChartSpec,
    axis: &AxisLayout,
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
                let row_off = (((ci as f32 + 0.5) / cats as f32) * f32::from(pr.height)).floor() as u16;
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
                let cx = pr.x + (tick.position * f32::from(pr.width.saturating_sub(1))).round() as u16;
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
