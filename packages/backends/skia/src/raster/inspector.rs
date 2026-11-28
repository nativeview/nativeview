//! Pure-Rust software renderer for [`InspectorOverlayList`] (post-scene debug pass).

use nve_engine::LayoutRect;

use crate::inspector::{layout_label_pill, InspectorOverlayList};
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
        let scaled = LayoutRect {
            x: r.rect.x * scale,
            y: r.rect.y * scale,
            width: r.rect.width * scale,
            height: r.rect.height * scale,
        };
        let radius = r.radius.max(0.0) * scale;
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
        let Some(lay) = layout_label_pill(lbl, text, vp_w, vp_h, text_engine) else {
            continue;
        };
        let pill_rect = LayoutRect {
            x: lay.pill_rect.x * scale,
            y: lay.pill_rect.y * scale,
            width: lay.pill_rect.width * scale,
            height: lay.pill_rect.height * scale,
        };
        if lbl.bg.a > 0 {
            fill_rounded_rect(buffer, &clip, pill_rect, 4.0 * scale, lbl.bg, 1.0);
        }
        if lbl.border.a > 0 {
            stroke_rounded_rect_prim(buffer, &clip, pill_rect, 4.0 * scale, 1.0 * scale, lbl.border, 1.0);
        }
        text_engine.rasterize_text(
            buffer,
            lay.text_rect,
            text,
            lbl.font_size,
            scale,
            lbl.fg,
            1.0,
        );
    }
}
