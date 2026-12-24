//! Skia painting of context-menu panels: rows, compact icon bars and grids, and the leading check
//! and icon cells every row of a panel shares.

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{PluginCanvas, PluginTextStyle, to_skia_color};
use nativeview_context_menu::icons::{CHECK, CHEVRON_BACK, CHEVRON_FORWARD, MIXED, menu_icon};
use nativeview_context_menu::policy::{
    menu_bg_color, menu_border_color, menu_corner_radius, menu_destructive_color,
    menu_disabled_alpha, menu_hover_bg_color, menu_item_radius, menu_padding_x, menu_padding_y,
    menu_separator_color, menu_subtitle_color, menu_text_color,
};
use nativeview_context_menu::{MenuElementSize, MenuItemState, MenuRowKind};
use nativeview_store::Rgba;
use nativeview_svg::SvgPicture;
use nativeview_svg_skia::SvgCache;
use skia_safe::{Canvas, ClipOp, MaskFilter, BlurStyle, Paint, PaintStyle, RRect, Rect};

use crate::layout::{LABEL_FONT_SIZE, LEADING_CELL, LEADING_GAP, LeadingCells, SMALL_FONT_SIZE, SkiaMenuRow};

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
fn draw_shadow(canvas: &Canvas, rrect: RRect, is_dark: bool) {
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
    is_rtl: bool,
    target: &PluginCanvas<'_>,
) {
    let is_dark = target.is_dark_color_scheme();
    let text = menu_text_color(is_dark);
    let muted = menu_subtitle_color(is_dark);
    let highlight = menu_hover_bg_color(is_dark);
    let danger = menu_destructive_color(is_dark);
    let radius = menu_corner_radius();
    let pad = menu_padding_y();
    let inset = menu_padding_x();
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

    let draw_label = |label: &str, y: f32, h: f32, inset: f32, style: PluginTextStyle| {
        let (w, text_h) = target.measure_text(label, style);
        target.draw_text(label, line.leading(inset, w), y + (h - text_h) * 0.5, style);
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
            canvas.draw_rrect(RRect::new_rect_xy(cell, menu_item_radius(), menu_item_radius()), &paint);
        }

        match &row.kind {
            MenuRowKind::Header(title) => {
                draw_label(title, ry, row.height, inset, text_style(SMALL_FONT_SIZE, 500, muted));
            }
            MenuRowKind::Back { title } => {
                let y = ry + (row.height - LEADING_CELL) * 0.5;
                draw_picture(canvas, &CHEVRON_BACK, line.leading(inset, LEADING_CELL), y, LEADING_CELL, muted, is_rtl);
                draw_label(title, ry, row.height, inset + LEADING_CELL + LEADING_GAP, text_style(LABEL_FONT_SIZE, 500, text));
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
                let style = text_style(LABEL_FONT_SIZE, 400, fg);
                let (label_w, label_h) = if icon_only { (0.0, 0.0) } else { target.measure_text(title, style) };
                let gap = if picture.is_some() && !icon_only { 4.0 } else { 0.0 };
                let icon_h = if picture.is_some() { LEADING_CELL } else { 0.0 };
                let mut y = cell.top + (cell.height() - icon_h - gap - label_h) * 0.5;
                if let Some(picture) = &picture {
                    let tint = icon_color.map_or(fg, Rgba);
                    draw_picture(canvas, picture, cell.center_x() - LEADING_CELL * 0.5, y, LEADING_CELL, tint, false);
                    y += LEADING_CELL + gap;
                }
                if !icon_only {
                    target.draw_text(title, cell.center_x() - label_w * 0.5, y, style);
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
                let y = ry + (row.height - LEADING_CELL) * 0.5;
                if let Some(mark) = mark {
                    draw_picture(canvas, mark, line.leading(inset, LEADING_CELL), y, LEADING_CELL, dim(fg), false);
                }
                if let Some(picture) = icon.as_deref().and_then(menu_icon) {
                    let x = line.leading(inset + cells.icon_inset(), LEADING_CELL);
                    draw_picture(canvas, &picture, x, y, LEADING_CELL, dim(icon_color.map_or(icon_fg, Rgba)), false);
                }
                let label_inset = inset + cells.width();
                let style = text_style(LABEL_FONT_SIZE, 400, dim(fg));
                if let Some(sub) = subtitle {
                    let half = row.height * 0.5;
                    draw_label(title, ry + 4.0, half - 4.0, label_inset, style);
                    draw_label(sub, ry + half, half - 4.0, label_inset, text_style(SMALL_FONT_SIZE, 400, dim(muted)));
                } else {
                    draw_label(title, ry, row.height, label_inset, style);
                }
            }
            MenuRowKind::Submenu { title, icon, icon_color, destructive, .. } => {
                let (fg, icon_fg) = if *destructive { (danger, danger) } else { (text, muted) };
                let y = ry + (row.height - LEADING_CELL) * 0.5;
                if let Some(picture) = icon.as_deref().and_then(menu_icon) {
                    let x = line.leading(inset + cells.icon_inset(), LEADING_CELL);
                    draw_picture(canvas, &picture, x, y, LEADING_CELL, icon_color.map_or(icon_fg, Rgba), false);
                }
                draw_label(title, ry, row.height, inset + cells.width(), text_style(LABEL_FONT_SIZE, 400, fg));
                draw_picture(canvas, &CHEVRON_FORWARD, line.trailing(pad, LEADING_CELL), y, LEADING_CELL, muted, is_rtl);
            }
            MenuRowKind::Deferred { .. } => {
                draw_label("\u{2026}", ry, row.height, inset + cells.width(), text_style(LABEL_FONT_SIZE, 400, muted));
            }
        }
    }
}
