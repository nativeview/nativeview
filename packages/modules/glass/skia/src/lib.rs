//! Skia `SkiaTableSystem` adapter for `nativeview-glass` (`nv.glass`).
//!
//! Renders Liquid Glass directly onto the live Skia canvas in [`SkiaPaintPhase::BeforeBackground`]
//! using an **O(1) shared 3-level Dual-Kawase backdrop blur pyramid** (rebuilt at most once per
//! dirty frame/layer via `Surface::image_snapshot`, 0 Hz at rest, 0 Rust heap allocations on warm
//! frames):
//! - Downsamples the live backdrop once into reusable `1/2`, `1/4`, and `1/8` surfaces using a
//!   5-tap Dual-Kawase SkSL kernel (`DUAL_KAWASE_DOWN_SKSL`).
//! - Every glass surface in the layer samples the matching pyramid level directly (no per-node
//!   `save_layer` or full-resolution Gaussian blur) through an analytical rounded-rect / G2
//!   superellipse SDF with polynomial smooth-union (`smin`) shape merging across up to 8 siblings.
//! - Applies analytical SDF-gradient lens refraction + RGB chromatic edge dispersion, backdrop
//!   saturation boost, luminance lift, variant body wash + optional tint, and dual opposing
//!   directional specular rim highlights (key `-π/4` + fill `+3π/4`).
//! - Falls back cleanly to `SaveLayerRec::backdrop` when painting into a recording canvas without
//!   a backing `Surface` (e.g. `PictureRecorder`).

#![warn(missing_docs)]

mod pyramid;
mod shaders;
#[cfg(test)]
mod tests;

