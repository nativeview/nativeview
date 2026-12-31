//! Skia `Canvas` replay sink for [`super::CompositorScene`], reusing the
//! unified `CosmicTextEngine` `TextBlob` + `SlabLru` caches and GPU `DirectContext`.
//!
//! ## Group Opacity Semantics
//! Skia uses CSS-spec isolated group compositing via `Canvas::save_layer_alpha_f` (deferred until
//! the first actual draw op inside the scope so empty or culled translucent subtrees never allocate
//! an offscreen layer).

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::filter::FilterStages;
use nativeview_tables::BoxShape;
use nativeview_tables::tables::{BlendMode, CornerCurve, FadingEdgeExtents, MaskImage};
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
use skia_safe::gpu::DirectContext;
use skia_safe::{Canvas, FontMgr};

use nativeview_compositor::{
    replay_scene_into, replay_scene_into_clipped, replay_scene_into_filtered, snap_world_rect,
    translate_rect, CompositorScene, LocalPaintOp, ReplayFilter, ReplaySink,
};
use crate::gpu::paragraph_blob::paint_paragraph_cached;
use crate::gpu::renderer_cache::SkiaRendererCaches;
use crate::gpu::skia_graphics::draw_rounded_rect_gradient_curved;
use crate::gpu::skia::borders::{
    draw_border_rrect_styled, draw_border_shape_styled, draw_box_borders, draw_focus_ring,
};
use crate::gpu::skia::shapes::{
    draw_fill_rrect_curved, draw_fill_shape, draw_fill_shape_gradient, draw_shadow_shape,
};
use crate::gpu::skia_primitives::{
    draw_fill_rrect, draw_inset_shadow_cached, draw_shadow_cached, draw_text_cached, FramePaints,
    ShadowDrawParams, TextDrawParams,
};
use crate::text::CosmicTextEngine;

use super::scope_stack::{DeferredScope, ScopeStack};

struct SkiaReplaySink<'a> {
    canvas: &'a Canvas,
    font_mgr: &'a FontMgr,
    text_engine: &'a CosmicTextEngine,
    caches: &'a mut SkiaRendererCaches,
    paints: FramePaints,
    scale: f32,
    context_tag: u32,
    scopes: ScopeStack,
    plugins: Option<crate::gpu::SkiaPluginContext<'a>>,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    direct_context: Option<&'a mut DirectContext>,
}

impl SkiaReplaySink<'_> {
    #[inline]
    fn pop_scope(&mut self) {
        self.scopes.pop(
            self.canvas,
            &mut self.paints.gradient,
            &mut self.caches.grad_scratch,
            &mut self.caches.mask_scratch,
            &mut self.caches.filter_scratch,
        );
    }
}

