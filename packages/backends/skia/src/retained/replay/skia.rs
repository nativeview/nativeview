//! Skia `Canvas` replay sink for [`super::CompositorScene`], reusing the
//! unified `CosmicTextEngine` `TextBlob` + `SlabLru` caches and GPU `DirectContext`.
//!
//! ## Group Opacity Semantics
//! Skia uses CSS-spec isolated group compositing via `Canvas::save_layer_alpha_f` (deferred until
//! the first actual draw op inside the scope so empty or culled translucent subtrees never allocate
//! an offscreen layer).

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::clip::ClipShape;
use nativeview_tables::tables::{CornerCurve, FadingEdgeExtents};
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
use skia_safe::gpu::DirectContext;
use skia_safe::canvas::SaveLayerRec;
use skia_safe::{Canvas, FontMgr, Matrix, Paint, Rect};

use nativeview_compositor::{
    replay_scene_into, snap_world_rect, translate_rect, CompositorScene, LocalPaintOp, ReplaySink,
};
use crate::gpu::paragraph_blob::paint_paragraph_cached;
use crate::gpu::renderer_cache::SkiaRendererCaches;
use crate::gpu::skia_graphics::draw_rounded_rect_gradient_curved;
use crate::gpu::skia::shapes::{
    apply_clip_curved, apply_clip_path, draw_border_rrect_curved, draw_fading_edge_mask,
    draw_fill_rrect_curved,
};
use crate::gpu::skia_primitives::{
    draw_fill_rrect, draw_inset_shadow_cached, draw_shadow_cached, draw_text_cached, FramePaints,
    ShadowDrawParams, TextDrawParams,
};
use crate::text::CosmicTextEngine;

const INLINE_SCOPE_DEPTH: usize = 64;
const INLINE_CLIP_PATH_DEPTH: usize = 16;

#[derive(Clone, Copy)]
pub(crate) enum DeferredScope {
    Opacity(f32),
    Transform([f32; 6]),
    Clip(LayoutRect, f32, CornerCurve),
    ClipPath(LayoutRect, u32),
    FadingEdge(LayoutRect, FadingEdgeExtents),
}

pub(crate) struct ScopeStack {
    inline: [DeferredScope; INLINE_SCOPE_DEPTH],
    len: usize,
    flushed: usize,
    overflow: Vec<DeferredScope>,
    clip_paths_inline: [ClipShape; INLINE_CLIP_PATH_DEPTH],
    clip_paths_len: usize,
    clip_paths_overflow: Vec<ClipShape>,
}

