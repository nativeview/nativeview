//! Skia `Canvas` display-list renderer with unified `CosmicTextEngine`
//! `TextBlob` shaping and per-presenter bounded `SlabLru` GPU/CPU caches.

use std::cell::RefCell;
use std::sync::Arc;

use nativeview_abi::ColorRgba;
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
use skia_safe::gpu::DirectContext;
use skia_safe::{Canvas, Color, FontMgr, Paint, PaintStyle, RRect, Rect};

#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
pub(crate) use crate::gpu::cpu_surface::read_surface_to_pixel_buffer;
pub use crate::gpu::cpu_surface::{CpuSkiaSurface, GpuSurfaceBackend};
pub use crate::gpu::renderer_cache::RendererCacheStats;
use crate::gpu::paragraph_blob::paint_paragraph_cached;
use crate::gpu::renderer_cache::SkiaRendererCaches;
use crate::gpu::sanitize_scale_factor;
use super::borders::{
    draw_border_rrect_styled, draw_border_shape_styled, draw_box_borders, draw_focus_ring,
};
use super::graphics::draw_rounded_rect_gradient_curved;
use super::primitives::{
    draw_fill_rrect, draw_inset_shadow_cached, draw_shadow_cached, draw_text_cached, FramePaints,
    ShadowDrawParams, TextDrawParams,
};
use super::shapes::{
    draw_fill_rrect_curved, draw_fill_shape, draw_fill_shape_gradient, draw_shadow_shape,
};
use crate::retained::replay::scope_stack::{DeferredScope, ScopeStack};
use crate::text::{CosmicTextEngine, TextAlign};
use crate::{DisplayList, PaintOp};

/// Converts a NativeView color ([`ColorRgba`] or a table `Rgba` word) into a Skia [`Color`].
#[inline]
pub fn to_skia_color(c: impl Into<ColorRgba>) -> Color {
    let c = c.into();
    Color::from_argb(c.a, c.r, c.g, c.b)
}

/// Paints an NV retained [`DisplayList`] (or retained scene) directly onto any
/// [`skia_safe::Canvas`], shaping text with `CosmicTextEngine` (HarfBuzz) and caching
/// `Typeface`, `TextBlob`, `Image`, plugin pictures, and blur `MaskFilter`s per presenter via
/// bounded `SlabLru`s.
pub struct SkiaCanvasRenderer {
    pub(crate) font_mgr: FontMgr,
    pub(crate) text_engine: Arc<CosmicTextEngine>,
    pub(crate) caches: RefCell<SkiaRendererCaches>,
}

impl Default for SkiaCanvasRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl SkiaCanvasRenderer {
    /// Creates a new renderer using the process-shared [`CosmicTextEngine`].
    pub fn new() -> Self {
        Self::with_text_engine(CosmicTextEngine::shared())
    }

    /// Creates a new renderer backed by an explicit [`CosmicTextEngine`].
    pub fn with_text_engine(text_engine: Arc<CosmicTextEngine>) -> Self {
        Self {
            font_mgr: FontMgr::new(),
            text_engine,
            caches: RefCell::new(SkiaRendererCaches::new()),
        }
    }

    /// Returns the Skia [`FontMgr`] used to build typefaces for shaped runs.
    pub fn font_mgr(&self) -> &FontMgr {
        &self.font_mgr
    }

    /// Returns the [`CosmicTextEngine`] shared by this renderer.
    pub fn text_engine(&self) -> &Arc<CosmicTextEngine> {
        &self.text_engine
    }

    /// Returns a snapshot of cache hit/miss/upload/eviction counters and live byte footprint.
    pub fn cache_stats(&self) -> RendererCacheStats {
        self.caches.borrow().stats()
    }

    /// Resets hit/miss/upload counters without evicting live cached entries.
    pub fn reset_cache_stats(&self) {
        self.caches.borrow_mut().reset_stats();
    }

    /// Immediately drops all GPU-backed textures retained by this renderer.
    pub fn evict_gpu_caches(&self) {
        self.caches.borrow_mut().evict_gpu_entries();
    }

    /// Inspects a direct-paint plugin's per-presenter [`crate::DirectPluginCache`] by table slot.
    pub fn inspect_direct_cache<T: crate::DirectPluginCache, R>(
        &self,
        slot: nativeview_store::TableSlot,
        f: impl FnOnce(&T) -> R,
    ) -> Option<R> {
        self.caches.borrow().inspect_direct_cache(slot, f)
    }

