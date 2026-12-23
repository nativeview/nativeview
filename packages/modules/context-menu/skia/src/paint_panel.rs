//! Skia painting for context-menu panels, compact `Small`/`Medium` action cells, and tinted
//! vector icon glyphs (`Monochrome`, `Hierarchical`, `Multicolor`).

use nativeview_backend_skia::{PluginCanvas, PluginTextStyle, to_skia_color};
use nativeview_context_menu::policy::{
    menu_bg_color, menu_border_color, menu_corner_radius, menu_destructive_color,
    menu_disabled_alpha, menu_hover_bg_color, menu_padding_x, menu_separator_color,
    menu_subtitle_color, menu_text_color,
};
use nativeview_context_menu::{
    MenuElementSize, MenuIconRenderingMode, MenuItemState, MenuRowKind,
};
use nativeview_store::Rgba;
use skia_safe::{Canvas, Paint, PaintStyle, PathBuilder, RRect, Rect};

use crate::layout::SkiaMenuRow;

fn draw_menu_icon(
    canvas: &Canvas,
    name: &str,
    x: f32,
    y: f32,
    size: f32,
    tint: Rgba,
    rendering: MenuIconRenderingMode,
) {
    let mut paint = Paint::default();
    paint.set_anti_alias(true);

    if rendering == MenuIconRenderingMode::Hierarchical {
        let pad = 2.0;
        let bg = tint.scale_alpha(0.16);
        paint.set_style(PaintStyle::Fill).set_color(to_skia_color(bg));
        canvas.draw_rrect(
            RRect::new_rect_xy(
                Rect::from_xywh(x - pad, y - pad, size + pad * 2.0, size + pad * 2.0),
                4.0,
                4.0,
            ),
            &paint,
        );
    }

    let s = size / 16.0;
    let px = |u: f32| x + u * s;
    let py = |v: f32| y + v * s;

    let mut stroke = Paint::default();
    stroke
        .set_anti_alias(true)
        .set_style(PaintStyle::Stroke)
        .set_stroke_width((1.4 * s).max(1.0))
        .set_color(to_skia_color(tint));

    let mut fill = Paint::default();
    fill.set_anti_alias(true)
        .set_style(PaintStyle::Fill)
        .set_color(to_skia_color(if rendering == MenuIconRenderingMode::Hierarchical {
            tint.scale_alpha(0.28)
        } else {
            tint
        }));

    match name {
        "pin" | "pin.fill" => {
            let mut pb = PathBuilder::new();
            pb.move_to((px(5.5), py(2.5)))
                .line_to((px(10.5), py(2.5)))
                .line_to((px(9.7), py(6.7)))
                .line_to((px(11.5), py(8.5)))
                .line_to((px(11.5), py(9.5)))
                .line_to((px(4.5), py(9.5)))
                .line_to((px(4.5), py(8.5)))
                .line_to((px(6.3), py(6.7)))
                .close();
            let path = pb.detach();
            if rendering == MenuIconRenderingMode::Hierarchical || name.ends_with(".fill") {
                canvas.draw_path(&path, &fill);
            }
            canvas.draw_path(&path, &stroke);
            canvas.draw_line((px(8.0), py(9.5)), (px(8.0), py(14.0)), &stroke);
        }
        "doc.on.doc" | "doc.on.doc.fill" | "copy" => {
            let back = Rect::from_xywh(px(2.5), py(1.5), 7.0 * s, 9.0 * s);
            let front = Rect::from_xywh(px(5.5), py(4.5), 7.0 * s, 9.0 * s);
            canvas.draw_rrect(RRect::new_rect_xy(back, 1.5 * s, 1.5 * s), &stroke);
            if rendering == MenuIconRenderingMode::Hierarchical {
                canvas.draw_rrect(RRect::new_rect_xy(front, 1.5 * s, 1.5 * s), &fill);
            }
            canvas.draw_rrect(RRect::new_rect_xy(front, 1.5 * s, 1.5 * s), &stroke);
        }
        "square.and.arrow.up" | "share" => {
            let box_r = Rect::from_xywh(px(2.8), py(6.5), 10.4 * s, 7.2 * s);
            if rendering == MenuIconRenderingMode::Hierarchical {
                canvas.draw_rrect(RRect::new_rect_xy(box_r, 1.5 * s, 1.5 * s), &fill);
            }
            canvas.draw_rrect(RRect::new_rect_xy(box_r, 1.5 * s, 1.5 * s), &stroke);
            canvas.draw_line((px(8.0), py(10.0)), (px(8.0), py(2.5)), &stroke);
            canvas.draw_line((px(5.5), py(5.0)), (px(8.0), py(2.5)), &stroke);
            canvas.draw_line((px(10.5), py(5.0)), (px(8.0), py(2.5)), &stroke);
        }
        "list.bullet" | "list" => {
            let mut dot = Paint::default();
            dot.set_anti_alias(true)
                .set_style(PaintStyle::Fill)
                .set_color(to_skia_color(tint));
            for ry in [4.5f32, 8.0, 11.5] {
                canvas.draw_circle((px(3.5), py(ry)), (1.1 * s).max(1.0), &dot);
                canvas.draw_line((px(6.5), py(ry)), (px(13.5), py(ry)), &stroke);
            }
        }
        "link" => {
            canvas.draw_line((px(6.5), py(9.5)), (px(9.5), py(6.5)), &stroke);
            canvas.draw_circle((px(4.8), py(11.2)), 2.4 * s, &stroke);
            canvas.draw_circle((px(11.2), py(4.8)), 2.4 * s, &stroke);
        }
        "trash" | "trash.fill" => {
            canvas.draw_line((px(3.0), py(4.5)), (px(13.0), py(4.5)), &stroke);
            let body = Rect::from_xywh(px(4.5), py(4.5), 7.0 * s, 9.0 * s);
            canvas.draw_rrect(RRect::new_rect_xy(body, 1.2 * s, 1.2 * s), &stroke);
        }
        "clock" | "clock.fill" => {
            if rendering == MenuIconRenderingMode::Hierarchical {
                canvas.draw_circle((px(8.0), py(8.0)), 5.5 * s, &fill);
            }
            canvas.draw_circle((px(8.0), py(8.0)), 5.5 * s, &stroke);
            canvas.draw_line((px(8.0), py(8.0)), (px(8.0), py(4.8)), &stroke);
            canvas.draw_line((px(8.0), py(8.0)), (px(10.5), py(9.5)), &stroke);
        }
        _ => {
            if rendering == MenuIconRenderingMode::Hierarchical {
                canvas.draw_circle((px(8.0), py(8.0)), 5.0 * s, &fill);
            }
            canvas.draw_circle((px(8.0), py(8.0)), 5.0 * s, &stroke);
            let mut dot = Paint::default();
            dot.set_anti_alias(true)
                .set_style(PaintStyle::Fill)
                .set_color(to_skia_color(tint));
            canvas.draw_circle((px(8.0), py(8.0)), (1.8 * s).max(1.2), &dot);
        }
    }
}

