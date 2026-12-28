//! Skia painting of context-menu panels: rows, compact icon bars and grids, leading check/icon
//! cells, and pre-fitted ellipsis-clipped labels (zero heap allocations during steady-state paint).

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{PluginCanvas, PluginTextStyle, to_skia_color};
use nativeview_context_menu::icons::{CHECK, CHEVRON_BACK, CHEVRON_FORWARD, MIXED, menu_icon};
use nativeview_context_menu::policy::{
    menu_bg_color, menu_border_color, menu_destructive_color, menu_disabled_alpha,
    menu_hover_bg_color, menu_separator_color, menu_subtitle_color, menu_text_color,
};
use nativeview_context_menu::{MenuElementSize, MenuItemState, MenuRowKind};
use nativeview_store::Rgba;
use nativeview_svg::SvgPicture;
use nativeview_svg_skia::SvgCache;
use skia_safe::{BlurStyle, Canvas, ClipOp, MaskFilter, Paint, PaintStyle, RRect, Rect};

use crate::layout::{LeadingCells, PanelMetrics, SkiaMenuRow};

const fn text_style(font_size: f32, font_weight: u16, color: Rgba) -> PluginTextStyle {
    PluginTextStyle { font_size, font_weight, color, monospace: false }
}

/// Draws `picture` into the `size` square at `(x, y)`, flipped horizontally when `mirror`.
fn draw_picture(canvas: &Canvas, picture: &SvgPicture, x: f32, y: f32, size: f32, tint: Rgba, mirror: bool) {
    let Some(view) = picture.as_view() else {
        return;
    };
    let Some((scale, dx, dy)) = picture.view_box_transform(0.0, 0.0, size, size) else {
        return;
    };
    let Some(recorded) = SvgCache::global().get_or_record(view, Some(ColorRgba::from(tint))) else {
        return;
    };
    canvas.save();
    canvas.translate((if mirror { x + size } else { x }, y));
    canvas.scale((if mirror { -1.0 } else { 1.0 }, 1.0));
    canvas.translate((dx, dy));
    canvas.scale((scale, scale));
    canvas.draw_picture(&recorded, None, None);
    canvas.restore();
}

/// Draws the two-layer menu shadow outside `rrect`.
pub(crate) fn draw_shadow(canvas: &Canvas, rrect: RRect, is_dark: bool) {
    canvas.save();
    canvas.clip_rrect(rrect, ClipOp::Difference, true);
    for (dy, sigma, spread, alpha) in [
        (1.0, 1.0, 0.0, if is_dark { 77 } else { 15 }),
        (12.0, 16.0, -6.0, if is_dark { 153 } else { 46 }),
    ] {
        let mut paint = Paint::default();
        paint
            .set_anti_alias(true)
            .set_color(to_skia_color(Rgba::new(0, 0, 0, alpha)))
            .set_mask_filter(MaskFilter::blur(BlurStyle::Normal, sigma, None));
        canvas.draw_rrect(rrect.with_offset((0.0, dy)).with_outset((spread, spread)), &paint);
    }
    canvas.restore();
}

/// Horizontal placement inside a panel that lays out in reading direction.
#[derive(Clone, Copy)]
struct Line {
    left: f32,
    width: f32,
    is_rtl: bool,
}

impl Line {
    /// Left coordinate of an item `width` wide, `inset` from the leading edge.
    fn leading(self, inset: f32, width: f32) -> f32 {
        if self.is_rtl { self.left + self.width - inset - width } else { self.left + inset }
    }

    /// Left coordinate of an item `width` wide, `inset` from the trailing edge.
    fn trailing(self, inset: f32, width: f32) -> f32 {
        Self { is_rtl: !self.is_rtl, ..self }.leading(inset, width)
    }

    /// Clip rectangle spanning from `leading_inset` to `trailing_inset`.
    fn text_clip(self, leading_inset: f32, trailing_inset: f32, y: f32, h: f32) -> Rect {
        let avail = (self.width - leading_inset - trailing_inset).max(0.0);
        let x = self.leading(leading_inset, avail);
        Rect::from_xywh(x, y, avail, h)
    }
}