    /// Mutably inspects a direct-paint plugin's per-presenter [`crate::DirectPluginCache`] by table slot.
    pub fn inspect_direct_cache_mut<T: crate::DirectPluginCache, R>(
        &self,
        slot: nativeview_store::TableSlot,
        f: impl FnOnce(&mut T) -> R,
    ) -> Option<R> {
        self.caches.borrow_mut().inspect_direct_cache_mut(slot, f)
    }


    /// Trims renderer caches (GPU textures, image/plugin caches, text blobs) according to `level`,
    /// preserving zero-copy mmap base typefaces.
    pub fn trim_memory(&self, level: crate::gpu::MemoryPressureLevel) {
        self.caches.borrow_mut().trim_memory(level);
    }

    /// Drops all cached typefaces, text blobs, images, plugins, and blur filters.
    pub fn clear_caches(&self) {
        self.caches.borrow_mut().clear_all();
    }

    pub(crate) fn paint_display_list_opt_plugins(
        &self,
        display_list: &DisplayList,
        canvas: &Canvas,
        scale_factor: f32,
        plugins: Option<crate::gpu::SkiaPluginContext<'_>>,
    ) {
        self.paint_display_list_inner(
            display_list,
            canvas,
            scale_factor,
            plugins,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            None,
        );
    }

    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    pub(crate) fn paint_display_list_with_gpu_context(
        &self,
        display_list: &DisplayList,
        canvas: &Canvas,
        scale_factor: f32,
        plugins: Option<crate::gpu::SkiaPluginContext<'_>>,
        direct_context: Option<&mut DirectContext>,
    ) {
        self.paint_display_list_inner(display_list, canvas, scale_factor, plugins, direct_context);
    }

    pub(crate) fn paint_scene_opt_plugins(
        &self,
        scene: &crate::retained::CompositorScene,
        target: &Canvas,
        scale_factor: f32,
        plugins: Option<crate::gpu::SkiaPluginContext<'_>>,
    ) {
        self.paint_scene_clipped_opt_plugins(scene, target, scale_factor, plugins, None);
    }

    pub(crate) fn paint_scene_clipped_opt_plugins(
        &self,
        scene: &crate::retained::CompositorScene,
        target: &Canvas,
        scale_factor: f32,
        plugins: Option<crate::gpu::SkiaPluginContext<'_>>,
        damage_bounds: Option<nativeview_engine::LayoutRect>,
    ) {
        let mut caches = self.caches.borrow_mut();
        crate::retained::paint_scene_onto_skia_canvas(
            scene,
            target,
            &self.font_mgr,
            &self.text_engine,
            &mut caches,
            scale_factor,
            plugins,
            damage_bounds,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            None,
        );
    }

    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    pub(crate) fn paint_scene_with_gpu_context(
        &self,
        scene: &crate::retained::CompositorScene,
        target: &Canvas,
        scale_factor: f32,
        plugins: Option<crate::gpu::SkiaPluginContext<'_>>,
        direct_context: Option<&mut DirectContext>,
    ) {
        self.paint_scene_clipped_with_gpu_context(
            scene,
            target,
            scale_factor,
            plugins,
            direct_context,
            None,
        );
    }

    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    pub(crate) fn paint_scene_clipped_with_gpu_context(
        &self,
        scene: &crate::retained::CompositorScene,
        target: &Canvas,
        scale_factor: f32,
        plugins: Option<crate::gpu::SkiaPluginContext<'_>>,
        direct_context: Option<&mut DirectContext>,
        damage_bounds: Option<nativeview_engine::LayoutRect>,
    ) {
        let mut caches = self.caches.borrow_mut();
        crate::retained::paint_scene_onto_skia_canvas(
            scene,
            target,
            &self.font_mgr,
            &self.text_engine,
            &mut caches,
            scale_factor,
            plugins,
            damage_bounds,
            direct_context,
        );
    }

