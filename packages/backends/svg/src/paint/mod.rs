//! Vector document [`ReplaySink`] implementation over [`CompositorScene`].

pub(crate) mod borders;
pub(crate) mod defs;
mod filter;
mod gradient;
mod mask;
mod primitives;
mod scope;
mod shadow;
mod text;
mod text_decor;
pub(crate) mod writer;

use nativeview_abi::ColorRgba;
use nativeview_compositor::{
    snap_world_rect, translate_rect, CompositorScene, LocalPaintOp, ReplaySink,
};
use nativeview_engine::LayoutRect;
use nativeview_store::NodeStore;
use nativeview_tables::filter::FilterStages;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{BlendMode, CornerCurve, FadingEdgeExtents, MaskImage};
use nativeview_text::CosmicTextEngine;

use crate::table_system::{SvgPainter, SvgTableRegistry};

use self::defs::DefRegistry;
use self::scope::{DeferredScope, ScopeStack};
use self::shadow::{paint_box_shadow, paint_shape_shadow};
use self::text::TextShapingCache;
use self::writer::{write_fill_attrs, write_num};

/// Reusable document staging buffers held by [`crate::SvgBackend`] for zero-allocation warm
/// re-exports.
#[derive(Default)]
pub struct SvgDocumentBuffers {
    pub(crate) defs: DefRegistry,
    pub(crate) body: String,
    pub(crate) scopes: ScopeStack,
    pub(crate) stop_scratch: Vec<GradientStop>,
    pub(crate) path_scratch_a: String,
    pub(crate) path_scratch_b: String,
    pub(crate) text_cache: TextShapingCache,
}

impl SvgDocumentBuffers {
    /// Creates an empty set of reusable export buffers.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears all staged content while preserving heap capacities and the shaped-text cache.
    pub fn clear(&mut self) {
        self.defs.clear();
        self.body.clear();
        self.scopes.clear();
        self.stop_scratch.clear();
        self.path_scratch_a.clear();
        self.path_scratch_b.clear();
    }

    /// Clears the cached shaped runs and paragraphs held across exports.
    pub fn clear_text_cache(&mut self) {
        self.text_cache.clear();
    }

    /// Sets an XML-safe identifier prefix prepended to every `<defs>` ID in subsequent exports.
    pub fn set_id_prefix(&mut self, prefix: &str) {
        self.defs.set_id_prefix(prefix);
    }

    /// Assembles the standalone `<svg ...>...</svg>` document into `out` (appending to `out`).
    pub fn finish_into(
        &mut self,
        width: f32,
        height: f32,
        clear_color: Option<ColorRgba>,
        xml_declaration: bool,
        out: &mut String,
    ) {
        self.scopes.close_all(&mut self.body);
        let w = if width.is_finite() && width > 0.0 {
            width
        } else {
            1.0
        };
        let h = if height.is_finite() && height > 0.0 {
            height
        } else {
            1.0
        };
        if xml_declaration {
            out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
        }
        out.push_str("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"");
        write_num(out, w);
        out.push_str("\" height=\"");
        write_num(out, h);
        out.push_str("\" viewBox=\"0 0 ");
        write_num(out, w);
        out.push(' ');
        write_num(out, h);
        out.push_str("\">");
        if !self.defs.is_empty() {
            out.push_str("<defs>");
            out.push_str(self.defs.as_str());
            out.push_str("</defs>");
        }
        if let Some(bg) = clear_color
            && bg.a > 0
        {
            out.push_str("<rect width=\"");
            write_num(out, w);
            out.push_str("\" height=\"");
            write_num(out, h);
            out.push('"');
            write_fill_attrs(out, bg);
            out.push_str("/>");
        }
        out.push_str(&self.body);
        out.push_str("</svg>");
    }
}

type PluginCtx<'a> = (&'a NodeStore, &'a SvgTableRegistry);

/// [`ReplaySink`] translating every [`CompositorScene`] layer scope and [`LocalPaintOp`] into
/// deduplicated SVG markup inside [`SvgDocumentBuffers`].
pub struct SvgReplaySink<'a> {
    bufs: &'a mut SvgDocumentBuffers,
    scale: f32,
    plugins: Option<PluginCtx<'a>>,
    text_engine: Option<&'a CosmicTextEngine>,
}

