//! Skia adapter for `nativeview-gauge` (`SkiaTableSystem`).
//!
//! Paints circular ring gauges (`draw_circle` + `draw_arc`) and linear bar gauges (`draw_rrect`)
//! directly through the Skia API with zero heap allocations on the paint hot path.

use nativeview_backend_skia::{
    CompositorTableSystem, PluginCanvas, PluginTextStyle, SkiaTableSystem,
};
use nativeview_gauge::Gauge;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use skia_safe::{ClipOp, Color, Paint, PaintCap, PaintStyle, RRect, Rect};

/// `SkiaTableSystem` plugin drawing [`Gauge`] (`nv.gauge`) nodes natively via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct GaugeSkiaSystem;

impl CompositorTableSystem for GaugeSkiaSystem {
    fn slot(&self) -> TableSlot {
        Gauge::slot()
    }
}

impl SkiaTableSystem for GaugeSkiaSystem {
    fn composites_src_over(&self) -> bool {
        true
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let Some(row) = store.try_row::<Gauge>(node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }
        let frac = row.normalized_fraction();
        let fg = row.tint().unwrap_or_else(|| target.inherited_text_color());
        let fg_color = Color::from_argb(fg.a(), fg.r(), fg.g(), fg.b());
        let track_alpha = ((u16::from(fg.a()) * 51 + 127) / 255).max(24) as u8;
        let track_color = Color::from_argb(track_alpha, fg.r(), fg.g(), fg.b());
        let canvas = target.canvas();

        if row.style().is_circular() {
            let diameter = w.min(h);
            let stroke_w = (diameter * 0.14).clamp(2.0, 12.0).min(diameter * 0.45);
            let radius = (diameter - stroke_w) * 0.5;
            if radius <= 0.0 {
                return false;
            }
            let cx = w * 0.5;
            let cy = h * 0.5;
            let mut stroke = Paint::default();
            stroke
                .set_anti_alias(true)
                .set_style(PaintStyle::Stroke)
                .set_stroke_width(stroke_w)
                .set_stroke_cap(PaintCap::Round)
                .set_color(track_color);
            canvas.draw_circle((cx, cy), radius, &stroke);

            if frac > 0.0 {
                let oval = Rect::from_ltrb(cx - radius, cy - radius, cx + radius, cy + radius);
                stroke.set_color(fg_color);
                canvas.draw_arc(oval, -90.0, frac * 360.0, false, &stroke);
            }
            let vt = row.value_text();
            if !vt.is_empty() {
                let text_style = PluginTextStyle {
                    font_size: (diameter * 0.25).clamp(8.0, 28.0),
                    font_weight: 600,
                    color: target.inherited_text_color(),
                    monospace: false,
                };
                let (tw, th) = target.measure_text(vt, text_style);
                target.draw_text(vt, (w - tw) * 0.5, (h - th) * 0.5, text_style);
            }
            true
        } else {
            let bar_h = if h <= 12.0 { h } else { 8.0 };
            let y = (h - bar_h) * 0.5;
            let r = bar_h * 0.5;
            let track_rect = Rect::from_xywh(0.0, y, w, bar_h);
            let track_rrect = RRect::new_rect_xy(track_rect, r, r);

            let mut fill = Paint::default();
            fill.set_anti_alias(true)
                .set_style(PaintStyle::Fill)
                .set_color(track_color);
            canvas.draw_rrect(track_rrect, &fill);

            if frac > 0.0 {
                let fill_w = w * frac;
                let fill_rect = Rect::from_xywh(0.0, y, fill_w, bar_h);
                fill.set_color(fg_color);
                canvas.save();
                canvas.clip_rrect(track_rrect, ClipOp::Intersect, true);
                canvas.draw_rrect(RRect::new_rect_xy(fill_rect, r, r), &fill);
                canvas.restore();
            }
            true
        }
    }
}

#[cfg(test)]
mod tests;
