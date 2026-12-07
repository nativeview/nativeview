//! Skia `SkiaTableSystem` adapter for `nativeview-blur` (`nv.blur_surface`).
//!
//! Draws live Gaussian backdrop blur directly onto the active Skia canvas in
//! [`SkiaPaintPhase::BeforeBackground`] via `SaveLayerRec::backdrop` + `image_filters::blur`,
//! respecting circular `Visual::border_radius`, [`CornerCurve::Continuous`] squircles, and
//! group `Visual::opacity`, then applies any optional translucent [`BlurSurface::tint`] inside
//! the clipped layer while leaving the node's own background, borders, and foreground children
//! sharp on top.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use nativeview_backend_skia::{
    DirectPaintCtx, DirectPluginCache, MemoryPressureLevel, PluginCanvas, SkiaPaintPhase,
    SkiaTableSystem,
};
use nativeview_blur::BlurSurface;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::clip::{PathVerb, emit_continuous_rrect};
use nativeview_tables::tables::{CornerCurve, Visual};
use skia_safe::canvas::SaveLayerRec;
use skia_safe::{
    ClipOp, Color, ImageFilter, Paint, PaintStyle, PathBuilder, RRect, Rect, TileMode,
    image_filters,
};

const MAX_CACHED_FILTERS: usize = 8;

/// Fixed-capacity per-presenter cache of [`ImageFilter`] handles keyed by `sigma.to_bits()`.
///
/// Holds no GPU textures and requires zero Rust heap allocations on cache hit or miss.
struct BlurFilterCache {
    keys: [u32; MAX_CACHED_FILTERS],
    filters: [Option<ImageFilter>; MAX_CACHED_FILTERS],
    len: usize,
    next_evict: usize,
}

impl Default for BlurFilterCache {
    fn default() -> Self {
        Self {
            keys: [0; MAX_CACHED_FILTERS],
            filters: [const { None }; MAX_CACHED_FILTERS],
            len: 0,
            next_evict: 0,
        }
    }
}

impl BlurFilterCache {
    #[inline]
    fn get_or_insert(&mut self, sigma: f32) -> Option<ImageFilter> {
        let key = sigma.to_bits();
        for i in 0..self.len {
            if self.keys[i] == key {
                return self.filters[i].clone();
            }
        }
        let filter = image_filters::blur((sigma, sigma), TileMode::Clamp, None, None)?;
        let slot = if self.len < MAX_CACHED_FILTERS {
            let idx = self.len;
            self.len += 1;
            idx
        } else {
            let idx = self.next_evict;
            self.next_evict = (idx + 1) % MAX_CACHED_FILTERS;
            idx
        };
        self.keys[slot] = key;
        self.filters[slot] = Some(filter.clone());
        Some(filter)
    }
}

impl DirectPluginCache for BlurFilterCache {
    fn evict_gpu(&mut self) {
        // `SkImageFilter` is a pure immutable DAG node with no Ganesh GPU textures.
    }

    fn trim_memory(&mut self, level: MemoryPressureLevel) {
        if matches!(
            level,
            MemoryPressureLevel::Background | MemoryPressureLevel::Critical
        ) {
            self.clear();
        }
    }

    fn clear(&mut self) {
        for i in 0..self.len {
            self.filters[i] = None;
            self.keys[i] = 0;
        }
        self.len = 0;
        self.next_evict = 0;
    }
}

/// Direct-paint [`SkiaTableSystem`] for [`BlurSurface`] (`nv.blur_surface`).
#[derive(Debug, Default, Clone, Copy)]
pub struct BlurSkiaSystem;

impl BlurSkiaSystem {
    /// Creates a new stateless [`BlurSkiaSystem`] instance.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl SkiaTableSystem for BlurSkiaSystem {
    fn slot(&self) -> TableSlot {
        BlurSurface::slot()
    }

    fn paint_phase(&self) -> SkiaPaintPhase {
        SkiaPaintPhase::BeforeBackground
    }

    fn paints_directly(&self) -> bool {
        true
    }

    fn composites_src_over(&self) -> bool {
        true
    }

