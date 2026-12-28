//! Cell-margin layout and `tiny-skia` plot rasterizer for [`super::ChartsTuiSystem`].

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    ensure_min_contrast, rgba_to_color, str_display_width, truncate_to_display_cols,
    unpremultiply_rgba_into, CellRect,
};
use nativeview_charts::axes::{AxisLayout, PlotRect};
use nativeview_charts::geometry::{compute_secondary_value_axis, compute_value_axis};
use nativeview_charts::{ChartColorSlot, ChartKind, ChartPalette, ChartSelection, ChartSpec};
use tiny_skia::{
    Color, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, StrokeDash,
    Transform,
};

use crate::cartesian::{rasterize_bars, rasterize_lines};
use crate::regions::{rasterize_heatmap, rasterize_pie, rasterize_treemap};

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
    pub hovered: Option<ChartSelection>,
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
    pub legend_row: Option<u16>,
    pub left_label_cols: u16,
    pub right_label_cols: u16,
    pub bottom_x_row: Option<u16>,
    pub bottom_title_row: Option<u16>,
}

struct VerticalMargins {
    top: u16,
    bottom: u16,
    legend_row: Option<u16>,
    bottom_x_row: Option<u16>,
    bottom_title_row: Option<u16>,
}

fn compute_vertical_margins(spec: &ChartSpec, cols: u16, rows: u16) -> VerticalMargins {
    if spec.kind == ChartKind::Sparkline || cols < 4 || rows < 2 {
        return VerticalMargins {
            top: 0,
            bottom: 0,
            legend_row: None,
            bottom_x_row: None,
            bottom_title_row: None,
        };
    }
    let mut top: u16 = 0;
    let mut legend_row = None;
    let has_pie_legend = spec.show_legend
        && matches!(spec.kind, ChartKind::Pie | ChartKind::Donut)
        && spec.series.first().is_some_and(|s| {
            s.points.iter().enumerate().any(|(i, p)| {
                !p.label.is_empty() || spec.x_labels.get(i).is_some_and(|l| !l.is_empty())
            })
        });
    let has_legend = (spec.show_legend
        && spec.kind.is_cartesian()
        && spec.series.iter().any(|s| !s.name.is_empty()))
        || has_pie_legend;
    if has_legend && rows >= 4 {
        legend_row = Some(top);
        top += 1;
    }

    let mut bottom: u16 = 0;
    let mut bottom_title_row = None;
    let mut bottom_x_row = None;
    let wants_x_axis = match spec.kind {
        ChartKind::Heatmap => !spec.x_labels.is_empty(),
        ChartKind::Treemap | ChartKind::Sparkline | ChartKind::Pie | ChartKind::Donut => false,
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
    VerticalMargins {
        top,
        bottom,
        legend_row,
        bottom_x_row,
        bottom_title_row,
    }
}

fn compute_cell_margins(
    spec: &ChartSpec,
    cols: u16,
    rows: u16,
    vert: VerticalMargins,
    axis: Option<&AxisLayout>,
    right_axis: Option<&AxisLayout>,
    mode_2027: bool,
) -> MarginLayout {
    if spec.kind == ChartKind::Sparkline || cols < 4 || rows < 2 {
        return MarginLayout {
            plot_rect: CellRect::new(0, 0, cols, rows),
            legend_row: None,
            left_label_cols: 0,
            right_label_cols: 0,
            bottom_x_row: None,
            bottom_title_row: None,
        };
    }

    let pad_l = u16::from(cols >= 16);
    let raw_left: u16 = match spec.kind {
        ChartKind::Treemap | ChartKind::Sparkline | ChartKind::Pie | ChartKind::Donut => 0,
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
                    + pad_l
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
                    + pad_l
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
                        + pad_l
                })
            } else {
                0
            }
        }
    };
    let max_left = cols.saturating_sub(4).min(cols / 3);
    let left_label_cols = raw_left.min(max_left);
    let raw_right: u16 = if spec.show_axes && spec.kind == ChartKind::Composed {
        right_axis.map_or(0, |a| {
            a.ticks
                .iter()
                .map(|t| str_display_width(&t.label, mode_2027).min(8))
                .max()
                .unwrap_or(0) as u16
                + 1
        })
    } else {
        0
    };
    let max_right = cols.saturating_sub(left_label_cols + 4).min(cols / 4);
    let right_label_cols = raw_right.min(max_right);
    let right_pad = if right_label_cols > 0 {
        right_label_cols
    } else {
        u16::from(cols >= 16 && spec.kind != ChartKind::Treemap)
    };

    let plot_w = cols.saturating_sub(left_label_cols + right_pad).max(1);
    let plot_h = rows.saturating_sub(vert.top + vert.bottom).max(1);
    MarginLayout {
        plot_rect: CellRect::new(left_label_cols, vert.top, plot_w, plot_h),
        legend_row: vert.legend_row,
        left_label_cols,
        right_label_cols,
        bottom_x_row: vert.bottom_x_row,
        bottom_title_row: vert.bottom_title_row,
    }
}

