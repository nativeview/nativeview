//! Skia adapter for `nve-progress` (`SkiaTableSystem`).
//!
//! Paints a rounded track + filled progress bar (or centered indeterminate capsule) directly onto
//! a Skia `Canvas` with zero heap allocations on the paint hot path.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nve_backend_skia::{PluginCanvas, SkiaTableSystem};
use nve_progress::Progress;
use nve_store::{NodeId, NodeStore, NveTable, TableSlot};
use skia_safe::{ClipOp, Color, Paint, PaintStyle, RRect, Rect};

/// `SkiaTableSystem` plugin painting [`Progress`] (`nve.progress`) bars natively via Skia.
#[derive(Debug, Default, Clone, Copy)]
pub struct ProgressSkiaSystem {
    fixed_now_s: Option<i64>,
}

impl ProgressSkiaSystem {
    /// Creates a plugin reading the system wall clock for timer-interval progress bars.
    #[inline]
    pub const fn new() -> Self {
        Self { fixed_now_s: None }
    }

    /// Creates a plugin pinned to `epoch_s` for deterministic rendering and tests.
    #[inline]
    pub const fn with_fixed_now(epoch_s: i64) -> Self {
        Self {
            fixed_now_s: Some(epoch_s),
        }
    }

    #[inline]
    fn current_epoch_s(&self) -> i64 {
        if let Some(fixed) = self.fixed_now_s {
            return fixed;
        }
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64)
    }
}

impl SkiaTableSystem for ProgressSkiaSystem {
    fn slot(&self) -> TableSlot {
        Progress::slot()
    }

    fn composites_src_over(&self) -> bool {
        true
    }

    fn is_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        store
            .try_row::<Progress>(node)
            .is_some_and(|row| row.has_timer_interval())
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let Some(row) = store.try_row::<Progress>(node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }
        let fg = row.tint().unwrap_or_else(|| target.inherited_text_color());
        let fg_color = Color::from_argb(fg.a(), fg.r(), fg.g(), fg.b());
        let bg_alpha = ((u16::from(fg.a()) * 51 + 127) / 255).max(24) as u8;
        let bg_color = Color::from_argb(bg_alpha, fg.r(), fg.g(), fg.b());

        let bar_h = if h <= 12.0 { h } else { 8.0 };
        let top = (h - bar_h) * 0.5;
        let rad = bar_h * 0.5;
        let track = RRect::new_rect_xy(Rect::from_xywh(0.0, top, w, bar_h), rad, rad);

        let canvas = target.canvas();
        let mut paint = Paint::default();
        paint
            .set_anti_alias(true)
            .set_style(PaintStyle::Fill)
            .set_color(bg_color);
        canvas.draw_rrect(track, &paint);

        let segment = match row.fraction_at(self.current_epoch_s()) {
            Some(frac) if frac > 0.0 => Some((0.0, w * frac)),
            Some(_) => None,
            None => Some((w * 0.325, w * 0.35)),
        };

        if let Some((seg_x, seg_w)) = segment {
            paint.set_color(fg_color);
            canvas.save();
            canvas.clip_rrect(track, ClipOp::Intersect, true);
            canvas.draw_rrect(
                RRect::new_rect_xy(Rect::from_xywh(seg_x, top, seg_w, bar_h), rad, rad),
                &paint,
            );
            canvas.restore();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer};
    use nve_store::{ChangeSet, Rgba};

    nve_test_support::install_counting_allocator!();

    #[test]
    fn progress_bar_paints_determinate_and_indeterminate_with_zero_allocs() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let det = tx.create();
        let indet = tx.create();
        tx.edit::<Progress>(det)
            .value(50.0)
            .total(100.0)
            .tint(Some(Rgba::rgb(0, 122, 255)));
        tx.edit::<Progress>(indet)
            .indeterminate(true)
            .tint(Some(Rgba::rgb(255, 149, 0)));
        tx.set_children(NodeId::ROOT, &[det, indet]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let sys = ProgressSkiaSystem::with_fixed_now(1000);
        let mut surf = CpuSkiaSurface::new_with_scale(100, 10, 1.0).expect("cpu surface");
        surf.canvas().clear(Color::BLACK);
        let target = PluginCanvas::new(surf.canvas(), 100.0, 10.0, Rgba::WHITE);
        let (ok, allocs) = nve_test_support::count_allocs(|| sys.paint(&store, det, &target));
        assert!(ok);
        assert_eq!(allocs, 0, "determinate progress paint must be 0-alloc");
        let mut buf = PixelBuffer::new(100, 10);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        assert!(buf.get_rgb(25, 5).expect("left").2 > 200);
        assert!(buf.get_rgb(75, 5).expect("right").2 < 80);

        surf.canvas().clear(Color::BLACK);
        let target2 = PluginCanvas::new(surf.canvas(), 100.0, 10.0, Rgba::WHITE);
        let (ok2, allocs2) = nve_test_support::count_allocs(|| sys.paint(&store, indet, &target2));
        assert!(ok2);
        assert_eq!(allocs2, 0, "indeterminate progress paint must be 0-alloc");
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        assert!(buf.get_rgb(50, 5).expect("center").0 > 200);
        assert!(buf.get_rgb(10, 5).expect("left edge").0 < 80);
    }

    #[test]
    fn progress_skia_counts_down_and_flags_time_varying_for_timer_intervals() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let static_bar = tx.create();
        let timer_bar = tx.create();
        tx.edit::<Progress>(static_bar).value(25.0).total(100.0);
        tx.edit::<Progress>(timer_bar)
            .timer_start_s(1000)
            .timer_end_s(1100)
            .counts_down(true)
            .tint(Some(Rgba::rgb(0, 200, 0)));
        tx.set_children(NodeId::ROOT, &[static_bar, timer_bar]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let sys = ProgressSkiaSystem::with_fixed_now(1025);
        assert!(!sys.is_time_varying(&store, static_bar));
        assert!(sys.is_time_varying(&store, timer_bar));

        // At 25% elapsed with counts_down = true, 75% of the bar is filled.
        let mut surf = CpuSkiaSurface::new_with_scale(100, 10, 1.0).expect("cpu surface");
        surf.canvas().clear(Color::BLACK);
        let target = PluginCanvas::new(surf.canvas(), 100.0, 10.0, Rgba::WHITE);
        let (ok, allocs) = nve_test_support::count_allocs(|| sys.paint(&store, timer_bar, &target));
        assert!(ok);
        assert_eq!(allocs, 0);
        let mut buf = PixelBuffer::new(100, 10);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        assert!(buf.get_rgb(65, 5).expect("65% filled").1 > 180);
        assert!(buf.get_rgb(90, 5).expect("90% track").1 < 80);
    }
}