    fn watched_slots(&self) -> TableSet {
        TableSet(Visual::slot().bit())
    }

    fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
        false
    }

    fn draw_direct(&self, store: &NodeStore, node: NodeId, ctx: &mut DirectPaintCtx<'_>) {
        let Some(row) = store.try_row::<BlurSurface>(node) else {
            return;
        };
        let rect = ctx.rect();
        if !rect.x.is_finite()
            || !rect.y.is_finite()
            || !rect.width.is_finite()
            || !rect.height.is_finite()
            || rect.width <= 0.0
            || rect.height <= 0.0
        {
            return;
        }

        let sigma = row.material().blur_radius_px(row.intensity());
        let tint = row.tint().filter(|c| c.a() > 0);
        if sigma <= 0.0 && tint.is_none() {
            return;
        }

        let filter = if sigma > 0.0 {
            ctx.with_cache(|cache: &mut BlurFilterCache, _gpu| cache.get_or_insert(sigma))
        } else {
            None
        };
        if filter.is_none() && tint.is_none() {
            return;
        }

        let sk_rect = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
        let raw_radius = ctx.radius();
        let radius = if raw_radius.is_finite() && raw_radius > 0.0 {
            raw_radius.min(rect.width * 0.5).min(rect.height * 0.5)
        } else {
            0.0
        };
        let curve = store
            .try_row::<Visual>(node)
            .map_or(CornerCurve::Circular, |v| v.corner_curve());

        let canvas = ctx.target();
        canvas.save();
        if radius > 0.0 {
            if curve == CornerCurve::Continuous {
                let mut pb = PathBuilder::new();
                emit_continuous_rrect(
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    radius,
                    |verb| match verb {
                        PathVerb::MoveTo(x, y) => {
                            pb.move_to((x, y));
                        }
                        PathVerb::LineTo(x, y) => {
                            pb.line_to((x, y));
                        }
                        PathVerb::CubicTo {
                            c1x,
                            c1y,
                            c2x,
                            c2y,
                            x,
                            y,
                        } => {
                            pb.cubic_to((c1x, c1y), (c2x, c2y), (x, y));
                        }
                        PathVerb::Close => {
                            pb.close();
                        }
                    },
                );
                let path = pb.detach();
                canvas.clip_path(&path, ClipOp::Intersect, true);
            } else {
                let rrect = RRect::new_rect_xy(sk_rect, radius, radius);
                canvas.clip_rrect(rrect, ClipOp::Intersect, true);
            }
        } else {
            canvas.clip_rect(sk_rect, ClipOp::Intersect, true);
        }

        let opacity = ctx.opacity();
        if opacity <= 0.001 {
            canvas.restore();
            return;
        }
        if let Some(ref f) = filter {
            let mut layer_paint = Paint::default();
            if opacity < 0.999 {
                layer_paint.set_alpha_f(opacity);
            }
            let rec = if opacity < 0.999 {
                SaveLayerRec::default()
                    .bounds(&sk_rect)
                    .paint(&layer_paint)
                    .backdrop(f)
            } else {
                SaveLayerRec::default().bounds(&sk_rect).backdrop(f)
            };
            canvas.save_layer(&rec);
            if let Some(t) = tint {
                let mut paint = Paint::default();
                paint
                    .set_anti_alias(false)
                    .set_style(PaintStyle::Fill)
                    .set_color(Color::from_argb(t.a(), t.r(), t.g(), t.b()));
                canvas.draw_rect(sk_rect, &paint);
            }
            canvas.restore();
        } else if let Some(t) = tint {
            let eff_a = ((f32::from(t.a()) * opacity).round() as u32).min(255) as u8;
            if eff_a > 0 {
                let mut paint = Paint::default();
                paint
                    .set_anti_alias(false)
                    .set_style(PaintStyle::Fill)
                    .set_color(Color::from_argb(eff_a, t.r(), t.g(), t.b()));
                canvas.draw_rect(sk_rect, &paint);
            }
        }

        canvas.restore();
    }
}

#[cfg(test)]
mod tests;
