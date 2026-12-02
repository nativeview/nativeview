//! Skia adapter for `nve-gauge` (`SkiaTableSystem`).
//!
//! Paints circular ring gauges (`draw_circle` + `draw_arc`) and linear bar gauges (`draw_rrect`)
//! directly through the Skia API with zero heap allocations on the paint hot path.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nve_backend_skia::{PluginCanvas, SkiaTableSystem};
use nve_gauge::Gauge;
use nve_store::{NodeId, NodeStore, NveTable, TableSlot};
use skia_safe::{ClipOp, Color, Paint, PaintCap, PaintStyle, RRect, Rect};

/// `SkiaTableSystem` plugin drawing [`Gauge`] (`nve.gauge`) nodes natively via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct GaugeSkiaSystem;

impl SkiaTableSystem for GaugeSkiaSystem {
    fn slot(&self) -> TableSlot {
        Gauge::slot()
    }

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
mod tests {
    use super::*;
    use nve_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer};
    use nve_gauge::GaugeStyle;
    use nve_store::{ChangeSet, Rgba};

    nve_test_support::install_counting_allocator!();

    #[test]
    fn circular_and_linear_gauges_paint_pixels_with_zero_allocs() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let circ = tx.create();
        let lin = tx.create();
        tx.edit::<Gauge>(circ)
            .value(0.5)
            .min(0.0)
            .max(1.0)
            .style(GaugeStyle::Circular)
            .tint(Some(Rgba::rgb(255, 0, 0)));
        tx.edit::<Gauge>(lin)
            .value(50.0)
            .min(0.0)
            .max(100.0)
            .style(GaugeStyle::Linear)
            .tint(Some(Rgba::rgb(0, 200, 0)));
        tx.set_children(NodeId::ROOT, &[circ, lin]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        // Linear gauge: left half green, right half dim track.
        let mut surf = CpuSkiaSurface::new_with_scale(80, 12, 1.0).expect("cpu surface");
        surf.canvas().clear(Color::BLACK);
        let target = PluginCanvas::new(surf.canvas(), 80.0, 12.0, Rgba::WHITE);
        let (painted, allocs) =
            nve_test_support::count_allocs(|| GaugeSkiaSystem.paint(&store, lin, &target));
        assert!(painted);
        assert_eq!(allocs, 0, "linear gauge paint must be 0-alloc");
        let mut buf = PixelBuffer::new(80, 12);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        let left = buf.get_rgb(20, 6).expect("left px");
        let right = buf.get_rgb(60, 6).expect("right px");
        assert!(left.1 > 180 && left.0 < 20, "left half filled green: {left:?}");
        assert!(right.1 < 80, "right half dim track: {right:?}");

        // Circular gauge: top-right arc painted red, left side dim track.
        let mut csurf = CpuSkiaSurface::new_with_scale(64, 64, 1.0).expect("cpu surface");
        csurf.canvas().clear(Color::BLACK);
        let ctarget = PluginCanvas::new(csurf.canvas(), 64.0, 64.0, Rgba::WHITE);
        let (cpainted, callocs) =
            nve_test_support::count_allocs(|| GaugeSkiaSystem.paint(&store, circ, &ctarget));
        assert!(cpainted);
        assert_eq!(callocs, 0, "circular gauge paint must be 0-alloc");
        let mut cbuf = PixelBuffer::new(64, 64);
        csurf.copy_to_pixel_buffer(&mut cbuf).expect("readback");
        let right_mid = cbuf.get_rgb(59, 32).expect("right ring px");
        let left_mid = cbuf.get_rgb(5, 32).expect("left ring px");
        assert!(right_mid.0 > 180, "right arc painted red at 50%: {right_mid:?}");
        assert!(left_mid.0 < 100, "left arc unpainted track at 50%: {left_mid:?}");

        // Degenerate target dimensions draw nothing.
        let zero = PluginCanvas::new(csurf.canvas(), 0.0, 64.0, Rgba::WHITE);
        assert!(!GaugeSkiaSystem.paint(&store, circ, &zero));
    }
}