/// Paints a single context menu panel (root or cascading submenu) onto `target`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_panel(
    ox: f32,
    oy: f32,
    width: f32,
    height: f32,
    rows: &[SkiaMenuRow],
    active_row: Option<usize>,
    metrics: PanelMetrics,
    target: &PluginCanvas<'_>,
) {
    let is_dark = target.is_dark_color_scheme();
    let text = menu_text_color(is_dark);
    let muted = menu_subtitle_color(is_dark);
    let highlight = menu_hover_bg_color(is_dark);
    let danger = menu_destructive_color(is_dark);
    let radius = metrics.corner_radius();
    let item_radius = metrics.item_radius();
    let pad = metrics.padding_y();
    let inset = metrics.padding_x();
    let label_size = metrics.label_font_size();
    let small_size = metrics.small_font_size();
    let glyph = metrics.leading_cell();
    let gap = metrics.leading_gap();
    let is_rtl = metrics.is_rtl;
    let line = Line { left: ox, width, is_rtl };
    let cells = LeadingCells::of(rows);

    let canvas = target.canvas();
    let mut paint = Paint::default();
    paint.set_anti_alias(true);

    let rrect = RRect::new_rect_xy(Rect::from_xywh(ox, oy, width, height), radius, radius);
    draw_shadow(canvas, rrect, is_dark);
    paint.set_style(PaintStyle::Fill).set_color(to_skia_color(menu_bg_color(is_dark)));
    canvas.draw_rrect(rrect, &paint);
    paint
        .set_style(PaintStyle::Stroke)
        .set_stroke_width(1.0)
        .set_color(to_skia_color(menu_border_color(is_dark)));
    canvas.draw_rrect(rrect.with_inset((0.5, 0.5)), &paint);

    let draw_label = |label: &str, size: (f32, f32), y: f32, h: f32, lead_inset: f32, trail_inset: f32, style: PluginTextStyle| {
        let clip = line.text_clip(lead_inset, trail_inset, y, h);
        if clip.width() <= 0.5 {
            return;
        }
        canvas.save();
        canvas.clip_rect(clip, ClipOp::Intersect, true);
        target.draw_text(label, line.leading(lead_inset, size.0), y + (h - size.1) * 0.5, style);
        canvas.restore();
    };

    for (idx, row) in rows.iter().enumerate() {
        let ry = oy + row.y;
        let compact = row.kind.is_compact();
        let checked = compact && matches!(row.kind, MenuRowKind::Action { state: MenuItemState::On, .. });
        let cell = if compact {
            Rect::from_xywh(ox + row.x, ry, row.width, row.height)
        } else {
            Rect::from_xywh(ox + pad, ry, (width - pad * 2.0).max(0.0), row.height)
        };
        if (active_row == Some(idx) && row.kind.is_interactive()) || checked {
            paint.set_style(PaintStyle::Fill).set_color(to_skia_color(highlight));
            canvas.draw_rrect(RRect::new_rect_xy(cell, item_radius, item_radius), &paint);
        }

        match &row.kind {
            MenuRowKind::Header(title) => {
                let text_str = row.fitted_title.as_deref().unwrap_or(title.as_str());
                draw_label(text_str, row.fitted_title_size, ry, row.height, inset, inset, text_style(small_size, 500, muted));
            }
            MenuRowKind::Back { title } => {
                let y = ry + (row.height - glyph) * 0.5;
                draw_picture(canvas, &CHEVRON_BACK, line.leading(inset, glyph), y, glyph, muted, is_rtl);
                let text_str = row.fitted_title.as_deref().unwrap_or(title.as_str());
                draw_label(text_str, row.fitted_title_size, ry, row.height, inset + glyph + gap, inset, text_style(label_size, 500, text));
            }
            MenuRowKind::Separator => {
                paint
                    .set_style(PaintStyle::Fill)
                    .set_color(to_skia_color(menu_separator_color(is_dark)));
                let y = (ry + row.height * 0.5).floor();
                canvas.draw_rect(Rect::from_xywh(ox + inset, y, (width - inset * 2.0).max(0.0), 1.0), &paint);
            }
            MenuRowKind::Action { title, icon, icon_color, attributes, element_size, .. } if compact => {
                let fg = if attributes.is_destructive() { danger } else { text };
                let fg = if attributes.is_disabled() { fg.scale_alpha(menu_disabled_alpha()) } else { fg };
                let picture = icon.as_deref().and_then(menu_icon);
                let icon_only = picture.is_some() && *element_size == MenuElementSize::Small;
                let style = text_style(label_size, 400, fg);
                let fitted = row.fitted_title.as_deref().unwrap_or(title.as_str());
                let (label_w, label_h) = if icon_only { (0.0, 0.0) } else { row.fitted_title_size };
                let icon_gap = if picture.is_some() && !icon_only { metrics.compact_grid_gap() } else { 0.0 };
                let icon_h = if picture.is_some() { glyph } else { 0.0 };
                let mut y = cell.top + (cell.height() - icon_h - icon_gap - label_h) * 0.5;
                if let Some(picture) = &picture {
                    let tint = icon_color.map_or(fg, Rgba);
                    draw_picture(canvas, picture, cell.center_x() - glyph * 0.5, y, glyph, tint, false);
                    y += glyph + icon_gap;
                }
                if !icon_only {
                    canvas.save();
                    canvas.clip_rect(cell, ClipOp::Intersect, true);
                    target.draw_text(fitted, cell.center_x() - label_w * 0.5, y, style);
                    canvas.restore();
                }
            }
            MenuRowKind::Action { title, subtitle, icon, icon_color, attributes, state, .. } => {
                let dim = |c: Rgba| if attributes.is_disabled() { c.scale_alpha(menu_disabled_alpha()) } else { c };
                let (fg, icon_fg) = if attributes.is_destructive() { (danger, danger) } else { (text, muted) };
                let mark = match state {
                    MenuItemState::On => Some(&CHECK),
                    MenuItemState::Mixed => Some(&MIXED),
                    MenuItemState::Off => None,
                };
                let y = ry + (row.height - glyph) * 0.5;
                if let Some(mark) = mark {
                    draw_picture(canvas, mark, line.leading(inset, glyph), y, glyph, dim(fg), false);
                }
                if let Some(picture) = icon.as_deref().and_then(menu_icon) {
                    let x = line.leading(inset + cells.icon_inset(metrics), glyph);
                    draw_picture(canvas, &picture, x, y, glyph, dim(icon_color.map_or(icon_fg, Rgba)), false);
                }
                let label_inset = inset + cells.width(metrics);
                let style = text_style(label_size, 400, dim(fg));
                let title_str = row.fitted_title.as_deref().unwrap_or(title.as_str());
                if let Some(sub) = subtitle {
                    let sub_str = row.fitted_subtitle.as_deref().unwrap_or(sub.as_str());
                    let half = row.height * 0.5;
                    draw_label(title_str, row.fitted_title_size, ry + pad, half - pad, label_inset, inset, style);
                    draw_label(sub_str, row.fitted_subtitle_size, ry + half, half - pad, label_inset, inset, text_style(small_size, 400, dim(muted)));
                } else {
                    draw_label(title_str, row.fitted_title_size, ry, row.height, label_inset, inset, style);
                }
            }
            MenuRowKind::Submenu { title, icon, icon_color, destructive, .. } => {
                let (fg, icon_fg) = if *destructive { (danger, danger) } else { (text, muted) };
                let y = ry + (row.height - glyph) * 0.5;
                if let Some(picture) = icon.as_deref().and_then(menu_icon) {
                    let x = line.leading(inset + cells.icon_inset(metrics), glyph);
                    draw_picture(canvas, &picture, x, y, glyph, icon_color.map_or(icon_fg, Rgba), false);
                }
                let chevron_inset = (inset - 4.0).max(pad);
                let trail_inset = chevron_inset + glyph + gap;
                let title_str = row.fitted_title.as_deref().unwrap_or(title.as_str());
                draw_label(title_str, row.fitted_title_size, ry, row.height, inset + cells.width(metrics), trail_inset, text_style(label_size, 400, fg));
                draw_picture(canvas, &CHEVRON_FORWARD, line.trailing(chevron_inset, glyph), y, glyph, muted, is_rtl);
            }
            MenuRowKind::Deferred { .. } => {
                draw_label("\u{2026}", row.fitted_title_size, ry, row.height, inset + cells.width(metrics), inset, text_style(label_size, 400, muted));
            }
        }
    }
}
