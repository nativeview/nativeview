//! Skia adapter for `nativeview-progress` (`SkiaTableSystem`).
//!
//! Paints a rounded track + filled progress bar (or centered indeterminate capsule) directly onto
//! a Skia `Canvas` with zero heap allocations on the paint hot path, deferring when visual
//! children exist and letting the compositor apply `Visual::opacity` once on `effect_node`.

#![warn(missing_docs)]

use nativeview_backend_skia::{PluginCanvas, SkiaTableRegistry, SkiaTableSystem};
use nativeview_progress::Progress;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, Typography, Visual, has_visual_children};
use skia_safe::{ClipOp, Color, Paint, PaintStyle, RRect, Rect};

/// [`SkiaTableSystem`] plugin painting [`Progress`] (`nv.progress`) bars natively via Skia.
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
    #[inline]
    fn slot(&self) -> TableSlot {
        Progress::slot()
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
    fn may_be_time_varying(&self) -> bool {
        true
    }

    #[inline]
    fn is_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        store
            .try_row::<Progress>(node)
            .is_some_and(|row| row.has_timer_interval())
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Visual::slot().bit() | Typography::slot().bit() | Layout::slot().bit())
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Progress>(node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }
        // Compositor applies `Visual::opacity()` on `effect_node`; paint full-alpha tint/ink here.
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

/// Registers [`ProgressSkiaSystem`] on `registry`.
pub fn register(registry: &mut SkiaTableRegistry) {
    registry.register(ProgressSkiaSystem::new());
}

#[cfg(test)]
mod tests;