impl<'a> SvgReplaySink<'a> {
    /// Creates a replay sink writing into `bufs` without plugin dispatch or system text shaping.
    pub fn new(bufs: &'a mut SvgDocumentBuffers, scale: f32) -> Self {
        Self {
            bufs,
            scale: if scale.is_finite() && scale > 0.0 {
                scale
            } else {
                1.0
            },
            plugins: None,
            text_engine: None,
        }
    }

    /// Creates a replay sink writing into `bufs` with [`SvgTableRegistry`] plugin dispatch.
    pub fn with_plugins(
        bufs: &'a mut SvgDocumentBuffers,
        scale: f32,
        store: &'a NodeStore,
        registry: &'a SvgTableRegistry,
    ) -> Self {
        Self {
            bufs,
            scale: if scale.is_finite() && scale > 0.0 {
                scale
            } else {
                1.0
            },
            plugins: Some((store, registry)),
            text_engine: None,
        }
    }

    /// Attaches a [`CosmicTextEngine`] used to shape and outline `DrawText` and `DrawParagraph`.
    #[inline]
    pub fn with_text_engine(mut self, engine: &'a CosmicTextEngine) -> Self {
        self.text_engine = Some(engine);
        self
    }

    #[inline]
    fn flush_scopes(&mut self) {
        self.bufs.scopes.flush(&mut self.bufs.defs, &mut self.bufs.stop_scratch, &mut self.bufs.body);
    }

    fn paint_fill_rrect(
        &mut self,
        rect: LayoutRect,
        radius: f32,
        color: ColorRgba,
        curve: CornerCurve,
    ) {
        if !rect.is_finite_non_empty() || color.a == 0 {
            return;
        }
        self.flush_scopes();
        primitives::paint_fill_rrect(&mut self.bufs.body, rect, radius, color, curve);
    }

    fn paint_fill_shape(&mut self, rect: LayoutRect, shape: &BoxShape, color: ColorRgba) {
        if !rect.is_finite_non_empty() || color.a == 0 || shape.is_none() {
            return;
        }
        self.flush_scopes();
        primitives::paint_fill_shape(&mut self.bufs.body, rect, shape, color);
    }
}