impl ScopeStack {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            inline: [DeferredScope::Opacity(1.0); INLINE_SCOPE_DEPTH],
            len: 0,
            flushed: 0,
            overflow: Vec::new(),
            clip_paths_inline: [const { ClipShape::None }; INLINE_CLIP_PATH_DEPTH],
            clip_paths_len: 0,
            clip_paths_overflow: Vec::new(),
        }
    }

    #[inline]
    pub(crate) fn push(&mut self, scope: DeferredScope) {
        if self.len < INLINE_SCOPE_DEPTH {
            self.inline[self.len] = scope;
        } else {
            self.overflow.push(scope);
        }
        self.len += 1;
    }

    #[inline]
    pub(crate) fn push_clip_path_shape(&mut self, shape: &ClipShape) -> u32 {
        let idx = self.clip_paths_len;
        if idx < INLINE_CLIP_PATH_DEPTH {
            self.clip_paths_inline[idx] = shape.clone();
        } else {
            self.clip_paths_overflow.push(shape.clone());
        }
        self.clip_paths_len += 1;
        idx as u32
    }

    #[inline]
    fn get_clip_path_shape(&self, idx: u32) -> &ClipShape {
        let i = idx as usize;
        if i < INLINE_CLIP_PATH_DEPTH {
            &self.clip_paths_inline[i]
        } else {
            &self.clip_paths_overflow[i - INLINE_CLIP_PATH_DEPTH]
        }
    }

    #[inline]
    fn pop_clip_path_shape(&mut self) {
        if self.clip_paths_len == 0 {
            return;
        }
        self.clip_paths_len -= 1;
        if self.clip_paths_len < INLINE_CLIP_PATH_DEPTH {
            self.clip_paths_inline[self.clip_paths_len] = ClipShape::None;
        } else {
            self.clip_paths_overflow.pop();
        }
    }

    #[inline]
    fn get(&self, idx: usize) -> DeferredScope {
        if idx < INLINE_SCOPE_DEPTH {
            self.inline[idx]
        } else {
            self.overflow[idx - INLINE_SCOPE_DEPTH]
        }
    }

    #[inline]
    fn flush_range(&mut self, canvas: &Canvas, end: usize) {
        while self.flushed < end {
            match self.get(self.flushed) {
                DeferredScope::Opacity(alpha) => {
                    if alpha >= 0.999 {
                        canvas.save();
                    } else {
                        canvas.save_layer_alpha_f(None, alpha);
                    }
                }
                DeferredScope::Transform(matrix) => {
                    canvas.save();
                    if matrix.iter().all(|v| v.is_finite()) {
                        let m = Matrix::new_all(
                            matrix[0], matrix[2], matrix[4], matrix[1], matrix[3], matrix[5], 0.0,
                            0.0, 1.0,
                        );
                        canvas.concat(&m);
                    }
                }
                DeferredScope::Clip(rect, radius, curve) => {
                    canvas.save();
                    apply_clip_curved(canvas, rect, radius, curve);
                }
                DeferredScope::ClipPath(rect, shape_idx) => {
                    canvas.save();
                    apply_clip_path(canvas, rect, self.get_clip_path_shape(shape_idx));
                }
                DeferredScope::FadingEdge(rect, _) => {
                    let b = Rect::from_xywh(rect.x, rect.y, rect.width.max(0.0), rect.height.max(0.0));
                    canvas.save_layer(&SaveLayerRec::default().bounds(&b));
                }
            }
            self.flushed += 1;
        }
    }

    #[inline]
    pub(crate) fn flush_to_canvas(&mut self, canvas: &Canvas) {
        self.flush_range(canvas, self.len);
    }

    /// Prepares `canvas` for a [`nativeview_compositor::PluginPaintPhase::BeforeBackground`] draw
    /// (such as backdrop blur). When an unflushed translucent `Opacity` scope is pending on the
    /// node itself, flushes scopes before it, temporarily applies any nested transforms/clips
    /// without pushing an isolated empty opacity layer, and returns `Some((opacity, save_count))`
    /// so the plugin can sample the live parent backdrop and composite at `opacity`.
    #[inline]
    pub(crate) fn flush_for_before_background(&mut self, canvas: &Canvas) -> Option<(f32, usize)> {
        let mut first_translucent = None;
        for i in self.flushed..self.len {
            if let DeferredScope::Opacity(a) = self.get(i)
                && a < 0.999
            {
                first_translucent = Some(i);
                break;
            }
        }
        let Some(first) = first_translucent else {
            self.flush_to_canvas(canvas);
            return None;
        };
        for i in first..self.len {
            if matches!(self.get(i), DeferredScope::FadingEdge(_, _)) {
                self.flush_to_canvas(canvas);
                return None;
            }
        }
        self.flush_range(canvas, first);
        let saved = canvas.save();
        let mut alpha = 1.0f32;
        for i in self.flushed..self.len {
            match self.get(i) {
                DeferredScope::Opacity(a) => alpha *= a,
                DeferredScope::Transform(matrix) => {
                    if matrix.iter().all(|v| v.is_finite()) {
                        let m = Matrix::new_all(
                            matrix[0], matrix[2], matrix[4], matrix[1], matrix[3], matrix[5], 0.0,
                            0.0, 1.0,
                        );
                        canvas.concat(&m);
                    }
                }
                DeferredScope::Clip(rect, radius, curve) => {
                    apply_clip_curved(canvas, rect, radius, curve);
                }
                DeferredScope::ClipPath(rect, shape_idx) => {
                    apply_clip_path(canvas, rect, self.get_clip_path_shape(shape_idx));
                }
                DeferredScope::FadingEdge(_, _) => {}
            }
        }
        Some((alpha.clamp(0.0, 1.0), saved))
    }

    #[inline]
    pub(crate) fn pop(&mut self, canvas: &Canvas, mask_paint: &mut Paint) {
        if self.len == 0 {
            return;
        }
        let popped = self.get(self.len - 1);
        self.len -= 1;
        if self.len >= INLINE_SCOPE_DEPTH {
            self.overflow.pop();
        }
        if matches!(popped, DeferredScope::ClipPath(_, _)) {
            self.pop_clip_path_shape();
        }
        if self.flushed > self.len {
            if let DeferredScope::FadingEdge(rect, edges) = popped {
                draw_fading_edge_mask(canvas, rect, edges, mask_paint);
            }
            canvas.restore();
            self.flushed = self.len;
        }
    }
}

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

    #[inline]
    fn pop_opacity(&mut self) {
        self.scopes.pop(self.canvas, &mut self.paints.gradient);
    }

    #[inline]
    fn push_transform(&mut self, matrix: [f32; 6]) {
        self.scopes.push(DeferredScope::Transform(matrix));
    }

    #[inline]
    fn pop_transform(&mut self) {
        self.scopes.pop(self.canvas, &mut self.paints.gradient);
    }

    #[inline]
    fn push_clip(&mut self, rect: LayoutRect, radius: f32) {
        self.scopes.push(DeferredScope::Clip(rect, radius, CornerCurve::Circular));
    }

    #[inline]
    fn push_clip_curved(&mut self, rect: LayoutRect, radius: f32, curve: CornerCurve) {
        self.scopes.push(DeferredScope::Clip(rect, radius, curve));
    }

    #[inline]
    fn pop_clip(&mut self) {
        self.scopes.pop(self.canvas, &mut self.paints.gradient);
    }

    #[inline]
    fn push_clip_path(&mut self, rect: LayoutRect, shape: &ClipShape) {
        let shape_idx = self.scopes.push_clip_path_shape(shape);
        self.scopes.push(DeferredScope::ClipPath(rect, shape_idx));
    }

    #[inline]
    fn pop_clip_path(&mut self) {
        self.scopes.pop(self.canvas, &mut self.paints.gradient);
    }

    #[inline]
    fn push_fading_edge(&mut self, rect: LayoutRect, edges: FadingEdgeExtents) {
        self.scopes.push(DeferredScope::FadingEdge(rect, edges));
    }

    #[inline]
    fn pop_fading_edge(&mut self) {
        self.scopes.pop(self.canvas, &mut self.paints.gradient);
    }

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
            _ => {}
        }

        let before_bg_state = if matches!(
            op,
            LocalPaintOp::Plugin {
                phase: nativeview_compositor::PluginPaintPhase::BeforeBackground,
                ..
            }
        ) {
            self.scopes.flush_for_before_background(self.canvas)
        } else {
            self.scopes.flush_to_canvas(self.canvas);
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
            } => {
                draw_border_rrect_curved(
                    self.canvas,
                    &mut self.paints.fill,
                    translate_rect(local_rect, wx, wy),
                    radius,
                    stroke_w,
                    color,
                    corner_curve,
                );
            }
            LocalPaintOp::PushLocalClip { .. }
            | LocalPaintOp::PopLocalClip
            | LocalPaintOp::FillShape { .. }
            | LocalPaintOp::FillShapeGradient { .. }
            | LocalPaintOp::StrokeShape { .. }
            | LocalPaintOp::DrawShapeShadow { .. } => {
                // Full Skia path rendering & golden pixel tests land in Slice 3.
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
        self.scopes.flush_to_canvas(self.canvas);
        draw_fill_rrect(self.canvas, &mut self.paints.fill, rect, radius, color);
    }

    #[inline]
    fn paint_backdrop(&mut self, rect: LayoutRect, color: ColorRgba) {
        self.scopes.flush_to_canvas(self.canvas);
        draw_fill_rrect(self.canvas, &mut self.paints.fill, rect, 0.0, color);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_scene_onto_skia_canvas(
    scene: &CompositorScene,
    canvas: &Canvas,
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    caches: &mut SkiaRendererCaches,
    scale_factor: f32,
    plugins: Option<crate::gpu::SkiaPluginContext<'_>>,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    mut direct_context: Option<&mut DirectContext>,
) {
    let scale = crate::gpu::sanitize_scale_factor(scale_factor);
    let saved = canvas.save();
    if (scale - 1.0).abs() > f32::EPSILON {
        canvas.scale((scale, scale));
    }

    caches.sync_font_epoch(text_engine.font_epoch());
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    let context_tag = caches.sync_gpu_context(direct_context.as_deref_mut());
    #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
    let context_tag = 0u32;
    if let Some((_, registry)) = plugins {
        registry.begin_frame();
        caches.forget_removed_nodes(registry.removed_nodes());
    }
    caches.external_textures.begin_frame();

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
    replay_scene_into(scene, &mut sink);
    sink.caches.external_textures.sweep_unseen();
    canvas.restore_to_count(saved);
}