    fn paint_display_list_inner(
        &self,
        display_list: &DisplayList,
        canvas: &Canvas,
        scale_factor: f32,
        plugins: Option<crate::gpu::SkiaPluginContext<'_>>,
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        mut direct_context: Option<&mut DirectContext>,
    ) {
        let scale = sanitize_scale_factor(scale_factor);
        let saved = canvas.save();
        if (scale - 1.0).abs() > f32::EPSILON {
            canvas.scale((scale, scale));
        }

        let mut caches = self.caches.borrow_mut();
        caches.sync_font_epoch(self.text_engine.font_epoch());
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        let context_tag = caches.sync_gpu_context(direct_context.as_deref_mut());
        #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
        let context_tag = 0u32;
        if let Some((_, registry)) = plugins {
            registry.begin_frame();
            caches.forget_removed_nodes(registry.removed_nodes());
        }
        caches.external_textures.begin_frame();

        let mut paints = FramePaints::new();
        let mut scopes = ScopeStack::new();

        for op in &display_list.ops {
            match op {
                PaintOp::SaveOpacity(alpha) => {
                    let safe_alpha = if alpha.is_finite() { alpha.clamp(0.0, 1.0) } else { 1.0 };
                    scopes.push(DeferredScope::Opacity(safe_alpha));
                    continue;
                }
                PaintOp::PushClip { rect, radius } => {
                    scopes.push(DeferredScope::Clip(*rect, *radius, nativeview_tables::tables::CornerCurve::Circular));
                    continue;
                }
                PaintOp::PushContinuousClip { rect, radius } => {
                    scopes.push(DeferredScope::Clip(*rect, *radius, nativeview_tables::tables::CornerCurve::Continuous));
                    continue;
                }
                PaintOp::PushClipPath { rect, shape } => {
                    scopes.push_shape_clip(*rect, shape, 0.0);
                    continue;
                }
                PaintOp::PushBorderShapeClip { rect, shape, border_width } => {
                    scopes.push_shape_clip(*rect, shape, *border_width);
                    continue;
                }
                PaintOp::PushFadingEdge { rect, edges } => {
                    scopes.push(DeferredScope::FadingEdge(*rect, *edges));
                    continue;
                }
                PaintOp::PushTransform { matrix } => {
                    scopes.push(DeferredScope::Transform(*matrix));
                    continue;
                }
                PaintOp::PushTransform3D { matrix } => {
                    scopes.push(DeferredScope::Transform3D(*matrix));
                    continue;
                }
                PaintOp::Restore
                | PaintOp::PopClip
                | PaintOp::PopClipPath
                | PaintOp::PopBorderShapeClip
                | PaintOp::PopFadingEdge
                | PaintOp::PopTransform => {
                    scopes.pop(canvas, &mut paints.gradient);
                    continue;
                }
                PaintOp::PluginBeforeBackground { .. }
                | PaintOp::PluginBeforeBorders { .. }
                | PaintOp::Plugin { .. }
                    if plugins.is_none() =>
                {
                    continue;
                }
                _ => {}
            }

            let before_bg_state = if matches!(op, PaintOp::PluginBeforeBackground { .. }) {
                scopes.flush_for_before_background(canvas)
            } else {
                scopes.flush_to_canvas(canvas);
                None
            };

            match op {
                PaintOp::SaveOpacity(_) | PaintOp::Restore | PaintOp::PushClip { .. }
                | PaintOp::PushContinuousClip { .. } | PaintOp::PopClip
                | PaintOp::PushClipPath { .. } | PaintOp::PopClipPath
                | PaintOp::PushBorderShapeClip { .. } | PaintOp::PopBorderShapeClip
                | PaintOp::PushFadingEdge { .. } | PaintOp::PopFadingEdge
                | PaintOp::PushTransform { .. } | PaintOp::PushTransform3D { .. }
                | PaintOp::PopTransform => {}
                PaintOp::FillShape { rect, shape, color } => {
                    draw_fill_shape(canvas, &mut paints.fill, *rect, shape, *color);
                }
                PaintOp::FillShapeGradient { rect, shape, gradient } => {
                    draw_fill_shape_gradient(
                        canvas, &mut paints.gradient, &mut caches.grad_scratch, *rect, shape, gradient,
                    );
                }
                PaintOp::StrokeShape { rect, shape, width, inset_px, color, border_style } => {
                    draw_border_shape_styled(canvas, &mut paints.fill, *rect, shape, *width, *inset_px, *color, *border_style);
                }
                PaintOp::StrokeBoxBorders { rect, radius, borders, shape, corner_curve } => {
                    draw_box_borders(canvas, &mut paints.fill, *rect, *radius, borders, shape.as_ref(), *corner_curve);
                }
                PaintOp::DrawFocusRing { rect, radius, ring, shape, corner_curve } => {
                    draw_focus_ring(canvas, &mut paints.fill, *rect, *radius, *ring, shape.as_ref(), *corner_curve);
                }
                PaintOp::DrawShapeShadow {
                    rect, shape, offset_x, offset_y, blur_radius, spread_radius, color, border_width, inset,
                } => {
                    draw_shadow_shape(
                        canvas, &mut caches, &mut paints.shadow, *rect, shape,
                        *offset_x, *offset_y, *blur_radius, *spread_radius, *color, *border_width, *inset,
                    );
                }
                PaintOp::DrawShadow {
                    rect,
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
                        rect: *rect,
                        radius: *radius,
                        offset_x: *offset_x,
                        offset_y: *offset_y,
                        blur_radius: *blur_radius,
                        spread_radius: *spread_radius,
                        color: *color,
                        corner_curve: *corner_curve,
                    };
                    if *inset {
                        draw_inset_shadow_cached(
                            canvas,
                            &mut caches,
                            &mut paints.shadow,
                            &shadow,
                            *border_width,
                        );
                    } else {
                        draw_shadow_cached(
                            canvas,
                            &mut caches,
                            &mut paints.shadow,
                            &shadow,
                            context_tag == 0,
                        );
                    }
                }
                PaintOp::FillRoundedRect {
                    rect,
                    radius,
                    color,
                } => {
                    draw_fill_rrect(canvas, &mut paints.fill, *rect, *radius, *color);
                }
                PaintOp::FillContinuousRoundedRect { rect, radius, color, corner_curve } => {
                    draw_fill_rrect_curved(canvas, &mut paints.fill, *rect, *radius, *color, *corner_curve);
                }
                PaintOp::FillRoundedRectGradient {
                    rect,
                    radius,
                    gradient,
                    corner_curve,
                } => {
                    draw_rounded_rect_gradient_curved(
                        canvas,
                        *rect,
                        *radius,
                        gradient,
                        &mut paints.gradient,
                        &mut caches.grad_scratch,
                        *corner_curve,
                    );
                }
                PaintOp::StrokeRoundedRect { rect, radius, width, color, border_style } => {
                    draw_border_rrect_styled(canvas, &mut paints.fill, *rect, *radius, *width, *color, nativeview_tables::tables::CornerCurve::Circular, *border_style);
                }
                PaintOp::StrokeContinuousRoundedRect { rect, radius, width, color, border_style } => {
                    draw_border_rrect_styled(canvas, &mut paints.fill, *rect, *radius, *width, *color, nativeview_tables::tables::CornerCurve::Continuous, *border_style);
                }
                PaintOp::DrawText {
                    rect,
                    text,
                    font_size,
                    font_weight,
                    text_align,
                    color,
                } => {
                    draw_text_cached(
                        canvas,
                        &self.font_mgr,
                        &self.text_engine,
                        &mut caches,
                        &mut paints.text,
                        &TextDrawParams {
                            rect: *rect,
                            text,
                            font_size: *font_size,
                            font_weight: *font_weight,
                            text_align: *text_align,
                            color: *color,
                        },
                    );
                }
                PaintOp::DrawParagraph { rect, paragraph } => {
                    paint_paragraph_cached(
                        canvas,
                        &self.font_mgr,
                        &self.text_engine,
                        &mut caches,
                        &mut paints,
                        *rect,
                        paragraph,
                    );
                }
                PaintOp::PluginBeforeBackground {
                    node_id,
                    rect,
                    radius,
                    inherited_text_color,
                    plugin_epoch,
                    is_rtl,
                    is_dark_color_scheme,
                }
                | PaintOp::PluginBeforeBorders {
                    node_id,
                    rect,
                    radius,
                    inherited_text_color,
                    plugin_epoch,
                    is_rtl,
                    is_dark_color_scheme,
                }
                | PaintOp::Plugin {
                    node_id,
                    rect,
                    radius,
                    inherited_text_color,
                    plugin_epoch,
                    is_rtl,
                    is_dark_color_scheme,
                } => {
                    if let Some(plugins) = plugins {
                        let phase = match op {
                            PaintOp::PluginBeforeBackground { .. } => {
                                crate::table_system::SkiaPaintPhase::BeforeBackground
                            }
                            PaintOp::PluginBeforeBorders { .. } => {
                                crate::table_system::SkiaPaintPhase::BeforeBorders
                            }
                            _ => crate::table_system::SkiaPaintPhase::Foreground,
                        };
                        let opacity = before_bg_state.map_or(1.0, |(a, _)| a);
                        let (font_size, font_weight) = nativeview_tables::tables::resolve_inherited_font(plugins.0, *node_id, 14.0, crate::text::DEFAULT_FONT_WEIGHT);
                        crate::gpu::plugin::direct::draw_plugin_op(
                            canvas,
                            &self.font_mgr,
                            &self.text_engine,
                            &mut caches,
                            &paints.image,
                            *node_id,
                            *plugin_epoch,
                            phase,
                            *rect,
                            *radius,
                            scale,
                            opacity,
                            *inherited_text_color,
                            *is_rtl,
                            *is_dark_color_scheme,
                            font_size,
                            font_weight,
                            context_tag,
                            plugins,
                            #[cfg(any(
                                feature = "skia-metal",
                                feature = "skia-vulkan",
                                feature = "skia-d3d"
                            ))]
                            direct_context.as_deref_mut(),
                        );
                    }
                    if let Some((_, saved)) = before_bg_state {
                        canvas.restore_to_count(saved);
                    }
                }
            }
        }

        caches.external_textures.sweep_unseen();
        canvas.restore_to_count(saved);
    }

    /// Paints a compact translucent developer HUD status banner directly on a Skia [`Canvas`]
    /// using the unified `CosmicTextEngine` + `TextBlob` pipeline (zero `draw_str`).
    pub fn paint_hud_banner(&self, canvas: &Canvas, scale_factor: f32, banner: &str) {
        if banner.is_empty() {
            return;
        }
        let scale = sanitize_scale_factor(scale_factor);
        let saved = canvas.save();
        if (scale - 1.0).abs() > f32::EPSILON {
            canvas.scale((scale, scale));
        }

        let font_size = 12.0;
        let (text_w, text_h) = self.text_engine.measure_text(banner, font_size, None);
        let pad_x = 10.0;
        let box_w = (text_w + pad_x * 2.0).max(96.0);
        let box_h = (text_h + 8.0).max(24.0);
        let rect = Rect::from_xywh(10.0, 10.0, box_w, box_h);

        let mut bg = Paint::default();
        bg.set_anti_alias(true);
        bg.set_color(Color::from_argb(218, 15, 23, 42));
        canvas.draw_rrect(RRect::new_rect_xy(rect, 6.0, 6.0), &bg);

        let mut border = Paint::default();
        border.set_anti_alias(true);
        border.set_style(PaintStyle::Stroke);
        border.set_stroke_width(1.0);
        border.set_color(Color::from_argb(180, 56, 189, 248));
        canvas.draw_rrect(RRect::new_rect_xy(rect, 6.0, 6.0), &border);

        let text_y = 10.0 + ((box_h - text_h) * 0.5).max(2.0);
        let style = crate::PluginTextStyle {
            font_size,
            font_weight: 400,
            color: nativeview_store::Rgba::rgb(226, 232, 240),
            monospace: false,
        };
        let mut caches = self.caches.borrow_mut();
        caches.sync_font_epoch(self.text_engine.font_epoch());
        let c = &mut *caches;
        let mut ctx = crate::gpu::text_blob::TypefaceResolveCtx {
            font_mgr: &self.font_mgr,
            text_engine: &self.text_engine,
            base_typefaces: &mut c.base_typefaces,
            hits: &mut c.stats.typeface_hits,
            misses: &mut c.stats.typeface_misses,
        };
        crate::table_system::draw_shaped_or_bitmap(
            canvas,
            &mut ctx,
            &mut c.shaped_scratch,
            &crate::table_system::StyledTextDraw::plain(banner, 10.0 + pad_x, text_y, style),
        );

        canvas.restore_to_count(saved);
    }

    /// Builds or fetches a cached `TextBlob` for `text` (exposes warm-path zero-alloc testing).
    pub fn build_cached_text_blob(
        &self,
        text: &str,
        font_size: f32,
        font_weight: u16,
        text_align: TextAlign,
        wrap_width: Option<f32>,
        align_width: f32,
    ) -> Option<skia_safe::TextBlob> {
        let params = crate::text_cache::TextLayoutParams::new(
            font_size,
            font_weight,
            text_align,
            wrap_width,
            align_width,
        );
        self.caches
            .borrow_mut()
            .get_or_build_text_blob(&self.font_mgr, &self.text_engine, text, params)
    }

    #[cfg(test)]
    pub(crate) fn resolve_typeface_for_test(
        &self,
        face_id: cosmic_text::fontdb::ID,
        weight: u16,
    ) -> Option<skia_safe::Typeface> {
        self.caches.borrow_mut().resolve_typeface_for_test(
            &self.font_mgr,
            &self.text_engine,
            face_id,
            weight,
        )
    }

    #[cfg(test)]
    pub(crate) fn set_base_typefaces_cap_for_test(&self, max_entries: usize) {
        self.caches
            .borrow_mut()
            .set_base_typefaces_cap_for_test(max_entries);
    }

    #[cfg(test)]
    pub(crate) fn set_base_typefaces_byte_cap_for_test(&self, max_bytes: usize) {
        self.caches
            .borrow_mut()
            .set_base_typefaces_byte_cap_for_test(max_bytes);
    }
}