impl ReplaySink for SkiaReplaySink<'_> {
    /// Defers `Canvas::save_layer_alpha_f` until the first actual draw op inside the scope so
    /// empty or culled translucent subtrees allocate zero offscreen Skia layers.
    #[inline]
    fn push_opacity(&mut self, alpha: f32) {
        let safe = if alpha.is_finite() {
            alpha.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.scopes.push(DeferredScope::Opacity(safe));
    }

    #[inline] fn pop_opacity(&mut self) { self.pop_scope(); }
    #[inline] fn push_blend_mode(&mut self, mode: BlendMode) { self.scopes.push(DeferredScope::BlendMode(mode)); }
    #[inline] fn pop_blend_mode(&mut self) { self.pop_scope(); }
    #[inline] fn push_mask_layer(&mut self, rect: LayoutRect, mask: &MaskImage) { self.scopes.push_mask_layer(rect, mask, &mut self.caches.mask_scratch); }
    #[inline] fn pop_mask_layer(&mut self) { self.pop_scope(); }
    #[inline] fn push_transform(&mut self, matrix: [f32; 6]) { self.scopes.push(DeferredScope::Transform(matrix)); }
    #[inline] fn push_transform_3d(&mut self, matrix: [f32; 16]) { self.scopes.push(DeferredScope::Transform3D(matrix)); }
    #[inline] fn pop_transform(&mut self) { self.pop_scope(); }
    #[inline] fn push_clip(&mut self, rect: LayoutRect, radius: f32) { self.scopes.push(DeferredScope::Clip(rect, radius, CornerCurve::Circular)); }
    #[inline] fn push_clip_curved(&mut self, rect: LayoutRect, radius: f32, curve: CornerCurve) { self.scopes.push(DeferredScope::Clip(rect, radius, curve)); }
    #[inline] fn pop_clip(&mut self) { self.pop_scope(); }
    #[inline] fn push_clip_path(&mut self, rect: LayoutRect, shape: &BoxShape) { self.scopes.push_shape_clip(rect, shape, 0.0); }
    #[inline] fn pop_clip_path(&mut self) { self.pop_scope(); }
    #[inline] fn push_border_shape_clip(&mut self, rect: LayoutRect, shape: &BoxShape, border_width: f32) { self.scopes.push_shape_clip(rect, shape, border_width); }
    #[inline] fn pop_border_shape_clip(&mut self) { self.pop_scope(); }
    #[inline]
    fn push_filter(&mut self, stages: &FilterStages) {
        let paint = crate::gpu::skia::filters::filter_layer_paint_cached(self.caches, stages);
        self.scopes.push_filter(paint, &mut self.caches.filter_scratch);
    }
    #[inline] fn pop_filter(&mut self) { self.pop_scope(); }

    fn paint_backdrop_filter(
        &mut self,
        rect: LayoutRect,
        radius: f32,
        curve: CornerCurve,
        shape: Option<&BoxShape>,
        stages: &FilterStages,
    ) {
        self.scopes
            .paint_backdrop_filter(self.canvas, self.caches, rect, radius, curve, shape, stages);
    }

    #[inline] fn push_fading_edge(&mut self, rect: LayoutRect, edges: FadingEdgeExtents) { self.scopes.push(DeferredScope::FadingEdge(rect, edges)); }
    #[inline] fn pop_fading_edge(&mut self) { self.pop_scope(); }

    fn paint_local_op(
        &mut self,
        scene: &CompositorScene,
        op: LocalPaintOp,
        wx: f32,
        wy: f32,
        width: f32,
        height: f32,
    ) {
        match op {
            LocalPaintOp::PushLocalClip { local_rect, radius, corner_curve } => {
                self.push_clip_curved(translate_rect(local_rect, wx, wy), radius, corner_curve);
                return;
            }
            LocalPaintOp::PopLocalClip => {
                self.pop_clip();
                return;
            }
            LocalPaintOp::Plugin { .. } if self.plugins.is_none() => return,
            LocalPaintOp::FillRoundedRectGradient { gradient_idx, .. }
                if scene.arenas().gradient(gradient_idx).is_none() =>
            {
                return;
            }
            LocalPaintOp::FillShape { shape_idx, .. }
            | LocalPaintOp::StrokeShape { shape_idx, .. }
            | LocalPaintOp::DrawShapeShadow { shape_idx, .. }
                if scene.arenas().shape(shape_idx).is_none() =>
            {
                return;
            }
            LocalPaintOp::FillShapeGradient { shape_idx, gradient_idx, .. }
                if scene.arenas().shape(shape_idx).is_none()
                    || scene.arenas().gradient(gradient_idx).is_none() =>
            {
                return;
            }
            _ => {}
        }

        let before_bg_state = if matches!(
            op,
            LocalPaintOp::Plugin {
                phase: nativeview_compositor::PluginPaintPhase::BeforeBackground,
                ..
            }
        ) {
            self.scopes
                .flush_for_before_background(self.canvas, &self.caches.filter_scratch)
        } else {
            self.scopes
                .flush_to_canvas(self.canvas, &self.caches.filter_scratch);
            None
        };

        match op {
            LocalPaintOp::DrawShadow {
                radius,
                offset_x,
                offset_y,
                blur_radius,
                spread_radius,
                color,
                border_width,
                inset,
                corner_curve,
            } => {
                let shadow = ShadowDrawParams {
                    rect: LayoutRect {
                        x: wx,
                        y: wy,
                        width,
                        height,
                    },
                    radius,
                    offset_x,
                    offset_y,
                    blur_radius,
                    spread_radius,
                    color,
                    corner_curve,
                };
                if inset {
                    draw_inset_shadow_cached(
                        self.canvas,
                        self.caches,
                        &mut self.paints.shadow,
                        &shadow,
                        border_width,
                    );
                } else {
                    draw_shadow_cached(
                        self.canvas,
                        self.caches,
                        &mut self.paints.shadow,
                        &shadow,
                        self.context_tag == 0,
                    );
                }
            }
            LocalPaintOp::FillRoundedRect {
                local_rect,
                radius,
                color,
                corner_curve,
            } => {
                draw_fill_rrect_curved(
                    self.canvas,
                    &mut self.paints.fill,
                    translate_rect(local_rect, wx, wy),
                    radius,
                    color,
                    corner_curve,
                );
            }
            LocalPaintOp::FillSnappedRect {
                local_rect,
                min_local_x,
                max_local_x,
                color,
            } => {
                draw_fill_rrect(
                    self.canvas,
                    &mut self.paints.fill,
                    snap_world_rect(local_rect, min_local_x, max_local_x, wx, wy, self.scale),
                    0.0,
                    color,
                );
            }
            LocalPaintOp::FillRoundedRectGradient {
                local_rect,
                radius,
                gradient_idx,
                corner_curve,
            } => {
                if let Some(gradient) = scene.arenas().gradient(gradient_idx) {
                    draw_rounded_rect_gradient_curved(
                        self.canvas,
                        translate_rect(local_rect, wx, wy),
                        radius,
                        gradient,
                        &mut self.paints.gradient,
                        &mut self.caches.grad_scratch,
                        corner_curve,
                    );
                }
            }
            LocalPaintOp::StrokeRoundedRect {
                local_rect,
                radius,
                width: stroke_w,
                color,
                corner_curve,
                border_style,
            } => {
                draw_border_rrect_styled(
                    self.canvas,
                    &mut self.paints.fill,
                    translate_rect(local_rect, wx, wy),
                    radius,
                    stroke_w,
                    color,
                    corner_curve,
                    border_style,
                    None,
                );
            }
            LocalPaintOp::PushLocalClip { .. } | LocalPaintOp::PopLocalClip => {}
            LocalPaintOp::FillShape { local_rect, shape_idx, color } => {
                if let Some(shape) = scene.arenas().shape(shape_idx) {
                    draw_fill_shape(
                        self.canvas,
                        &mut self.paints.fill,
                        translate_rect(local_rect, wx, wy),
                        shape,
                        color,
                    );
                }
            }
            LocalPaintOp::FillShapeGradient { local_rect, shape_idx, gradient_idx } => {
                if let (Some(shape), Some(gradient)) = (
                    scene.arenas().shape(shape_idx),
                    scene.arenas().gradient(gradient_idx),
                ) {
                    draw_fill_shape_gradient(
                        self.canvas,
                        &mut self.paints.gradient,
                        &mut self.caches.grad_scratch,
                        translate_rect(local_rect, wx, wy),
                        shape,
                        gradient,
                    );
                }
            }
            LocalPaintOp::StrokeShape {
                local_rect,
                shape_idx,
                width: stroke_w,
                inset_px,
                color,
                border_style,
            } => {
                if let Some(shape) = scene.arenas().shape(shape_idx) {
                    draw_border_shape_styled(
                        self.canvas,
                        &mut self.paints.fill,
                        translate_rect(local_rect, wx, wy),
                        shape,
                        stroke_w,
                        inset_px,
                        color,
                        border_style,
                        None,
                    );
                }
            }
            LocalPaintOp::StrokeBoxBorders {
                local_rect,
                radius,
                borders_idx,
                shape_idx,
                corner_curve,
            } => {
                if let Some(borders) = scene.arenas().box_borders(borders_idx) {
                    let shape = (shape_idx != u32::MAX)
                        .then(|| scene.arenas().shape(shape_idx))
                        .flatten();
                    draw_box_borders(
                        self.canvas,
                        &mut self.paints.fill,
                        translate_rect(local_rect, wx, wy),
                        radius,
                        borders,
                        shape,
                        corner_curve,
                    );
                }
            }
            LocalPaintOp::DrawFocusRing {
                local_rect,
                radius,
                borders_idx,
                shape_idx,
                corner_curve,
            } => {
                if let Some(borders) = scene.arenas().box_borders(borders_idx)
                    && let Some(ring) = borders.ring
                {
                    let shape = (shape_idx != u32::MAX)
                        .then(|| scene.arenas().shape(shape_idx))
                        .flatten();
                    let border_insets = if ring.inset {
                        borders.sides.map(|s| {
                            if s.style == nativeview_tables::tables::BorderStyle::None { 0.0 } else { s.width }
                        })
                    } else {
                        [0.0; 4]
                    };
                    draw_focus_ring(
                        self.canvas,
                        &mut self.paints.fill,
                        translate_rect(local_rect, wx, wy),
                        radius,
                        ring,
                        border_insets,
                        shape,
                        corner_curve,
                    );
                }
            }
            LocalPaintOp::DrawShapeShadow {
                shape_idx,
                offset_x,
                offset_y,
                blur_radius,
                spread_radius,
                color,
                border_width,
                inset,
            } => {
                if let Some(shape) = scene.arenas().shape(shape_idx) {
                    draw_shadow_shape(
                        self.canvas,
                        self.caches,
                        &mut self.paints.shadow,
                        LayoutRect { x: wx, y: wy, width, height },
                        shape,
                        offset_x,
                        offset_y,
                        blur_radius,
                        spread_radius,
                        color,
                        border_width,
                        inset,
                    );
                }
            }
            LocalPaintOp::DrawText {
                local_rect,
                str_off,
                str_len,
                font_size,
                font_weight,
                text_align,
                color,
            } => {
                let text = scene.arenas().str_slice(str_off, str_len);
                draw_text_cached(
                    self.canvas,
                    self.font_mgr,
                    self.text_engine,
                    self.caches,
                    &mut self.paints.text,
                    &TextDrawParams {
                        rect: translate_rect(local_rect, wx, wy),
                        text,
                        font_size,
                        font_weight,
                        text_align,
                        color,
                    },
                );
            }
            LocalPaintOp::DrawParagraph {
                local_rect,
                para_slot,
                ..
            } => {
                if let Some(para) = scene.arenas().paragraph(para_slot) {
                    paint_paragraph_cached(
                        self.canvas,
                        self.font_mgr,
                        self.text_engine,
                        self.caches,
                        &mut self.paints,
                        translate_rect(local_rect, wx, wy),
                        para,
                    );
                }
            }
            LocalPaintOp::Plugin {
                node_id,
                local_rect,
                radius,
                inherited_text_color,
                plugin_epoch,
                phase,
                is_rtl,
                is_dark_color_scheme,
            } => {
                if let Some(plugins) = self.plugins {
                    let (font_size, font_weight) = scene.chunk_for_node(node_id).map_or_else(
                        || nativeview_tables::tables::resolve_inherited_font(plugins.0, node_id, 14.0, crate::text::DEFAULT_FONT_WEIGHT),
                        |m| (nativeview_tables::tables::resolve_inherited_font_or_override(plugins.0, node_id, m.resolved_text.font_size, 14.0), m.resolved_text.font_weight),
                    );
                    let opacity = before_bg_state.map_or(1.0, |(a, _)| a);
                    crate::gpu::plugin::direct::draw_plugin_op(
                        self.canvas,
                        self.font_mgr,
                        self.text_engine,
                        self.caches,
                        &self.paints.image,
                        node_id,
                        plugin_epoch,
                        phase,
                        translate_rect(local_rect, wx, wy),
                        radius,
                        self.scale,
                        opacity,
                        inherited_text_color,
                        is_rtl,
                        is_dark_color_scheme,
                        font_size,
                        font_weight,
                        self.context_tag,
                        plugins,
                        #[cfg(any(
                            feature = "skia-metal",
                            feature = "skia-vulkan",
                            feature = "skia-d3d"
                        ))]
                        self.direct_context.as_deref_mut(),
                    );
                }
                if let Some((_, saved)) = before_bg_state {
                    self.canvas.restore_to_count(saved);
                }
            }
        }
    }

    #[inline]
    fn paint_scrollbar_thumb(&mut self, rect: LayoutRect, radius: f32, color: ColorRgba) {
        self.scopes.flush_to_canvas(self.canvas, &self.caches.filter_scratch);
        draw_fill_rrect(self.canvas, &mut self.paints.fill, rect, radius, color);
    }

    #[inline]
    fn paint_backdrop(&mut self, rect: LayoutRect, color: ColorRgba) {
        self.scopes.flush_to_canvas(self.canvas, &self.caches.filter_scratch);
        draw_fill_rrect(self.canvas, &mut self.paints.fill, rect, 0.0, color);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_scene_onto_skia_canvas(
    scene: &CompositorScene, canvas: &Canvas, font_mgr: &FontMgr, text_engine: &CosmicTextEngine,
    caches: &mut SkiaRendererCaches, scale_factor: f32,
    plugins: Option<crate::gpu::SkiaPluginContext<'_>>, damage_bounds: Option<LayoutRect>,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    direct_context: Option<&mut DirectContext>,
) {
    paint_scene_onto_skia_target_inner(
        scene, canvas, font_mgr, text_engine, caches, scale_factor, plugins, damage_bounds,
        ReplayFilter::NONE, (0.0, 0.0), true,
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        direct_context,
    );
}

/// Nested subtree replay used by [`crate::LayerPaintCtx::paint_scene_at`]: shares the active
/// frame's caches without re-invoking `registry.begin_frame()` or sweeping `external_textures`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_scene_nested_onto_skia_target(
    scene: &CompositorScene, canvas: &Canvas, font_mgr: &FontMgr, text_engine: &CosmicTextEngine,
    caches: &mut SkiaRendererCaches, scale_factor: f32,
    plugins: Option<crate::gpu::SkiaPluginContext<'_>>, damage_bounds: Option<LayoutRect>,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    direct_context: Option<&mut DirectContext>,
) {
    paint_scene_onto_skia_target_inner(
        scene, canvas, font_mgr, text_engine, caches, scale_factor, plugins, damage_bounds,
        ReplayFilter::NONE, (0.0, 0.0), false,
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        direct_context,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_scene_onto_skia_target_filtered(
    scene: &CompositorScene, canvas: &Canvas, font_mgr: &FontMgr, text_engine: &CosmicTextEngine,
    caches: &mut SkiaRendererCaches, scale_factor: f32, origin_rect: LayoutRect,
    filter: ReplayFilter<'_>, plugins: Option<crate::gpu::SkiaPluginContext<'_>>,
) {
    // Offscreen captures replay an already-committed frame: never advance plugin frame state or
    // forget removed nodes (`begin_frame = false`) while the live surface keeps presenting.
    paint_scene_onto_skia_target_inner(
        scene, canvas, font_mgr, text_engine, caches, scale_factor, plugins, Some(origin_rect),
        filter, (-origin_rect.x, -origin_rect.y), false,
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        None,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_scene_onto_skia_target_inner(
    scene: &CompositorScene, canvas: &Canvas, font_mgr: &FontMgr, text_engine: &CosmicTextEngine,
    caches: &mut SkiaRendererCaches, scale_factor: f32,
    plugins: Option<crate::gpu::SkiaPluginContext<'_>>, damage_bounds: Option<LayoutRect>,
    filter: ReplayFilter<'_>, origin_offset: (f32, f32), begin_frame: bool,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    mut direct_context: Option<&mut DirectContext>,
) {
    let scale = crate::gpu::sanitize_scale_factor(scale_factor);
    let saved = canvas.save();
    if (scale - 1.0).abs() > f32::EPSILON {
        canvas.scale((scale, scale));
    }
    if origin_offset.0.abs() > f32::EPSILON || origin_offset.1.abs() > f32::EPSILON {
        canvas.translate(origin_offset);
    }

    caches.sync_font_epoch(text_engine.font_epoch());
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    let context_tag = caches.sync_gpu_context(direct_context.as_deref_mut());
    #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
    let context_tag = 0u32;
    if begin_frame {
        if let Some((_, registry)) = plugins {
            registry.begin_frame();
            caches.forget_removed_nodes(registry.removed_nodes());
        }
        if damage_bounds.is_none() {
            caches.external_textures.begin_frame();
        }
        caches.mask_scratch.reset();
        caches.filter_scratch.clear();
    }

    let mut sink = SkiaReplaySink {
        canvas,
        font_mgr,
        text_engine,
        caches,
        paints: FramePaints::new(),
        scale,
        context_tag,
        scopes: ScopeStack::new(),
        plugins,
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        direct_context,
    };
    if !filter.is_empty() {
        let (width, height) = scene.viewport_size();
        let bounds = damage_bounds.unwrap_or(LayoutRect {
            x: 0.0,
            y: 0.0,
            width: width.max(1.0),
            height: height.max(1.0),
        });
        replay_scene_into_filtered(scene, bounds, filter, &mut sink);
    } else if let Some(bounds) = damage_bounds {
        replay_scene_into_clipped(scene, bounds, &mut sink);
    } else {
        replay_scene_into(scene, &mut sink);
    }
    if begin_frame && damage_bounds.is_none() {
        sink.caches.external_textures.sweep_unseen();
    }
    canvas.restore_to_count(saved);
}