use nativeview_backend_skia::{
    CompositorTableSystem, DirectPaintCtx, DirectPluginCache, MemoryPressureLevel, PluginCanvas,
    SkiaPaintPhase, SkiaTableSystem,
};
use nativeview_glass::{
    resolve_glass_corner_radius, sanitize_merge_spacing, Glass, GlassVariant,
    GLASS_FLAG_CONTINUOUS_CORNERS, GLASS_FLAG_INTERACTIVE, GLASS_MAX_MERGED_SIBLINGS,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{CornerCurve, Layout, Visual};
use skia_safe::canvas::SaveLayerRec;
use skia_safe::runtime_effect::RuntimeShaderBuilder;
use skia_safe::{image_filters, BlendMode, ClipOp, ImageFilter, Paint, Rect, RuntimeEffect, TileMode};

use crate::pyramid::BackdropBlurPyramid;
use crate::shaders::{DUAL_KAWASE_DOWN_SKSL, LIQUID_GLASS_BACKDROP_SKSL, LIQUID_GLASS_PYRAMID_SKSL};

const MAX_CACHED_BLURS: usize = 8;
const MAX_TRACKED_SHAPES: usize = 32;
const MAX_PAINTED_GROUPS: usize = 16;

#[derive(Clone, Copy, Default)]
struct TrackedGlassShape {
    node: NodeId,
    group_key: u64,
    cx: f32,
    cy: f32,
    hw: f32,
    hh: f32,
    radius: f32,
}

/// Fixed-capacity per-presenter cache holding compiled SkSL [`RuntimeEffect`]s, the shared O(1)
/// [`BackdropBlurPyramid`], fallback Gaussian blur filters, and double-buffered merge-group
/// sibling shapes (0 Rust heap allocations on warm frames).
struct GlassSkiaCache {
    down_effect: Option<RuntimeEffect>,
    pyramid_effect: Option<RuntimeEffect>,
    backdrop_effect: Option<RuntimeEffect>,
    effects_tried: bool,
    pyramid: BackdropBlurPyramid,
    blur_keys: [u32; MAX_CACHED_BLURS],
    blurs: [Option<ImageFilter>; MAX_CACHED_BLURS],
    blur_len: usize,
    blur_evict: usize,
    prev_shapes: [TrackedGlassShape; MAX_TRACKED_SHAPES],
    prev_len: usize,
    curr_shapes: [TrackedGlassShape; MAX_TRACKED_SHAPES],
    curr_len: usize,
    painted_groups: [u64; MAX_PAINTED_GROUPS],
    painted_groups_len: usize,
}

impl Default for GlassSkiaCache {
    fn default() -> Self {
        Self {
            down_effect: None,
            pyramid_effect: None,
            backdrop_effect: None,
            effects_tried: false,
            pyramid: BackdropBlurPyramid::default(),
            blur_keys: [0; MAX_CACHED_BLURS],
            blurs: [const { None }; MAX_CACHED_BLURS],
            blur_len: 0,
            blur_evict: 0,
            prev_shapes: [TrackedGlassShape::default(); MAX_TRACKED_SHAPES],
            prev_len: 0,
            curr_shapes: [TrackedGlassShape::default(); MAX_TRACKED_SHAPES],
            curr_len: 0,
            painted_groups: [0; MAX_PAINTED_GROUPS],
            painted_groups_len: 0,
        }
    }
}

impl GlassSkiaCache {
    #[inline]
    fn ensure_effects(&mut self) {
        if !self.effects_tried {
            self.effects_tried = true;
            self.down_effect = RuntimeEffect::make_for_shader(DUAL_KAWASE_DOWN_SKSL, None).ok();
            self.pyramid_effect =
                RuntimeEffect::make_for_shader(LIQUID_GLASS_PYRAMID_SKSL, None).ok();
            self.backdrop_effect =
                RuntimeEffect::make_for_shader(LIQUID_GLASS_BACKDROP_SKSL, None).ok();
        }
    }

    #[inline]
    fn blur_filter(&mut self, sigma: f32) -> Option<ImageFilter> {
        if sigma <= 0.01 {
            return None;
        }
        let key = sigma.to_bits();
        for i in 0..self.blur_len {
            if self.blur_keys[i] == key {
                return self.blurs[i].clone();
            }
        }
        let filter = image_filters::blur((sigma, sigma), TileMode::Clamp, None, None)?;
        let slot = if self.blur_len < MAX_CACHED_BLURS {
            let idx = self.blur_len;
            self.blur_len += 1;
            idx
        } else {
            let idx = self.blur_evict;
            self.blur_evict = (idx + 1) % MAX_CACHED_BLURS;
            idx
        };
        self.blur_keys[slot] = key;
        self.blurs[slot] = Some(filter.clone());
        Some(filter)
    }

    fn record_shape(&mut self, shape: TrackedGlassShape) {
        if self.curr_shapes[..self.curr_len]
            .iter()
            .any(|s| s.node == shape.node)
        {
            self.prev_shapes[..self.curr_len].copy_from_slice(&self.curr_shapes[..self.curr_len]);
            self.prev_len = self.curr_len;
            self.curr_len = 0;
            self.painted_groups_len = 0;
            self.pyramid.begin_frame();
        }
        if self.curr_len < MAX_TRACKED_SHAPES {
            self.curr_shapes[self.curr_len] = shape;
            self.curr_len += 1;
        }
    }

    #[inline]
    fn is_group_painted(&self, group_key: u64) -> bool {
        group_key != 0 && self.painted_groups[..self.painted_groups_len].contains(&group_key)
    }

    #[inline]
    fn mark_group_painted(&mut self, group_key: u64) {
        if group_key != 0
            && !self.is_group_painted(group_key)
            && self.painted_groups_len < MAX_PAINTED_GROUPS
        {
            self.painted_groups[self.painted_groups_len] = group_key;
            self.painted_groups_len += 1;
        }
    }

    /// Collects completed previous-frame siblings in `group_key` so the first member visited in a
    /// frame renders the entire merged smooth-union silhouette in one seamless pass over their
    /// union bounds without clip seams or double-blending.
    fn collect_siblings(
        &self,
        self_node: NodeId,
        group_key: u64,
        out_rects: &mut [[f32; 4]; GLASS_MAX_MERGED_SIBLINGS],
        out_radii: &mut [f32; GLASS_MAX_MERGED_SIBLINGS],
    ) -> usize {
        if group_key == 0 {
            return 0;
        }
        let mut count = 0usize;
        let mut seen = [NodeId::ROOT; GLASS_MAX_MERGED_SIBLINGS];
        for s in &self.prev_shapes[..self.prev_len] {
            if s.group_key != group_key || s.node == self_node {
                continue;
            }
            if seen[..count].contains(&s.node) {
                continue;
            }
            if count == GLASS_MAX_MERGED_SIBLINGS {
                return count;
            }
            seen[count] = s.node;
            out_rects[count] = [s.cx, s.cy, s.hw, s.hh];
            out_radii[count] = s.radius;
            count += 1;
        }
        count
    }
}

impl DirectPluginCache for GlassSkiaCache {
    fn evict_gpu(&mut self) {
        // Release GPU-backed mip surfaces and snapshots before DirectContext teardown.
        self.pyramid.clear();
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
        self.pyramid.clear();
        for i in 0..self.blur_len {
            self.blurs[i] = None;
            self.blur_keys[i] = 0;
        }
        self.blur_len = 0;
        self.blur_evict = 0;
        self.prev_len = 0;
        self.curr_len = 0;
        self.painted_groups_len = 0;
    }
}

fn resolve_merge_group(
    store: &NodeStore,
    node: NodeId,
    explicit_group: u32,
    own_spacing: f32,
) -> (u64, f32) {
    if explicit_group != 0 {
        return (
            u64::from(explicit_group) | (1u64 << 32),
            sanitize_merge_spacing(own_spacing),
        );
    }
    let mut cur = store.parent(node);
    let mut hops = 0u8;
    while let Some(p) = cur {
        if hops >= 16 {
            break;
        }
        hops += 1;
        if let Some(row) = store.try_row::<Glass>(p)
            && row.variant() == GlassVariant::Container
        {
            let g = row.merge_group();
            let key = if g != 0 {
                u64::from(g) | (1u64 << 32)
            } else {
                u64::from(p.raw()) | (2u64 << 32)
            };
            return (key, sanitize_merge_spacing(row.merge_spacing()));
        }
        let next = store.parent(p);
        if next == Some(p) {
            break;
        }
        cur = next;
    }
    (0, 0.0)
}

#[allow(clippy::too_many_arguments)]
fn set_glass_uniforms(
    builder: &mut RuntimeShaderBuilder,
    rect: [f32; 4],
    params: [f32; 4],
    optics: [f32; 4],
    tint: [f32; 4],
    merge: [f32; 4],
    sib_rects: &[[f32; 4]; GLASS_MAX_MERGED_SIBLINGS],
    sib_radii: &[f32; GLASS_MAX_MERGED_SIBLINGS],
) {
    let _ = builder.set_uniform_float("uRect", &rect);
    let _ = builder.set_uniform_float("uParams", &params);
    let _ = builder.set_uniform_float("uOptics", &optics);
    let _ = builder.set_uniform_float("uTint", &tint);
    let _ = builder.set_uniform_float("uMerge", &merge);
    const SIB_NAMES: [&str; 8] = [
        "uSib0", "uSib1", "uSib2", "uSib3", "uSib4", "uSib5", "uSib6", "uSib7",
    ];
    for i in 0..GLASS_MAX_MERGED_SIBLINGS {
        let _ = builder.set_uniform_float(SIB_NAMES[i], &sib_rects[i]);
    }
    let _ = builder.set_uniform_float("uSibR0", &sib_radii[0..4]);
    let _ = builder.set_uniform_float("uSibR1", &sib_radii[4..8]);
}

/// Direct-paint [`SkiaTableSystem`] rendering [`Glass`] (`nv.glass`) via an O(1) shared
/// Dual-Kawase backdrop blur pyramid + SkSL lens refraction, chromatic dispersion, saturation,
/// specular rim, and smooth-union sibling merging (0 Hz at rest, 0 Rust heap allocs warm).
#[derive(Debug, Default, Clone, Copy)]
pub struct GlassSkiaSystem;

impl GlassSkiaSystem {
    /// Creates a new stateless [`GlassSkiaSystem`] instance.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl CompositorTableSystem for GlassSkiaSystem {
    fn slot(&self) -> TableSlot {
        Glass::slot()
    }

    fn paint_phase(&self) -> SkiaPaintPhase {
        SkiaPaintPhase::BeforeBackground
    }

    fn watched_slots(&self) -> TableSet {
        TableSet(Visual::slot().bit() | Layout::slot().bit())
    }
}

impl SkiaTableSystem for GlassSkiaSystem {
    fn paints_directly(&self) -> bool {
        true
    }

    fn composites_src_over(&self) -> bool {
        true
    }

    fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
        false
    }

    fn draw_direct(&self, store: &NodeStore, node: NodeId, ctx: &mut DirectPaintCtx<'_>) {
        let Some(row) = store.try_row::<Glass>(node) else {
            return;
        };
        let variant = row.variant();
        if variant.is_container() {
            return;
        }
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
        let opacity = ctx.opacity();
        if opacity <= 0.001 {
            return;
        }

        let flags = row.glass_flags().bits();
        let interactive = (flags & GLASS_FLAG_INTERACTIVE) != 0;
        let optics = variant.resolve_optics(row.refraction(), row.specular(), interactive);
        let radius =
            resolve_glass_corner_radius(row.corner_radius(), ctx.radius(), rect.width, rect.height);
        let visual_cont = store
            .try_row::<Visual>(node)
            .is_some_and(|v| v.corner_curve() == CornerCurve::Continuous);
        let continuous = visual_cont || (flags & GLASS_FLAG_CONTINUOUS_CORNERS) != 0;
        let tint = variant.effective_tint(row.tint());
        let (group_key, merge_k) =
            resolve_merge_group(store, node, row.merge_group(), row.merge_spacing());

        let shape = TrackedGlassShape {
            node,
            group_key,
            cx: rect.x + rect.width * 0.5,
            cy: rect.y + rect.height * 0.5,
            hw: rect.width * 0.5,
            hh: rect.height * 0.5,
            radius,
        };

        let mut sib_rects = [[0.0f32; 4]; GLASS_MAX_MERGED_SIBLINGS];
        let mut sib_radii = [0.0f32; GLASS_MAX_MERGED_SIBLINGS];

        let rect_u = [rect.x, rect.y, rect.width, rect.height];
        let params_u = [
            radius,
            if continuous { 1.0 } else { 0.0 },
            optics.displacement_px,
            optics.specular,
        ];
        let optics_u = [
            optics.saturation,
            optics.brightness,
            optics.base_tint_alpha,
            optics.chromatic_aberration,
        ];
        let tint_u = match tint {
            Some(c) => [
                f32::from(c.r()) / 255.0,
                f32::from(c.g()) / 255.0,
                f32::from(c.b()) / 255.0,
                f32::from(c.a()) / 255.0,
            ],
            None => [0.0; 4],
        };

        let canvas = ctx.target();
        let context_tag = ctx.context_tag();
        let scale_factor = ctx.scale_factor().max(0.5);
        let local_to_device = canvas.local_to_device_as_3x3();

        // SAFETY: `canvas.surface()` calls `SkSafeRef` via `Surface::from_unshared_ptr`, and the
        // temporary `Surface` handle is dropped before `draw_direct` returns.
        let mut live_surface = unsafe { canvas.surface() };

        let (skip_draw, pyramid_filter, fallback_effect, fallback_blur, sib_count) =
            ctx.with_cache(|cache: &mut GlassSkiaCache, _gpu| {
                cache.ensure_effects();
                cache.record_shape(shape);
                if cache.is_group_painted(group_key) {
                    return (true, None, None, None, 0);
                }
                let n = cache.collect_siblings(node, group_key, &mut sib_rects, &mut sib_radii);
                if n > 0 {
                    cache.mark_group_painted(group_key);
                }
                let merge_u = [
                    n as f32,
                    if n > 0 { merge_k } else { 0.0 },
                    opacity,
                    if interactive { 1.0 } else { 0.0 },
                ];

                if let (Some(surf), Some(down_eff), Some(pyr_eff)) = (
                    live_surface.as_mut(),
                    cache.down_effect.as_ref(),
                    cache.pyramid_effect.as_ref(),
                ) && cache
                    .pyramid
                    .sync_from_surface(canvas, surf, down_eff, context_tag)
                {
                    let lvl = cache.pyramid.select_level(optics.blur_sigma * scale_factor);
                    if let Some(mip_filter) =
                        cache.pyramid.level_image_filter(lvl, &local_to_device)
                    {
                        let mut builder = RuntimeShaderBuilder::new(pyr_eff.clone());
                        set_glass_uniforms(
                            &mut builder,
                            rect_u,
                            params_u,
                            optics_u,
                            tint_u,
                            merge_u,
                            &sib_rects,
                            &sib_radii,
                        );
                        if let Some(f) =
                            image_filters::runtime_shader(&builder, "uBackdrop", Some(mip_filter))
                        {
                            return (false, Some(f), None, None, n);
                        }
                    }
                }

                (
                    false,
                    None,
                    cache.backdrop_effect.clone(),
                    cache.blur_filter(optics.blur_sigma),
                    n,
                )
            });

        if skip_draw {
            return;
        }

        let mut min_x = rect.x;
        let mut min_y = rect.y;
        let mut max_x = rect.x + rect.width;
        let mut max_y = rect.y + rect.height;
        for sib in &sib_rects[..sib_count] {
            min_x = min_x.min(sib[0] - sib[2]);
            min_y = min_y.min(sib[1] - sib[3]);
            max_x = max_x.max(sib[0] + sib[2]);
            max_y = max_y.max(sib[1] + sib[3]);
        }
        let pad = if sib_count > 0 { 4.0 } else { 1.0 };
        let sk_rect = Rect::from_ltrb(min_x - pad, min_y - pad, max_x + pad, max_y + pad);

        if let Some(filter) = pyramid_filter {
            let mut paint = Paint::default();
            paint.set_blend_mode(BlendMode::SrcOver);
            paint.set_image_filter(filter);
            canvas.save();
            canvas.clip_rect(sk_rect, ClipOp::Intersect, false);
            canvas.draw_rect(sk_rect, &paint);
            canvas.restore();
            if let Some(surf) = live_surface.as_mut() {
                let gen_after = surf.generation_id();
                ctx.with_cache(|cache: &mut GlassSkiaCache, _gpu| {
                    cache.pyramid.after_glass_gen = gen_after;
                });
            }
            return;
        }

        // Recording-canvas fallback (`PictureRecorder`, PDF/SVG) via `SaveLayerRec::backdrop`.
        let Some(effect) = fallback_effect else {
            return;
        };
        let merge_u = [
            sib_count as f32,
            if sib_count > 0 { merge_k } else { 0.0 },
            opacity,
            if interactive { 1.0 } else { 0.0 },
        ];
        let mut builder = RuntimeShaderBuilder::new(effect);
        set_glass_uniforms(
            &mut builder,
            rect_u,
            params_u,
            optics_u,
            tint_u,
            merge_u,
            &sib_rects,
            &sib_radii,
        );
        let Some(filter) = image_filters::runtime_shader(&builder, "uBackdrop", fallback_blur)
        else {
            return;
        };

        canvas.save();
        canvas.clip_rect(sk_rect, ClipOp::Intersect, false);
        let paint = Paint::default();
        let rec = SaveLayerRec::default()
            .bounds(&sk_rect)
            .paint(&paint)
            .backdrop(&filter);
        canvas.save_layer(&rec);
        canvas.restore();
        canvas.restore();
    }
}