/// Paints a single context menu panel (root or cascading submenu) onto `target`.
pub(crate) fn paint_panel(
    ox: f32,
    oy: f32,
    width: f32,
    height: f32,
    rows: &[SkiaMenuRow],
    active_row: Option<usize>,
    target: &PluginCanvas<'_>,
) {
    let is_dark = target.is_dark_color_scheme();
    let bg = menu_bg_color(is_dark);
    let border = menu_border_color(is_dark);
    let text = menu_text_color(is_dark);
    let subtitle = menu_subtitle_color(is_dark);
    let hover_bg = menu_hover_bg_color(is_dark);
    let destructive = menu_destructive_color(is_dark);
    let sep = menu_separator_color(is_dark);
    let radius = menu_corner_radius();
    let pad_x = menu_padding_x();

    let canvas = target.canvas();
    let mut paint = Paint::default();
    paint.set_anti_alias(true);

    let rect = Rect::from_xywh(ox, oy, width, height);
    let rrect = RRect::new_rect_xy(rect, radius, radius);

    // Surface fill and 1px border.
    paint.set_style(PaintStyle::Fill).set_color(to_skia_color(bg));
    canvas.draw_rrect(rrect, &paint);
    paint
        .set_style(PaintStyle::Stroke)
        .set_stroke_width(1.0)
        .set_color(to_skia_color(border));
    canvas.draw_rrect(
        RRect::new_rect_xy(
            Rect::from_xywh(ox + 0.5, oy + 0.5, width - 1.0, height - 1.0),
            (radius - 0.5).max(0.0),
            (radius - 0.5).max(0.0),
        ),
        &paint,
    );

    for (idx, row) in rows.iter().enumerate() {
        let rx = ox + row.x;
        let ry = oy + row.y;
        let is_active = active_row == Some(idx);
        let is_compact = matches!(
            row.kind,
            MenuRowKind::Action {
                element_size: MenuElementSize::Small | MenuElementSize::Medium,
                ..
            }
        );

        if is_active && row.kind.is_interactive() {
            paint.set_style(PaintStyle::Fill).set_color(to_skia_color(hover_bg));
            let hr = if is_compact {
                RRect::new_rect_xy(Rect::from_xywh(rx, ry, row.width, row.height), 7.0, 7.0)
            } else {
                RRect::new_rect_xy(
                    Rect::from_xywh(
                        ox + 4.0,
                        ry + 1.0,
                        (width - 8.0).max(0.0),
                        (row.height - 2.0).max(0.0),
                    ),
                    6.0,
                    6.0,
                )
            };
            canvas.draw_rrect(hr, &paint);
        }

        match &row.kind {
            MenuRowKind::Header(title) => {
                let st = PluginTextStyle {
                    font_size: 12.0,
                    font_weight: 600,
                    color: subtitle,
                    monospace: false,
                };
                target.draw_text(title, ox + pad_x, ry + 5.0, st);
            }
            MenuRowKind::Back => {
                let st = PluginTextStyle {
                    font_size: 13.0,
                    font_weight: 600,
                    color: text,
                    monospace: false,
                };
                target.draw_text("\u{2039} Back", ox + pad_x, ry + 7.0, st);
            }
            MenuRowKind::Separator => {
                let sy = ry + row.height * 0.5;
                paint
                    .set_style(PaintStyle::Stroke)
                    .set_stroke_width(1.0)
                    .set_color(to_skia_color(sep));
                canvas.draw_line(
                    (ox + 8.0, sy),
                    (ox + (width - 8.0).max(8.0), sy),
                    &paint,
                );
            }
            MenuRowKind::Action {
                title,
                subtitle: sub,
                icon,
                icon_color,
                icon_rendering,
                attributes,
                state,
                element_size,
                ..
            } => {
                let disabled = attributes.is_disabled();
                if disabled {
                    canvas.save_layer_alpha_f(None, menu_disabled_alpha());
                }
                let fg = if attributes.is_destructive() {
                    destructive
                } else {
                    text
                };
                let icon_tint = icon_color.map(Rgba).unwrap_or(fg);

                if matches!(element_size, MenuElementSize::Small | MenuElementSize::Medium) {
                    if *state != MenuItemState::Off {
                        let mark = if *state == MenuItemState::On {
                            "\u{2713}"
                        } else {
                            "\u{2212}"
                        };
                        let ck_st = PluginTextStyle {
                            font_size: 10.0,
                            font_weight: 600,
                            color: icon_tint,
                            monospace: false,
                        };
                        target.draw_text(mark, rx + (row.width - 14.0).max(2.0), ry + 3.0, ck_st);
                    }
                    if let Some(ic) = icon.as_deref() {
                        let ic_sz = 16.0;
                        let ic_x = rx + (row.width - ic_sz) * 0.5;
                        let ic_y = ry + 7.0;
                        draw_menu_icon(canvas, ic, ic_x, ic_y, ic_sz, icon_tint, *icon_rendering);
                    }
                    let label_st = PluginTextStyle {
                        font_size: 11.5,
                        font_weight: 500,
                        color: fg,
                        monospace: false,
                    };
                    let est_text_w = (title.chars().count() as f32 * 6.5).min(row.width - 8.0);
                    let lx = rx + ((row.width - est_text_w) * 0.5).max(4.0);
                    let ly = if icon.is_some() { ry + 28.0 } else { ry + (row.height - 13.0) * 0.5 };
                    target.draw_text(title, lx, ly, label_st);
                } else {
                    let check = match state {
                        MenuItemState::On => "\u{2713}",
                        MenuItemState::Mixed => "\u{2212}",
                        MenuItemState::Off => "",
                    };
                    let label_st = PluginTextStyle {
                        font_size: 14.0,
                        font_weight: 400,
                        color: fg,
                        monospace: false,
                    };
                    if !check.is_empty() {
                        target.draw_text(check, ox + pad_x, ry + 7.0, label_st);
                    }
                    let text_x = ox + pad_x + 18.0;
                    target.draw_text(title, text_x, ry + 7.0, label_st);
                    if let Some(sub_str) = sub {
                        let sub_st = PluginTextStyle {
                            font_size: 11.5,
                            font_weight: 400,
                            color: subtitle,
                            monospace: false,
                        };
                        target.draw_text(sub_str, text_x, ry + 24.0, sub_st);
                    }
                    if let Some(ic) = icon.as_deref() {
                        let ic_sz = 15.0;
                        let ic_x = ox + (width - pad_x - ic_sz).max(pad_x);
                        let ic_y = ry + (row.height - ic_sz) * 0.5;
                        draw_menu_icon(canvas, ic, ic_x, ic_y, ic_sz, icon_tint, *icon_rendering);
                    }
                }
                if disabled {
                    canvas.restore();
                }
            }
            MenuRowKind::Submenu {
                title,
                icon,
                icon_color,
                icon_rendering,
                destructive: is_destr,
                ..
            } => {
                let fg = if *is_destr { destructive } else { text };
                let st = PluginTextStyle {
                    font_size: 14.0,
                    font_weight: 400,
                    color: fg,
                    monospace: false,
                };
                target.draw_text(title, ox + pad_x + 18.0, ry + 7.0, st);
                if let Some(ic) = icon.as_deref() {
                    let icon_tint = icon_color.map(Rgba).unwrap_or(fg);
                    let ic_sz = 15.0;
                    let ic_x = ox + (width - pad_x - 16.0 - ic_sz).max(pad_x);
                    let ic_y = ry + (row.height - ic_sz) * 0.5;
                    draw_menu_icon(canvas, ic, ic_x, ic_y, ic_sz, icon_tint, *icon_rendering);
                }
                target.draw_text(
                    "\u{25B8}",
                    ox + (width - pad_x - 10.0).max(pad_x),
                    ry + 7.0,
                    st,
                );
            }
            MenuRowKind::Deferred { .. } => {
                let st = PluginTextStyle {
                    font_size: 13.0,
                    font_weight: 400,
                    color: subtitle,
                    monospace: false,
                };
                target.draw_text("Loading\u{2026}", ox + pad_x + 18.0, ry + 7.0, st);
            }
        }
    }
}
