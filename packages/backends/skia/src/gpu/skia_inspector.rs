//! Native Skia [`skia_safe::Canvas`] overlay renderer for [`InspectorOverlayList`] (`--features skia`).
//!
//! Shares the exact geometry and RGBA palette produced by [`crate::SkiaBackend::build_inspector_overlays`]
//! for pixel-accurate parity between software and GPU/CPU Skia surfaces.

use skia_safe::{Canvas, Paint, PaintStyle, RRect, Rect};

use super::sanitize_scale_factor;
use super::skia_primitives::draw_bitmap_text_skia;
use super::skia_renderer::{to_skia_color, SkiaCanvasRenderer};
use crate::inspector::{layout_label_pill, InspectorOverlayList};
use crate::text::TextAlign;

impl SkiaCanvasRenderer {
    /// Paints `overlays` onto `canvas` in logical coordinates scaled by `scale_factor`.
    pub fn paint_inspector_overlays(
        &self,
        canvas: &Canvas,
        scale_factor: f32,
        overlays: &InspectorOverlayList,
    ) {
        if overlays.is_empty() {
            return;
        }
        let scale = sanitize_scale_factor(scale_factor);
        let info = canvas.base_layer_size();
        let vp_w = info.width as f32 / scale;
        let vp_h = info.height as f32 / scale;

        let saved = canvas.save();
        if (scale - 1.0).abs() > f32::EPSILON {
            canvas.scale((scale, scale));
        }

        let mut fill_paint = Paint::default();
        fill_paint.set_anti_alias(true);
        fill_paint.set_style(PaintStyle::Fill);

        let mut stroke_paint = Paint::default();
        stroke_paint.set_anti_alias(true);
        stroke_paint.set_style(PaintStyle::Stroke);

        for r in &overlays.rects {
            if !r.rect.x.is_finite()
                || !r.rect.y.is_finite()
                || !r.rect.width.is_finite()
                || !r.rect.height.is_finite()
                || !r.radius.is_finite()
                || !r.stroke_width.is_finite()
                || r.rect.width <= 0.0
                || r.rect.height <= 0.0
            {
                continue;
            }
            let radius = r.radius.max(0.0);
            let rect = Rect::from_xywh(r.rect.x, r.rect.y, r.rect.width, r.rect.height);
            if r.fill.a > 0 {
                fill_paint.set_color(to_skia_color(r.fill));
                if radius > 0.0 {
                    canvas.draw_rrect(RRect::new_rect_xy(rect, radius, radius), &fill_paint);
                } else {
                    canvas.draw_rect(rect, &fill_paint);
                }
            }
            if r.stroke.a > 0 && r.stroke_width > 0.0 {
                let half = (r.stroke_width * 0.5)
                    .min(r.rect.width * 0.5)
                    .min(r.rect.height * 0.5);
                let inset = Rect::from_xywh(
                    r.rect.x + half,
                    r.rect.y + half,
                    (r.rect.width - half * 2.0).max(0.0),
                    (r.rect.height - half * 2.0).max(0.0),
                );
                stroke_paint.set_color(to_skia_color(r.stroke));
                stroke_paint.set_stroke_width(r.stroke_width);
                let rad = (radius - half).max(0.0);
                if rad > 0.0 {
                    canvas.draw_rrect(RRect::new_rect_xy(inset, rad, rad), &stroke_paint);
                } else {
                    canvas.draw_rect(inset, &stroke_paint);
                }
            }
        }

        for lbl in &overlays.labels {
            let text = overlays.label_text(lbl);
            let Some(lay) = layout_label_pill(lbl, text, vp_w, vp_h, &self.text_engine) else {
                continue;
            };
            let pr = lay.pill_rect;
            let rect = Rect::from_xywh(pr.x, pr.y, pr.width, pr.height);

            if lbl.bg.a > 0 {
                fill_paint.set_color(to_skia_color(lbl.bg));
                canvas.draw_rrect(RRect::new_rect_xy(rect, 4.0, 4.0), &fill_paint);
            }
            if lbl.border.a > 0 {
                // Inset 1 px stroke by 0.5 px to match software `stroke_rounded_rect_prim`.
                let inset = Rect::from_xywh(
                    pr.x + 0.5,
                    pr.y + 0.5,
                    (pr.width - 1.0).max(0.0),
                    (pr.height - 1.0).max(0.0),
                );
                stroke_paint.set_color(to_skia_color(lbl.border));
                stroke_paint.set_stroke_width(1.0);
                canvas.draw_rrect(RRect::new_rect_xy(inset, 3.5, 3.5), &stroke_paint);
            }

            fill_paint.set_color(to_skia_color(lbl.fg));
            let text_rect = lay.text_rect;
            let text_w = text_rect.width;
            let drew_blob = if self.text_engine.has_system_fonts() {
                let mut caches = self.caches.borrow_mut();
                if let Some(blob) = caches.build_transient_text_blob(
                    &self.font_mgr,
                    &self.text_engine,
                    text,
                    lbl.font_size,
                    400,
                    TextAlign::Left,
                    Some(text_w),
                    text_w,
                ) {
                    canvas.draw_text_blob(&blob, (text_rect.x, text_rect.y), &fill_paint);
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if !drew_blob {
                draw_bitmap_text_skia(
                    canvas,
                    &mut fill_paint,
                    text_rect,
                    text,
                    lbl.font_size,
                    400,
                    TextAlign::Left,
                    lbl.fg,
                );
            }
        }

        canvas.restore_to_count(saved);
    }
}