pub(crate) fn render_chart_surface(params: ChartRenderParams<'_>) -> Option<CachedChartSurface> {
    let ChartRenderParams {
        spec,
        palette,
        selected,
        hovered,
        cols,
        rows,
        rec_px_w,
        rec_px_h,
        allow_inner_text,
        mode_2027,
    } = params;

    let bg = rgba_to_color(palette.bg);
    let muted_fg = ensure_min_contrast(rgba_to_color(palette.text_muted), bg, 3.0);

    let vert = compute_vertical_margins(spec, cols, rows);
    let est_plot_h = rows.saturating_sub(vert.top + vert.bottom).max(1);

    let is_horizontal_bar =
        spec.horizontal && matches!(spec.kind, ChartKind::Bar | ChartKind::StackedBar);
    let needs_axis = spec.kind.is_cartesian() || spec.kind == ChartKind::Sparkline;
    let max_ticks = if is_horizontal_bar {
        usize::from((cols / 10).clamp(2, 6))
    } else {
        match est_plot_h {
            0..=3 => 2,
            4..=7 => 4,
            _ => 6,
        }
    };
    let axis_opt = needs_axis.then(|| compute_value_axis(spec, max_ticks));
    let right_axis_opt = (needs_axis && spec.has_secondary_y_axis())
        .then(|| compute_secondary_value_axis(spec, max_ticks));

    let margins = compute_cell_margins(
        spec,
        cols,
        rows,
        vert,
        axis_opt.as_ref(),
        right_axis_opt.as_ref(),
        mode_2027,
    );
    let plot_rect = margins.plot_rect;
    let mut labels = Vec::new();

    if let Some(ly) = margins.legend_row {
        let mut cx = plot_rect.x;
        let mut push_item = |name: &str, slot: ChartColorSlot| -> bool {
            if name.is_empty() {
                return true;
            }
            let swatch_fg = ensure_min_contrast(rgba_to_color(palette.color(slot)), bg, 3.0);
            if cx + 2 >= cols {
                return false;
            }
            push_stamp(&mut labels, cx, ly, cols, rows, swatch_fg, true, "■".to_owned());
            cx = cx.saturating_add(2);
            let avail = usize::from(cols.saturating_sub(cx));
            if avail == 0 {
                return false;
            }
            let truncated = truncate_to_display_cols(name, avail.min(16), mode_2027);
            let name_len = str_display_width(&truncated, mode_2027) as u16;
            push_stamp(&mut labels, cx, ly, cols, rows, muted_fg, false, truncated);
            cx = cx.saturating_add(name_len).saturating_add(2);
            true
        };
        if matches!(spec.kind, ChartKind::Pie | ChartKind::Donut) {
            if let Some(first) = spec.series.first() {
                for (i, pt) in first.points.iter().enumerate() {
                    let lbl = if !pt.label.is_empty() {
                        pt.label.as_str()
                    } else {
                        spec.x_labels.get(i).map(String::as_str).unwrap_or("")
                    };
                    let slot = pt.color_slot.unwrap_or_else(|| ChartColorSlot::series(i));
                    if !push_item(lbl, slot) {
                        break;
                    }
                }
            }
        } else {
            for s in &spec.series {
                if !push_item(&s.name, s.color_slot) {
                    break;
                }
            }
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

    // Center top/bottom Y-axis gridlines on the vertical midpoint of the first and last plot rows
    // so Y-axis labels align pixel-for-pixel with gridlines and top/bottom strokes never clip.
    // Horizontal bar charts map categories directly onto rows and use no vertical value padding.
    let pad_y = if spec.kind.is_cartesian() && !is_horizontal_bar && plot_rect.height >= 2 {
        let cell_px_h = (px_h as f32) / f32::from(plot_rect.height);
        (cell_px_h * 0.5).min((px_h as f32) * 0.25)
    } else {
        0.0
    };
    let plot = PlotRect::new(0.0, pad_y, px_w as f32, (px_h as f32 - 2.0 * pad_y).max(1.0));

    match spec.kind {
        ChartKind::Bar | ChartKind::StackedBar | ChartKind::Composed => {
            if let Some(axis) = axis_opt.as_ref() {
                rasterize_bars(
                    spec,
                    palette,
                    plot,
                    axis,
                    right_axis_opt.as_ref(),
                    &margins,
                    selected,
                    hovered,
                    cols,
                    rows,
                    muted_fg,
                    mode_2027,
                    &mut pixmap,
                    &mut labels,
                );
                if spec.kind == ChartKind::Composed {
                    rasterize_lines(
                        spec,
                        palette,
                        plot,
                        axis,
                        right_axis_opt.as_ref(),
                        &margins,
                        selected,
                        hovered,
                        cols,
                        rows,
                        px_w,
                        px_h,
                        muted_fg,
                        mode_2027,
                        &mut pixmap,
                        &mut labels,
                    );
                }
            }
        }
        ChartKind::Pie | ChartKind::Donut => {
            rasterize_pie(
                spec,
                palette,
                plot,
                plot_rect,
                selected,
                hovered,
                allow_inner_text,
                mode_2027,
                cols,
                rows,
                &mut pixmap,
                &mut labels,
            );
        }
        ChartKind::Line | ChartKind::Area | ChartKind::Sparkline => {
            if let Some(axis) = axis_opt.as_ref() {
                rasterize_lines(
                    spec,
                    palette,
                    plot,
                    axis,
                    right_axis_opt.as_ref(),
                    &margins,
                    selected,
                    hovered,
                    cols,
                    rows,
                    px_w,
                    px_h,
                    muted_fg,
                    mode_2027,
                    &mut pixmap,
                    &mut labels,
                );
            }
        }
        ChartKind::Treemap => {
            rasterize_treemap(
                spec,
                palette,
                plot,
                plot_rect,
                selected,
                hovered,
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
                hovered,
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

    let mut rgba = vec![0u8; pixmap.data().len()];
    unpremultiply_rgba_into(pixmap.data(), &mut rgba);

    Some(CachedChartSurface {
        plot_rect,
        px_w,
        px_h,
        rgba,
        labels,
    })
}
