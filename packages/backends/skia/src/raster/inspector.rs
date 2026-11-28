//! Pure-Rust software renderer for [`InspectorOverlayList`] (post-scene debug pass).

use nve_engine::LayoutRect;

use crate::inspector::InspectorOverlayList;
use crate::text::CosmicTextEngine;

use super::clip::ClipStack;
use super::{fill_rounded_rect, stroke_rounded_rect_prim, PixelBuffer};

/// Draws `overlays` directly onto `buffer` in logical coordinates scaled by `scale_factor`.
///
/// Executes strictly after the retained scene rasterizes (before any floating HUD banner),
/// never mutating `NodeStore`.
pub fn draw_inspector_overlays(
    buffer: &mut PixelBuffer,
    scale_factor: f32,
    overlays: &InspectorOverlayList,
    text_engine: &CosmicTextEngine,
) {
    if overlays.is_empty() || buffer.width() == 0 || buffer.height() == 0 {
        return;
    }
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let clip = ClipStack::new(buffer.width(), buffer.height());
    let vp_w = buffer.width() as f32 / scale;
    let vp_h = buffer.height() as f32 / scale;

    for r in &overlays.rects {
        let scaled = LayoutRect {
            x: r.rect.x * scale,
            y: r.rect.y * scale,
            width: r.rect.width * scale,
            height: r.rect.height * scale,
        };
        let radius = r.radius * scale;
        if r.fill.a > 0 {
            fill_rounded_rect(buffer, &clip, scaled, radius, r.fill, 1.0);
        }
        if r.stroke.a > 0 && r.stroke_width > 0.0 {
            stroke_rounded_rect_prim(
                buffer,
                &clip,
                scaled,
                radius,
                r.stroke_width * scale,
                r.stroke,
                1.0,
            );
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
        let (measured_w, measured_h) = text_engine.measure_text(text, lbl.font_size, Some(max_w));
        let pill_w = (measured_w + pad_x * 2.0).min((vp_w - margin * 2.0).max(16.0));
        let pill_h = (measured_h + pad_y * 2.0).max(lbl.font_size + pad_y * 2.0);
        let raw_x = if lbl.anchor_right {
            lbl.x - pill_w
        } else {
            lbl.x
        };
        let pill_x = raw_x.clamp(margin, (vp_w - pill_w - margin).max(margin));
        let pill_y = lbl.y.clamp(margin, (vp_h - pill_h - margin).max(margin));

        let pill_rect = LayoutRect {
            x: pill_x * scale,
            y: pill_y * scale,
            width: pill_w * scale,
            height: pill_h * scale,
        };
        if lbl.bg.a > 0 {
            fill_rounded_rect(buffer, &clip, pill_rect, 4.0 * scale, lbl.bg, 1.0);
        }
        if lbl.border.a > 0 {
            stroke_rounded_rect_prim(buffer, &clip, pill_rect, 4.0 * scale, 1.0 * scale, lbl.border, 1.0);
        }
        text_engine.rasterize_text(
            buffer,
            LayoutRect {
                x: pill_x + pad_x,
                y: pill_y + pad_y,
                width: (pill_w - pad_x * 2.0).max(1.0),
                height: (pill_h - pad_y * 2.0).max(1.0),
            },
            text,
            lbl.font_size,
            scale,
            lbl.fg,
            1.0,
        );
    }
}
