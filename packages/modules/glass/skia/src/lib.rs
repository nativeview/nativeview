//! Skia `SkiaTableSystem` adapter for `nativeview-glass` (`nv.glass`).
//!
//! Renders Liquid Glass directly onto the live Skia canvas in [`SkiaPaintPhase::BeforeBackground`]
//! via a cached SkSL `RuntimeEffect` chained over `image_filters::blur` inside
//! `SaveLayerRec::backdrop`:
//! - Rounded-rect and G2 superellipse SDF with polynomial smooth-union (`smin`) shape merging
//!   across up to 8 sibling glass nodes sharing a `GlassVariant::Container` or `merge_group`.
//! - Analytical SDF-gradient lens refraction with subtle RGB chromatic edge dispersion.
//! - Backdrop saturation boost, luminance lift, variant body wash, and optional explicit tint.
//! - Dual opposing directional specular rim highlights (key `-π/4` + fill `+3π/4`).

#![warn(missing_docs)]

#[cfg(test)]
mod tests;

use nativeview_backend_skia::{
    DirectPaintCtx, DirectPluginCache, MemoryPressureLevel, PluginCanvas, SkiaPaintPhase,
    SkiaTableSystem,
};
use nativeview_glass::{
    resolve_glass_corner_radius, sanitize_merge_spacing, Glass, GlassVariant,
    GLASS_FLAG_CONTINUOUS_CORNERS, GLASS_FLAG_INTERACTIVE, GLASS_MAX_MERGED_SIBLINGS,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{CornerCurve, Layout, Visual};
use skia_safe::canvas::SaveLayerRec;
use skia_safe::runtime_effect::RuntimeShaderBuilder;
use skia_safe::{image_filters, ClipOp, ImageFilter, Paint, Rect, RuntimeEffect, TileMode};

const MAX_CACHED_BLURS: usize = 8;
const MAX_TRACKED_SHAPES: usize = 32;

/// SkSL Liquid Glass refraction, saturation, tint, smooth-union merging, and specular rim shader.
///
/// Evaluated in canvas logical coordinates via `image_filters::runtime_shader` inside
/// `SaveLayerRec::backdrop`. `uBackdrop` receives the clamped Gaussian-blurred backdrop.
const LIQUID_GLASS_SKSL: &str = r#"
uniform shader uBackdrop;
uniform float4 uRect;      // (x, y, w, h)
uniform float4 uParams;    // (radius, continuous, refraction_px, specular)
uniform float4 uOptics;    // (saturation, brightness, base_tint_alpha, chromatic)
uniform float4 uTint;      // (r, g, b, a) in 0..1
uniform float4 uMerge;     // (sib_count, merge_k, opacity, interactive)
uniform float4 uSib0;      // (cx, cy, hw, hh)
uniform float4 uSib1;
uniform float4 uSib2;
uniform float4 uSib3;
uniform float4 uSib4;
uniform float4 uSib5;
uniform float4 uSib6;
uniform float4 uSib7;
uniform float4 uSibR0;     // (r0, r1, r2, r3)
uniform float4 uSibR1;     // (r4, r5, r6, r7)

float sdBox(float2 p, float2 b, float r, float cont) {
    float cr = clamp(r, 0.0, min(b.x, b.y));
    float2 q = abs(p) - (b - float2(cr));
    float2 o = max(q, float2(0.0));
    float outside = cont > 0.5
        ? pow(pow(o.x, 3.6) + pow(o.y, 3.6) + 1e-6, 1.0 / 3.6)
        : length(o);
    return outside + min(max(q.x, q.y), 0.0) - cr;
}

float sminPoly(float a, float b, float k) {
    if (k <= 0.001) return min(a, b);
    float h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
    return mix(b, a, h) - k * h * (1.0 - h);
}

float evalSceneSdf(float2 coord) {
    float2 halfExt = uRect.zw * 0.5;
    float2 center = uRect.xy + halfExt;
    float d = sdBox(coord - center, halfExt, uParams.x, uParams.y);
    float k = uMerge.y;
    int count = int(uMerge.x + 0.5);
    if (count > 0) d = sminPoly(d, sdBox(coord - uSib0.xy, uSib0.zw, uSibR0.x, uParams.y), k);
    if (count > 1) d = sminPoly(d, sdBox(coord - uSib1.xy, uSib1.zw, uSibR0.y, uParams.y), k);
    if (count > 2) d = sminPoly(d, sdBox(coord - uSib2.xy, uSib2.zw, uSibR0.z, uParams.y), k);
    if (count > 3) d = sminPoly(d, sdBox(coord - uSib3.xy, uSib3.zw, uSibR0.w, uParams.y), k);
    if (count > 4) d = sminPoly(d, sdBox(coord - uSib4.xy, uSib4.zw, uSibR1.x, uParams.y), k);
    if (count > 5) d = sminPoly(d, sdBox(coord - uSib5.xy, uSib5.zw, uSibR1.y, uParams.y), k);
    if (count > 6) d = sminPoly(d, sdBox(coord - uSib6.xy, uSib6.zw, uSibR1.z, uParams.y), k);
    if (count > 7) d = sminPoly(d, sdBox(coord - uSib7.xy, uSib7.zw, uSibR1.w, uParams.y), k);
    return d;
}

half4 main(float2 coord) {
    half4 orig = uBackdrop.eval(coord);
    float d = evalSceneSdf(coord);
    float cov = smoothstep(0.75, -0.75, d);
    if (cov <= 0.001) {
        return orig;
    }

    // Analytical SDF outward normal for lens refraction & directional specular rim.
    float eps = 0.85;
    float gx = evalSceneSdf(coord + float2(eps, 0.0)) - evalSceneSdf(coord - float2(eps, 0.0));
    float gy = evalSceneSdf(coord + float2(0.0, eps)) - evalSceneSdf(coord - float2(0.0, eps));
    float glen = max(length(float2(gx, gy)), 1e-4);
    float2 normal = float2(gx, gy) / glen;

    float minSide = min(uRect.z, uRect.w);
    float bevel = clamp(18.0, 2.0, minSide * 0.48);
    float edgeT = clamp(1.0 - (-d / bevel), 0.0, 1.0);
    float dome = edgeT * edgeT * (3.0 - 2.0 * edgeT);
    float dispPx = dome * uParams.z;
    float2 refractOff = -normal * dispPx;

    // Chromatic RGB dispersion across the curved glass rim.
    float ca = uOptics.w * dome * 6.0;
    half4 sampleR = uBackdrop.eval(coord + refractOff * (1.0 + ca * 0.08));
    half4 sampleG = uBackdrop.eval(coord + refractOff);
    half4 sampleB = uBackdrop.eval(coord + refractOff * (1.0 - ca * 0.08));
    float3 rgb = float3(sampleR.r, sampleG.g, sampleB.b);

    // Saturation boost + subtle luminance lift.
    float luma = dot(rgb, float3(0.2126, 0.7152, 0.0722));
    rgb = mix(float3(luma), rgb, uOptics.x) * uOptics.y;

    // Subtle luminous frost wash + explicit tint blend.
    rgb = mix(rgb, float3(1.0), uOptics.z);
    if (uTint.a > 0.001) {
        rgb = mix(rgb, uTint.rgb, uTint.a);
    }

    // Dual opposing directional specular rim highlights (key -pi/4 top-left, fill +3pi/4 bottom-right).
    float rimBand = smoothstep(-3.2, -0.4, d) * smoothstep(0.6, -0.35, d);
    float innerSheen = smoothstep(-9.0, -0.8, d) * 0.14;
    float2 keyDir = float2(-0.70710678, -0.70710678);
    float2 fillDir = float2(0.70710678, 0.70710678);
    float keyAmt = pow(max(dot(normal, keyDir), 0.0), 1.6) * 0.85;
    float fillAmt = pow(max(dot(normal, fillDir), 0.0), 1.8) * 0.55;
    float rimLight = (rimBand * (0.20 + keyAmt + fillAmt) + innerSheen * (0.35 + 0.65 * keyAmt)) * uParams.w;
    if (uMerge.w > 0.5) {
        rimLight *= 1.15;
    }
    rgb = clamp(rgb + float3(rimLight), 0.0, 1.0);

    half4 glass = half4(half3(rgb), 1.0);
    return mix(orig, glass, half(cov * uMerge.z));
}
"#;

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

/// Fixed-capacity per-presenter cache of the compiled Liquid Glass SkSL [`RuntimeEffect`],
/// Gaussian backdrop blur filters, and double-buffered merge-group sibling shapes (0 heap allocs
/// on steady frames).
struct GlassSkiaCache {
    effect: Option<RuntimeEffect>,
    effect_tried: bool,
    blur_keys: [u32; MAX_CACHED_BLURS],
    blurs: [Option<ImageFilter>; MAX_CACHED_BLURS],
    blur_len: usize,
    blur_evict: usize,
    prev_shapes: [TrackedGlassShape; MAX_TRACKED_SHAPES],
    prev_len: usize,
    curr_shapes: [TrackedGlassShape; MAX_TRACKED_SHAPES],
    curr_len: usize,
}

impl Default for GlassSkiaCache {
    fn default() -> Self {
        Self {
            effect: None,
            effect_tried: false,
            blur_keys: [0; MAX_CACHED_BLURS],
            blurs: [const { None }; MAX_CACHED_BLURS],
            blur_len: 0,
            blur_evict: 0,
            prev_shapes: [TrackedGlassShape::default(); MAX_TRACKED_SHAPES],
            prev_len: 0,
            curr_shapes: [TrackedGlassShape::default(); MAX_TRACKED_SHAPES],
            curr_len: 0,
        }
    }
}

impl GlassSkiaCache {
    #[inline]
    fn runtime_effect(&mut self) -> Option<RuntimeEffect> {
        if !self.effect_tried {
            self.effect_tried = true;
            self.effect = RuntimeEffect::make_for_shader(LIQUID_GLASS_SKSL, None).ok();
        }
        self.effect.clone()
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

    /// Rotates current-frame recorded shapes into `prev_shapes` when a node repeats (new frame).
    fn record_shape(&mut self, shape: TrackedGlassShape) {
        if self.curr_shapes[..self.curr_len]
            .iter()
            .any(|s| s.node == shape.node)
        {
            self.prev_shapes[..self.curr_len].copy_from_slice(&self.curr_shapes[..self.curr_len]);
            self.prev_len = self.curr_len;
            self.curr_len = 0;
        }
        if self.curr_len < MAX_TRACKED_SHAPES {
            self.curr_shapes[self.curr_len] = shape;
            self.curr_len += 1;
        }
    }

    /// Collects up to 8 sibling shapes in `group_key` (excluding `self_node`) into stack arrays.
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
        for src in [
            &self.curr_shapes[..self.curr_len],
            &self.prev_shapes[..self.prev_len],
        ] {
            for s in src {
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
        }
        count
    }
}

impl DirectPluginCache for GlassSkiaCache {
    fn evict_gpu(&mut self) {}

    fn trim_memory(&mut self, level: MemoryPressureLevel) {
        if matches!(
            level,
            MemoryPressureLevel::Background | MemoryPressureLevel::Critical
        ) {
            self.clear();
        }
    }

    fn clear(&mut self) {
        for i in 0..self.blur_len {
            self.blurs[i] = None;
            self.blur_keys[i] = 0;
        }
        self.blur_len = 0;
        self.blur_evict = 0;
        self.prev_len = 0;
        self.curr_len = 0;
    }
}

/// Resolves `(group_key, effective_merge_spacing)` for `node` by checking its explicit
/// `merge_group` and walking ancestors for an enclosing `GlassVariant::Container`.
fn resolve_merge_group(store: &NodeStore, node: NodeId, explicit_group: u32, own_spacing: f32) -> (u64, f32) {
    if explicit_group != 0 {
        return (u64::from(explicit_group) | (1u64 << 32), sanitize_merge_spacing(own_spacing));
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

/// Direct-paint [`SkiaTableSystem`] rendering [`Glass`] (`nv.glass`) via SkSL refraction + blur +
/// saturation + specular rim + smooth-union sibling merging.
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

impl SkiaTableSystem for GlassSkiaSystem {
    fn slot(&self) -> TableSlot {
        Glass::slot()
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
        TableSet(Visual::slot().bit() | Layout::slot().bit())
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

        let flags = row.glass_flags();
        let interactive = (flags & GLASS_FLAG_INTERACTIVE) != 0;
        let optics = variant.resolve_optics(row.refraction(), row.specular(), interactive);
        let radius = resolve_glass_corner_radius(row.corner_radius(), ctx.radius(), rect.width, rect.height);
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

        let (effect_opt, blur_opt, sib_count) = ctx.with_cache(|cache: &mut GlassSkiaCache, _gpu| {
            cache.record_shape(shape);
            let n = cache.collect_siblings(node, group_key, &mut sib_rects, &mut sib_radii);
            (cache.runtime_effect(), cache.blur_filter(optics.blur_sigma), n)
        });

        let Some(effect) = effect_opt else {
            return;
        };

        let mut builder = RuntimeShaderBuilder::new(effect);
        let _ = builder.set_uniform_float("uRect", &[rect.x, rect.y, rect.width, rect.height]);
        let _ = builder.set_uniform_float(
            "uParams",
            &[
                radius,
                if continuous { 1.0 } else { 0.0 },
                optics.displacement_px,
                optics.specular,
            ],
        );
        let _ = builder.set_uniform_float(
            "uOptics",
            &[
                optics.saturation,
                optics.brightness,
                optics.base_tint_alpha,
                optics.chromatic_aberration,
            ],
        );
        let tint_arr = match tint {
            Some(c) => [
                f32::from(c.r()) / 255.0,
                f32::from(c.g()) / 255.0,
                f32::from(c.b()) / 255.0,
                f32::from(c.a()) / 255.0,
            ],
            None => [0.0; 4],
        };
        let _ = builder.set_uniform_float("uTint", &tint_arr);
        let _ = builder.set_uniform_float(
            "uMerge",
            &[
                sib_count as f32,
                if sib_count > 0 { merge_k } else { 0.0 },
                opacity,
                if interactive { 1.0 } else { 0.0 },
            ],
        );
        const SIB_NAMES: [&str; 8] = [
            "uSib0", "uSib1", "uSib2", "uSib3", "uSib4", "uSib5", "uSib6", "uSib7",
        ];
        for i in 0..GLASS_MAX_MERGED_SIBLINGS {
            let _ = builder.set_uniform_float(SIB_NAMES[i], &sib_rects[i]);
        }
        let _ = builder.set_uniform_float("uSibR0", &sib_radii[0..4]);
        let _ = builder.set_uniform_float("uSibR1", &sib_radii[4..8]);

        let Some(filter) = image_filters::runtime_shader(&builder, "uBackdrop", blur_opt) else {
            return;
        };

        // Expand layer bounds slightly when merging with siblings so the smooth-union bridge renders
        // seamlessly between adjacent pills; pixels outside `evalSceneSdf <= 0` return `orig`.
        let pad = if sib_count > 0 { (merge_k * 0.55).min(32.0) } else { 1.0 };
        let sk_rect = Rect::from_xywh(
            rect.x - pad,
            rect.y - pad,
            rect.width + pad * 2.0,
            rect.height + pad * 2.0,
        );

        let canvas = ctx.target();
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
