//! Native Skia [`skia_safe::Canvas`] overlay renderer for [`InspectorOverlayList`] (`--features skia`).
//!
//! Shares the exact geometry and RGBA palette produced by [`crate::SkiaBackend::build_inspector_overlays`]
//! for pixel-accurate parity between software and GPU/CPU Skia surfaces.

use nve_engine::LayoutRect;
use skia_safe::{Canvas, Paint, PaintStyle, RRect, Rect};

use super::sanitize_scale_factor;
use super::skia_primitives::draw_bitmap_text_skia;
use super::skia_renderer::{to_skia_color, SkiaCanvasRenderer};
use crate::inspector::InspectorOverlayList;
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
            let rect = Rect::from_xywh(r.rect.x, r.rect.y, r.rect.width, r.rect.height);
            if r.fill.a > 0 {
                fill_paint.set_color(to_skia_color(r.fill));
                if r.radius > 0.0 {
                    canvas.draw_rrect(RRect::new_rect_xy(rect, r.radius, r.radius), &fill_paint);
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
                let rad = (r.radius - half).max(0.0);
                if rad > 0.0 {
                    canvas.draw_rrect(RRect::new_rect_xy(inset, rad, rad), &stroke_paint);
                } else {
                    canvas.draw_rect(inset, &stroke_paint);
                }
            }
        }

        for lbl in &overlays.labels {
            let text = overlays.label_text(lbl);
            if text.is_empty() {
                continue;
            }
            let pad_x = 6.0f32;
            let pad_y = 3.0f32;
            let margin = 4.0f32;
            let max_w = (vp_w - margin * 2.0 - pad_x * 2.0).max(16.0);
            let (measured_w, measured_h) =
                self.text_engine.measure_text(text, lbl.font_size, Some(max_w));
            let pill_w = (measured_w + pad_x * 2.0).min((vp_w - margin * 2.0).max(16.0));
            let pill_h = (measured_h + pad_y * 2.0).max(lbl.font_size + pad_y * 2.0);
            let raw_x = if lbl.anchor_right {
                lbl.x - pill_w
            } else {
                lbl.x
            };
            let pill_x = raw_x.clamp(margin, (vp_w - pill_w - margin).max(margin));
            let pill_y = lbl.y.clamp(margin, (vp_h - pill_h - margin).max(margin));
            let rect = Rect::from_xywh(pill_x, pill_y, pill_w, pill_h);

            if lbl.bg.a > 0 {
                fill_paint.set_color(to_skia_color(lbl.bg));
                canvas.draw_rrect(RRect::new_rect_xy(rect, 4.0, 4.0), &fill_paint);
            }
            if lbl.border.a > 0 {
                stroke_paint.set_color(to_skia_color(lbl.border));
                stroke_paint.set_stroke_width(1.0);
                canvas.draw_rrect(RRect::new_rect_xy(rect, 4.0, 4.0), &stroke_paint);
            }

            fill_paint.set_color(to_skia_color(lbl.fg));
            let text_w = (pill_w - pad_x * 2.0).max(1.0);
            let text_h = (pill_h - pad_y * 2.0).max(1.0);
            let text_rect = LayoutRect {
                x: pill_x + pad_x,
                y: pill_y + pad_y,
                width: text_w,
                height: text_h,
            };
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