impl ReplaySink for SvgReplaySink<'_> {
    #[inline]
    fn push_opacity(&mut self, alpha: f32) {
        let safe = if alpha.is_finite() {
            alpha.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.bufs.scopes.push(DeferredScope::Opacity(safe));
    }

    #[inline]
    fn pop_opacity(&mut self) {
        self.bufs.scopes.pop(&mut self.bufs.body);
    }

    #[inline]
    fn push_transform(&mut self, matrix: [f32; 6]) {
        self.bufs.scopes.push(DeferredScope::Transform(matrix));
    }

    #[inline]
    fn push_transform_3d(&mut self, matrix: [f32; 16]) {
        self.bufs.scopes.push(DeferredScope::Transform3D(matrix));
    }

    #[inline]
    fn pop_transform(&mut self) {
        self.bufs.scopes.pop(&mut self.bufs.body);
    }

    #[inline]
    fn push_clip(&mut self, rect: LayoutRect, radius: f32) {
        self.bufs
            .scopes
            .push(DeferredScope::Clip(rect, radius, CornerCurve::Circular));
    }

    #[inline]
    fn push_clip_curved(&mut self, rect: LayoutRect, radius: f32, curve: CornerCurve) {
        self.bufs
            .scopes
            .push(DeferredScope::Clip(rect, radius, curve));
    }

    #[inline]
    fn pop_clip(&mut self) {
        self.bufs.scopes.pop(&mut self.bufs.body);
    }

    #[inline]
    fn push_clip_path(&mut self, rect: LayoutRect, shape: &BoxShape) {
        self.bufs.scopes.push_shape_clip(rect, shape, 0.0);
    }

    #[inline]
    fn pop_clip_path(&mut self) {
        self.bufs.scopes.pop(&mut self.bufs.body);
    }

    #[inline]
    fn push_border_shape_clip(&mut self, rect: LayoutRect, shape: &BoxShape, border_width: f32) {
        self.bufs.scopes.push_shape_clip(rect, shape, border_width);
    }

    #[inline]
    fn pop_border_shape_clip(&mut self) {
        self.bufs.scopes.pop(&mut self.bufs.body);
    }

    #[inline]
    fn push_filter(&mut self, stages: &FilterStages) {
        self.bufs.scopes.push(DeferredScope::Filter(*stages));
    }

    #[inline]
    fn pop_filter(&mut self) {
        self.bufs.scopes.pop(&mut self.bufs.body);
    }

    fn paint_backdrop_filter(
        &mut self,
        _rect: LayoutRect,
        _radius: f32,
        _curve: CornerCurve,
        _shape: Option<&BoxShape>,
        _stages: &FilterStages,
    ) {
        // Standalone SVG 1.1/2 documents do not provide cross-layer backdrop sampling
        // (`BackgroundImage` was removed from browsers and `usvg`/`resvg`).
    }

    #[inline] fn push_blend_mode(&mut self, mode: BlendMode) { self.bufs.scopes.push(DeferredScope::BlendMode(mode)); }
    #[inline] fn pop_blend_mode(&mut self) { self.bufs.scopes.pop(&mut self.bufs.body); }
    #[inline] fn push_mask_image(&mut self, rect: LayoutRect, mask: &MaskImage) { self.bufs.scopes.push_mask_image(rect, mask); }
    #[inline] fn pop_mask_image(&mut self) { self.bufs.scopes.pop(&mut self.bufs.body); }

    #[inline]
    fn push_fading_edge(&mut self, rect: LayoutRect, edges: FadingEdgeExtents) {
        self.bufs.scopes.push(DeferredScope::FadingEdge(rect, edges));
    }

    #[inline]
    fn pop_fading_edge(&mut self) {
        self.bufs.scopes.pop(&mut self.bufs.body);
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
            LocalPaintOp::PushLocalClip {
                local_rect,
                radius,
                corner_curve,
            } => {
                self.push_clip_curved(translate_rect(local_rect, wx, wy), radius, corner_curve);
            }
            LocalPaintOp::PopLocalClip => {
                self.pop_clip();
            }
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
                if color.a == 0 {
                    return;
                }
                self.flush_scopes();
                let rect = LayoutRect { x: wx, y: wy, width, height };
                paint_box_shadow(
                    &mut self.bufs.defs,
                    &mut self.bufs.body,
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
                );
            }
            LocalPaintOp::FillRoundedRect { local_rect, radius, color, corner_curve } => {
                self.paint_fill_rrect(translate_rect(local_rect, wx, wy), radius, color, corner_curve);
            }
            LocalPaintOp::FillSnappedRect { local_rect, min_local_x, max_local_x, color } => {
                let snapped = snap_world_rect(local_rect, min_local_x, max_local_x, wx, wy, self.scale);
                self.paint_fill_rrect(snapped, 0.0, color, CornerCurve::Circular);
            }
            LocalPaintOp::FillRoundedRectGradient { local_rect, radius, gradient_idx, corner_curve } => {
                if let Some(fill) = scene.arenas().gradient(gradient_idx) {
                    let rect = translate_rect(local_rect, wx, wy);
                    if rect.is_finite_non_empty() {
                        self.flush_scopes();
                        primitives::paint_fill_rrect_gradient(
                            &mut self.bufs.defs,
                            &mut self.bufs.stop_scratch,
                            &mut self.bufs.body,
                            rect,
                            radius,
                            fill,
                            corner_curve,
                        );
                    }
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
                let rect = translate_rect(local_rect, wx, wy);
                if rect.is_finite_non_empty() && stroke_w.is_finite() && stroke_w > 0.0 && color.a > 0 {
                    self.flush_scopes();
                    borders::paint_border_rrect_styled(
                        &mut self.bufs.body,
                        rect,
                        radius,
                        stroke_w,
                        color,
                        corner_curve,
                        border_style,
                    );
                }
            }
            LocalPaintOp::FillShape { local_rect, shape_idx, color } => {
                if let Some(shape) = scene.arenas().shape(shape_idx) {
                    self.paint_fill_shape(translate_rect(local_rect, wx, wy), shape, color);
                }
            }
            LocalPaintOp::FillShapeGradient { local_rect, shape_idx, gradient_idx } => {
                if let (Some(shape), Some(fill)) = (
                    scene.arenas().shape(shape_idx),
                    scene.arenas().gradient(gradient_idx),
                ) && !shape.is_none()
                {
                    let rect = translate_rect(local_rect, wx, wy);
                    if rect.is_finite_non_empty() {
                        self.flush_scopes();
                        primitives::paint_fill_shape_gradient(
                            &mut self.bufs.defs,
                            &mut self.bufs.stop_scratch,
                            &mut self.bufs.body,
                            rect,
                            shape,
                            fill,
                        );
                    }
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
                    let rect = translate_rect(local_rect, wx, wy);
                    if rect.is_finite_non_empty() && stroke_w.is_finite() && stroke_w > 0.0 && color.a > 0 {
                        self.flush_scopes();
                        borders::paint_border_shape_styled(
                            &mut self.bufs.defs,
                            &mut self.bufs.body,
                            rect,
                            shape,
                            stroke_w,
                            inset_px,
                            color,
                            border_style,
                        );
                    }
                }
            }
            LocalPaintOp::StrokeBoxBorders {
                local_rect,
                radius,
                borders_idx,
                shape_idx,
                corner_curve,
            } => {
                if let Some(b) = scene.arenas().box_borders(borders_idx) {
                    let shape = (shape_idx != u32::MAX)
                        .then(|| scene.arenas().shape(shape_idx))
                        .flatten();
                    self.flush_scopes();
                    borders::paint_box_borders(
                        &mut self.bufs.defs,
                        &mut self.bufs.body,
                        translate_rect(local_rect, wx, wy),
                        radius,
                        b,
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
                if let Some(b) = scene.arenas().box_borders(borders_idx)
                    && let Some(ring) = b.ring
                {
                    let shape = (shape_idx != u32::MAX)
                        .then(|| scene.arenas().shape(shape_idx))
                        .flatten();
                    self.flush_scopes();
                    borders::paint_focus_ring(
                        &mut self.bufs.defs,
                        &mut self.bufs.body,
                        translate_rect(local_rect, wx, wy),
                        radius,
                        ring,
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
                    if color.a == 0 {
                        return;
                    }
                    self.flush_scopes();
                    let rect = LayoutRect { x: wx, y: wy, width, height };
                    paint_shape_shadow(
                        &mut self.bufs.defs,
                        &mut self.bufs.body,
                        &mut self.bufs.path_scratch_a,
                        &mut self.bufs.path_scratch_b,
                        rect,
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
                if color.a == 0 {
                    return;
                }
                let slice = scene.arenas().str_slice(str_off, str_len);
                if slice.is_empty() {
                    return;
                }
                self.flush_scopes();
                text::paint_plain_text(
                    &mut self.bufs.defs,
                    &mut self.bufs.body,
                    &mut self.bufs.text_cache,
                    self.text_engine,
                    translate_rect(local_rect, wx, wy),
                    slice,
                    font_size,
                    font_weight,
                    text_align,
                    color,
                );
            }
            LocalPaintOp::DrawParagraph {
                local_rect,
                para_slot,
                ..
            } => {
                if let Some(para) = scene.arenas().paragraph(para_slot) {
                    if para.text.is_empty() {
                        return;
                    }
                    self.flush_scopes();
                    text::paint_paragraph(
                        &mut self.bufs.defs,
                        &mut self.bufs.body,
                        &mut self.bufs.text_cache,
                        self.text_engine,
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
                phase,
                is_rtl,
                is_dark_color_scheme,
                ..
            } => {
                let Some((store, registry)) = self.plugins else {
                    return;
                };
                let mask = registry.active_phase_mask(store, node_id, phase);
                if mask == 0 {
                    return;
                }
                let world = translate_rect(local_rect, wx, wy);
                if !world.is_finite_non_empty() {
                    return;
                }
                self.flush_scopes();
                let inherited = ColorRgba::from_u32(inherited_text_color.to_word());
                let mut painter = SvgPainter::new(
                    &mut self.bufs.defs,
                    &mut self.bufs.body,
                    world,
                    radius,
                    inherited,
                    is_rtl,
                    is_dark_color_scheme,
                );
                registry.for_each_in_mask(mask, |sys| {
                    let _ = sys.paint(store, node_id, &mut painter);
                });
                painter.finish();
            }
        }
    }

    fn paint_scrollbar_thumb(&mut self, rect: LayoutRect, radius: f32, color: ColorRgba) {
        self.paint_fill_rrect(rect, radius, color, CornerCurve::Circular);
    }

    fn paint_backdrop(&mut self, rect: LayoutRect, color: ColorRgba) {
        self.paint_fill_rrect(rect, 0.0, color, CornerCurve::Circular);
    }
}
