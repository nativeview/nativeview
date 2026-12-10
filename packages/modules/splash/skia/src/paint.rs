//! Post-scene Skia [`PaintLayer`] drawing the active [`SkiaSplashHost`] overlay.

use std::sync::Arc;

use nativeview_backend_skia::PaintLayer;

use crate::SkiaSplashHost;

/// Post-scene Skia [`PaintLayer`] drawing the active [`SkiaSplashHost`] background and scaled
/// centered icon region onto the frame canvas. Zero-cost no-op when [`nativeview_splash::SplashState::Hidden`].
#[derive(Debug, Clone)]
pub struct SkiaSplashPaintLayer {
    host: Arc<SkiaSplashHost>,
}

impl SkiaSplashPaintLayer {
    /// Wraps `host` in a post-scene [`PaintLayer`].
    #[must_use]
    pub fn new(host: Arc<SkiaSplashHost>) -> Self {
        Self { host }
    }
}

impl PaintLayer for SkiaSplashPaintLayer {
    fn paint(&self, canvas: &skia_safe::Canvas, scale_factor: f32) {
        let frame = self.host.overlay_frame();
        if !frame.visible || frame.opacity <= 0.0 {
            return;
        }
        let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        let info = canvas.image_info();
        let phys_w = info.width() as f32;
        let phys_h = info.height() as f32;
        if phys_w <= 0.0 || phys_h <= 0.0 {
            return;
        }

        let r = ((frame.background_rgba >> 24) & 0xFF) as u8;
        let g = ((frame.background_rgba >> 16) & 0xFF) as u8;
        let b = ((frame.background_rgba >> 8) & 0xFF) as u8;
        let base_a = (frame.background_rgba & 0xFF) as f32 / 255.0;
        let alpha = ((base_a * frame.opacity).clamp(0.0, 1.0) * 255.0).round() as u8;

        let mut bg_paint = skia_safe::Paint::default();
        bg_paint.set_color(skia_safe::Color::from_argb(alpha, r, g, b));
        bg_paint.set_style(skia_safe::PaintStyle::Fill);

        canvas.save();
        let cx = phys_w * 0.5;
        let cy = phys_h * 0.5;
        if (frame.scale - 1.0).abs() > 1e-4 {
            canvas.translate((cx, cy));
            canvas.scale((frame.scale, frame.scale));
            canvas.translate((-cx, -cy));
        }
        canvas.draw_rect(skia_safe::Rect::from_wh(phys_w, phys_h), &bg_paint);
        if frame.metrics.has_icon_rect {
            let icon_rect = skia_safe::Rect::from_xywh(
                frame.metrics.icon_x * scale,
                frame.metrics.icon_y * scale,
                frame.metrics.icon_width * scale,
                frame.metrics.icon_height * scale,
            );
            let luma = (0.299 * f32::from(r)) + (0.587 * f32::from(g)) + (0.114 * f32::from(b));
            let badge_rgb = if luma < 128.0 { 255u8 } else { 15u8 };
            let badge_a = (f32::from(alpha) * 0.14).round() as u8;
            let mut icon_paint = skia_safe::Paint::default();
            icon_paint.set_anti_alias(true);
            icon_paint.set_color(skia_safe::Color::from_argb(badge_a, badge_rgb, badge_rgb, badge_rgb));
            let radius = (icon_rect.width().min(icon_rect.height()) * 0.22).max(4.0);
            canvas.draw_round_rect(icon_rect, radius, radius, &icon_paint);
        }
        canvas.restore();
    }
}
