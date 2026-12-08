//! Skia adapter for `nativeview-date-picker` (`SkiaTableSystem`).
//!
//! Paints a rounded trigger box, ISO-8601 `YYYY-MM-DD` date text (formatted onto a stack
//! `[u8; 10]` buffer with zero allocations) or muted placeholder text, and a trailing calendar
//! glyph (mirrored to the left in `Direction::Rtl`) when a [`DatePicker`] node has no visual
//! children, honoring `tint`, explicit `Visual::background` / `Visual::border_width` /
//! `Visual::border_radius(0.0)`, and `Interaction::disabled` via a single `save_layer_alpha_f`
//! pass without double-applying explicit `Visual::opacity`. Defers (`return false`) when visual
//! children exist.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use nativeview_backend_skia::{PluginCanvas, PluginTextStyle, SkiaTableRegistry, SkiaTableSystem};
use nativeview_date_picker::policy::{
    date_picker_bg_color, date_picker_border_color, date_picker_corner_radius,
    date_picker_disabled_alpha, date_picker_icon_size, date_picker_padding_x,
    date_picker_placeholder_color, date_picker_text_color,
};
use nativeview_date_picker::{DatePicker, clamp_date, format_iso_date};
use nativeview_store::{Length, NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{
    Direction, Interaction, Layout, Overflow, Typography, Visibility, Visual, has_visual_children,
};
use skia_safe::{ClipOp, Color, Paint, PaintCap, PaintStyle, RRect, Rect};

/// Resolves explicit `Layout::direction` from `node` or its ancestors (`None` if all inherit).
#[inline]
fn is_effective_rtl(store: &NodeStore, mut node: NodeId) -> Option<bool> {
    loop {
        if let Some(layout) = store.try_row::<Layout>(node) {
            match layout.direction() {
                Direction::Rtl => return Some(true),
                Direction::Ltr => return Some(false),
                Direction::Inherit => {}
            }
        }
        let parent = store.parent(node)?;
        if parent == node {
            return None;
        }
        node = parent;
    }
}

#[inline]
fn resolve_pad(len: Length, fallback: f32) -> f32 {
    if len.is_points() && len.value().is_finite() && len.value() > 0.0 {
        len.value()
    } else {
        fallback
    }
}

#[inline]
fn to_sk_color(c: Rgba) -> Color {
    Color::from_argb(c.a(), c.r(), c.g(), c.b())
}

/// Paints a crisp vector calendar glyph centered at `(cx, cy)` with size `sz`.
fn draw_calendar_glyph(canvas: &skia_safe::Canvas, cx: f32, cy: f32, sz: f32, color: Rgba) {
    let half = sz * 0.5;
    let left = cx - half;
    let top = cy - half + sz * 0.08;
    let body_h = sz * 0.84;
    let stroke_w = (sz * 0.09).clamp(1.0, 2.0);
    let r = (sz * 0.14).max(1.0);

    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint
        .set_style(PaintStyle::Stroke)
        .set_stroke_width(stroke_w)
        .set_stroke_cap(PaintCap::Round)
        .set_color(to_sk_color(color));

    // Outer calendar body rectangle.
    let body = RRect::new_rect_xy(Rect::from_xywh(left, top, sz, body_h), r, r);
    canvas.draw_rrect(body, &paint);

    // Header divider line.
    let bar_y = top + body_h * 0.32;
    canvas.draw_line((left, bar_y), (left + sz, bar_y), &paint);

    // Two top binding rings.
    let ring_top = cy - half;
    let ring_bot = top + sz * 0.14;
    let ring_l = left + sz * 0.28;
    let ring_r = left + sz * 0.72;
    canvas.draw_line((ring_l, ring_top), (ring_l, ring_bot), &paint);
    canvas.draw_line((ring_r, ring_top), (ring_r, ring_bot), &paint);

    // Subtle 2x2 day indicator dots inside body.
    let dot_r = (sz * 0.065).max(0.75);
    paint.set_style(PaintStyle::Fill);
    for row_i in 0..2 {
        let dy = bar_y + (body_h * 0.68) * (if row_i == 0 { 0.35 } else { 0.72 });
        for col_i in 0..2 {
            let dx = left + sz * (if col_i == 0 { 0.34 } else { 0.66 });
            canvas.draw_circle((dx, dy), dot_r, &paint);
        }
    }
}

/// [`SkiaTableSystem`] plugin painting standalone [`DatePicker`] (`nv.date_picker`) controls via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct DatePickerSkiaSystem;

impl SkiaTableSystem for DatePickerSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        DatePicker::slot()
    }

    #[inline]
    fn composites_src_over(&self) -> bool {
        true
    }

    #[inline]
    fn invalidates_on_children(&self) -> bool {
        true
    }

    #[inline]
    fn suppresses_text_content(&self) -> bool {
        true
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(
            Visual::slot().bit()
                | Typography::slot().bit()
                | Interaction::slot().bit()
                | Layout::slot().bit(),
        )
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<DatePicker>(node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }

        let vis = store.try_row::<Visual>(node);
        let typo = store.try_row::<Typography>(node);
        let exp_bw = vis
            .as_ref()
            .map(|v| v.border_width())
            .filter(|b| b.is_finite() && *b > 0.0)
            .unwrap_or(0.0);
        let has_explicit_bg = vis
            .as_ref()
            .is_some_and(|v| v.background().a() > 0 || !v.background_fill().is_none());
        let has_explicit_border = exp_bw > 0.0;
        let has_explicit_opacity = vis
            .as_ref()
            .is_some_and(|v| v.opacity().is_finite() && v.opacity() < 1.0);

        let explicit_zero_radius = vis.as_ref().is_some_and(|v| {
            v.border_radius() == 0.0
                && !has_explicit_bg
                && !has_explicit_border
                && !has_explicit_opacity
                && v.z_index().is_none()
                && v.box_shadows().is_none()
                && v.outline_width() <= 0.0
                && v.visibility() == Visibility::Inherit
                && v.overflow_x() == Overflow::Visible
                && v.overflow_y() == Overflow::Visible
        });
        let radius = vis
            .as_ref()
            .map(|v| v.border_radius())
            .filter(|r| r.is_finite() && *r > 0.0)
            .unwrap_or_else(|| {
                if explicit_zero_radius {
                    0.0
                } else {
                    date_picker_corner_radius()
                }
            })
            .min(h * 0.5)
            .min(w * 0.5);

        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        let disabled = row.disabled() || core_disabled;
        let use_disabled_layer = disabled && !has_explicit_opacity;
        let is_rtl = is_effective_rtl(store, node).unwrap_or_else(|| target.is_rtl());
        let is_dark = target.is_dark_color_scheme();
        let default_bg = if is_dark { Rgba::rgb(0x1E, 0x24, 0x30) } else { date_picker_bg_color() };
        let default_border = if is_dark { Rgba::rgb(0x3A, 0x44, 0x58) } else { date_picker_border_color() };
        let default_text = if is_dark { Rgba::rgb(0xF1, 0xF5, 0xF9) } else { date_picker_text_color() };
        let default_placeholder = if is_dark { Rgba::rgb(0x94, 0xA3, 0xB8) } else { date_picker_placeholder_color() };
        let tint = row.tint();

        let canvas = target.canvas();
        if use_disabled_layer {
            canvas.save_layer_alpha_f(None, date_picker_disabled_alpha());
        }

        let mut paint = Paint::default();
        paint.set_anti_alias(true);

        if !has_explicit_bg {
            let bg = default_bg;
            if bg.a() > 0 {
                paint.set_style(PaintStyle::Fill).set_color(to_sk_color(bg));
                let rrect = RRect::new_rect_xy(Rect::from_xywh(0.0, 0.0, w, h), radius, radius);
                canvas.draw_rrect(rrect, &paint);
            }
        }

        if !has_explicit_border {
            let bw = 1.0_f32.min(w * 0.25).min(h * 0.25);
            let half = bw * 0.5;
            let inner_w = (w - bw).max(0.0);
            let inner_h = (h - bw).max(0.0);
            let inner_r = (radius - half).max(0.0);
            let border_color = tint.unwrap_or(default_border);
            paint
                .set_style(PaintStyle::Stroke)
                .set_stroke_width(bw)
                .set_color(to_sk_color(border_color));
            let stroke_rrect = RRect::new_rect_xy(
                Rect::from_xywh(half, half, inner_w, inner_h),
                inner_r,
                inner_r,
            );
            canvas.draw_rrect(stroke_rrect, &paint);
        }

        let default_pad_x = date_picker_padding_x();
        let (pad_l, pad_r) = store
            .try_row::<Layout>(node)
            .map_or((default_pad_x, default_pad_x), |l| {
                (
                    resolve_pad(l.padding_left(), default_pad_x),
                    resolve_pad(l.padding_right(), default_pad_x),
                )
            });

        let inset_l = (pad_l + exp_bw).min(w * 0.5);
        let inset_r = (pad_r + exp_bw).min(w * 0.5);
        let icon_sz = date_picker_icon_size()
            .min(h * 0.6)
            .min((w - inset_l - inset_r).max(0.0));
        let icon_gap = 6.0_f32.min(w * 0.1);
        let icon_cy = h * 0.5;
        let (icon_cx, text_left, text_right) = if is_rtl {
            let cx = inset_l + icon_sz * 0.5;
            let tl = (inset_l + icon_sz + icon_gap).min(w - inset_r);
            (cx, tl, (w - inset_r).max(tl))
        } else {
            let cx = w - inset_r - icon_sz * 0.5;
            let tr = (w - inset_r - icon_sz - icon_gap).max(inset_l);
            (cx, inset_l, tr)
        };

        if icon_sz >= 6.0 {
            let icon_color = tint.unwrap_or(default_text);
            draw_calendar_glyph(canvas, icon_cx, icon_cy, icon_sz, icon_color);
        }

        let mut iso_buf = [0u8; 10];
        let clamped_val = clamp_date(row.value(), row.min(), row.max());
        let (display_text, is_placeholder) = match format_iso_date(clamped_val, &mut iso_buf) {
            Some(iso) => (iso, false),
            None => (row.placeholder(), true),
        };

        let text_w = (text_right - text_left).max(0.0);
        if !display_text.is_empty() && text_w > 0.0 {
            let fg = if is_placeholder {
                default_placeholder
            } else {
                typo.as_ref()
                    .filter(|t| t.is_color_explicit())
                    .map(|t| t.color())
                    .unwrap_or(default_text)
            };
            let font_size = typo
                .as_ref()
                .filter(|t| {
                    t.is_font_size_explicit() && t.font_size().is_finite() && t.font_size() > 0.0
                })
                .map(|t| t.font_size())
                .unwrap_or(14.0);
            let font_weight = typo
                .as_ref()
                .filter(|t| t.is_font_weight_explicit() && t.font_weight() > 0)
                .map(|t| t.font_weight())
                .unwrap_or(400);
            if fg.a() > 0 {
                let text_style = PluginTextStyle {
                    font_size,
                    font_weight,
                    color: fg,
                    monospace: false,
                };
                let (tw, th) = target.measure_text(display_text, text_style);
                let tx = if is_rtl { text_right - tw } else { text_left };
                let ty = ((h - th) * 0.5).max(0.0);
                canvas.save();
                canvas.clip_rect(
                    Rect::from_ltrb(text_left, 0.0, text_right, h),
                    ClipOp::Intersect,
                    false,
                );
                target.draw_text(display_text, tx, ty, text_style);
                canvas.restore();
            }
        }

        if use_disabled_layer {
            canvas.restore();
        }
        true
    }
}

/// Registers [`DatePickerSkiaSystem`] on `registry`.
pub fn register(registry: &mut SkiaTableRegistry) {
    registry.register(DatePickerSkiaSystem);
}

#[cfg(test)]
mod tests;
