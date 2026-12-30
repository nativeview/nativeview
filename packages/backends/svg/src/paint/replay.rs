//! [`ReplaySink`] implementation for [`super::SvgReplaySink`].

use nativeview_abi::ColorRgba;
use nativeview_compositor::{snap_world_rect, translate_rect, CompositorScene, LocalPaintOp, ReplaySink};
use nativeview_engine::LayoutRect;
use nativeview_tables::filter::FilterStages;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{BlendMode, BorderStyle, CornerCurve, FadingEdgeExtents, MaskImage};

use crate::table_system::SvgPainter;

use super::scope::DeferredScope;
use super::filter::expanded;
use super::shadow::{paint_box_shadow, paint_shape_shadow};
use super::{borders, primitives, sides, text, SvgReplaySink};

impl ReplaySink for SvgReplaySink<'_> {
    #[inline]
    fn push_opacity(&mut self, alpha: f32) {
        let safe = if alpha.is_finite() { alpha.clamp(0.0, 1.0) } else { 1.0 };
        self.bufs.scopes.push(DeferredScope::Opacity(safe));
    }

    #[inline]
    fn pop_opacity(&mut self) {
        self.pop_scope();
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
        self.pop_scope();
    }

    #[inline]
    fn push_clip(&mut self, rect: LayoutRect, radius: f32) {
        self.bufs.scopes.push(DeferredScope::Clip(rect, radius, CornerCurve::Circular));
    }

    #[inline]
    fn push_clip_curved(&mut self, rect: LayoutRect, radius: f32, curve: CornerCurve) {
        self.bufs.scopes.push(DeferredScope::Clip(rect, radius, curve));
    }

    #[inline]
    fn pop_clip(&mut self) {
        self.pop_scope();
    }

    #[inline]
    fn push_clip_path(&mut self, rect: LayoutRect, shape: &BoxShape) {
        self.bufs.scopes.push_shape_clip(rect, shape, 0.0);
    }

    #[inline]
    fn pop_clip_path(&mut self) {
        self.pop_scope();
    }

    #[inline]
    fn push_border_shape_clip(&mut self, rect: LayoutRect, shape: &BoxShape, border_width: f32) {
        self.bufs.scopes.push_shape_clip(rect, shape, border_width);
    }

    #[inline]
    fn pop_border_shape_clip(&mut self) {
        self.pop_scope();
    }

    #[inline]
    fn push_filter(&mut self, stages: &FilterStages) {
        self.bufs.scopes.push(DeferredScope::Filter(*stages));
    }

    #[inline]
    fn pop_filter(&mut self) {
        self.pop_scope();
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
    #[inline] fn pop_blend_mode(&mut self) { self.pop_scope(); }
    #[inline] fn push_mask_layer(&mut self, rect: LayoutRect, mask: &MaskImage) { self.bufs.scopes.push_mask_layer(rect, mask); }
    #[inline] fn pop_mask_layer(&mut self) { self.pop_scope(); }

    #[inline]
    fn push_fading_edge(&mut self, rect: LayoutRect, edges: FadingEdgeExtents) {
        self.bufs.scopes.push(DeferredScope::FadingEdge(rect, edges));
    }

    #[inline]
    fn pop_fading_edge(&mut self) {
        self.pop_scope();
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
            }
            LocalPaintOp::PopLocalClip => self.pop_clip(),
            LocalPaintOp::DrawShadow {
                radius, offset_x, offset_y, blur_radius, spread_radius, color, border_width, inset,
                corner_curve,
            } => {
                let rect = LayoutRect { x: wx, y: wy, width, height };
                if color.a == 0 || !rect.is_finite_non_empty() || !blur_radius.is_finite()
                    || !spread_radius.is_finite() || !offset_x.is_finite() || !offset_y.is_finite()
                    || !border_width.is_finite() {
                    return;
                }
                self.flush_scopes(shadow_bounds(rect, offset_x, offset_y, blur_radius, spread_radius, inset));
                paint_box_shadow(
                    &mut self.bufs.defs, &mut self.bufs.body, rect, radius, offset_x, offset_y,
                    blur_radius, spread_radius, color, border_width, inset, corner_curve,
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
                        self.flush_scopes(rect);
                        primitives::paint_fill_rrect_gradient(
                            &mut self.bufs.defs, &mut self.bufs.stop_scratch, &mut self.bufs.body,
                            rect, radius, fill, corner_curve,
                        );
                    }
                }
            }
            LocalPaintOp::StrokeRoundedRect {
                local_rect, radius, width: stroke_w, color, corner_curve, border_style,
            } => {
                let rect = translate_rect(local_rect, wx, wy);
                if border_style != BorderStyle::None && rect.is_finite_non_empty() && stroke_w.is_finite() && stroke_w > 0.0 && color.a > 0 {
                    self.flush_scopes(rect);
                    borders::paint_border_rrect_styled(
                        &mut self.bufs.body, rect, radius, stroke_w, color, corner_curve,
                        border_style, None,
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
                        self.flush_scopes_for_shape(rect, shape, 0.0, 0.0);
                        primitives::paint_fill_shape_gradient(
                            &mut self.bufs.defs, &mut self.bufs.stop_scratch, &mut self.bufs.body,
                            rect, shape, fill,
                        );
                    }
                }
            }
            LocalPaintOp::StrokeShape {
                local_rect, shape_idx, width: stroke_w, inset_px, color, border_style,
            } => {
                if let Some(shape) = scene.arenas().shape(shape_idx)
                    && !shape.is_none()
                {
                    let rect = translate_rect(local_rect, wx, wy);
                    if border_style != BorderStyle::None && rect.is_finite_non_empty() && stroke_w.is_finite() && stroke_w > 0.0 && inset_px.is_finite() && color.a > 0 {
                        let path_pad = if matches!(shape, BoxShape::Path(_)) {
                            (-inset_px).max(0.0) + stroke_w
                        } else {
                            0.0
                        };
                        self.flush_scopes_for_shape(rect, shape, inset_px, path_pad);
                        borders::paint_border_shape_styled(
                            &mut self.bufs.defs, &mut self.bufs.body, rect, shape, stroke_w,
                            inset_px, color, border_style, None,
                        );
                    }
                }
            }
            LocalPaintOp::StrokeBoxBorders { local_rect, radius, borders_idx, shape_idx, corner_curve } => {
                if let Some(b) = scene.arenas().box_borders(borders_idx) {
                    let rect = translate_rect(local_rect, wx, wy);
                    if !rect.is_finite_non_empty() || !b.has_visible_border() { return; }
                    let shape = (shape_idx != u32::MAX)
                        .then(|| scene.arenas().shape(shape_idx))
                        .flatten()
                        .filter(|s| !s.is_none());
                    if let Some(sh) = shape {
                        let max_w = b.sides.iter().fold(0.0f32, |acc, s| acc.max(super::writer::safe_radius(s.width)));
                        let path_pad = if matches!(sh, BoxShape::Path(_)) { max_w * 0.5 } else { 0.0 };
                        self.flush_scopes_for_shape(rect, sh, 0.0, path_pad);
                    } else {
                        self.flush_scopes(rect);
                    }
                    sides::paint_box_borders(
                        &mut self.bufs.defs, &mut self.bufs.body,
                        rect, radius, b, shape, corner_curve,
                    );
                }
            }
            LocalPaintOp::DrawFocusRing { local_rect, radius, borders_idx, shape_idx, corner_curve } => {
                if let Some(b) = scene.arenas().box_borders(borders_idx)
                    && let Some(ring) = b.ring
                {
                    let rect = translate_rect(local_rect, wx, wy);
                    if !rect.is_finite_non_empty() || !ring.width.is_finite() || ring.width <= 0.0 || ring.color.a() == 0 {
                        return;
                    }
                    let offset = if ring.offset_width.is_finite() && ring.offset_width > 0.0 {
                        ring.offset_width
                    } else {
                        0.0
                    };
                    let shape = (shape_idx != u32::MAX)
                        .then(|| scene.arenas().shape(shape_idx))
                        .flatten()
                        .filter(|s| !s.is_none());
                    if let Some(sh) = shape {
                        let inset_px = if ring.inset { 0.0 } else { -(offset + ring.width) };
                        let path_pad = if matches!(sh, BoxShape::Path(_)) {
                            if ring.inset { ring.width * 0.5 } else { offset + ring.width }
                        } else {
                            0.0
                        };
                        self.flush_scopes_for_shape(rect, sh, inset_px, path_pad);
                    } else {
                        self.flush_scopes(expanded(rect, ring.width + offset));
                    }
                    borders::paint_focus_ring(
                        &mut self.bufs.defs, &mut self.bufs.body,
                        rect, radius, ring, shape, corner_curve,
                    );
                }
            }
            LocalPaintOp::DrawShapeShadow {
                shape_idx, offset_x, offset_y, blur_radius, spread_radius, color, border_width, inset,
            } => {
                if let Some(shape) = scene.arenas().shape(shape_idx) {
                    let rect = LayoutRect { x: wx, y: wy, width, height };
                    if color.a == 0 || shape.is_none() || !rect.is_finite_non_empty() || !blur_radius.is_finite()
                        || !spread_radius.is_finite() || !offset_x.is_finite() || !offset_y.is_finite()
                        || !border_width.is_finite() {
                        return;
                    }
                    if inset {
                        self.flush_scopes_for_shape(rect, shape, 0.0, 0.0);
                    } else {
                        let shifted = translate_rect(rect, offset_x, offset_y);
                        let blur_pad = nativeview_engine::shape::physical_blur_sigma(blur_radius, 1.0).unwrap_or(0.0) * 4.0;
                        let path_pad = if matches!(shape, BoxShape::Path(_)) { spread_radius.max(0.0) } else { 0.0 };
                        self.flush_scopes_for_shape(shifted, shape, -spread_radius, blur_pad + path_pad);
                    }
                    paint_shape_shadow(
                        &mut self.bufs.defs, &mut self.bufs.body,
                        &mut self.bufs.path_scratch_a, &mut self.bufs.path_scratch_b,
                        rect, shape, offset_x, offset_y, blur_radius, spread_radius,
                        color, border_width, inset,
                    );
                }
            }
            LocalPaintOp::DrawText {
                local_rect, str_off, str_len, font_size, font_weight, text_align, color,
            } => {
                if color.a == 0 { return; }
                let slice = scene.arenas().str_slice(str_off, str_len);
                if slice.is_empty() { return; }
                let rect = translate_rect(local_rect, wx, wy);
                if !rect.is_finite_non_empty() { return; }
                self.flush_scopes(rect);
                text::paint_plain_text(
                    &mut self.bufs.defs, &mut self.bufs.body, &mut self.bufs.text_cache,
                    self.text_engine, rect, slice, font_size,
                    font_weight, text_align, color,
                );
            }
            LocalPaintOp::DrawParagraph { local_rect, para_slot, .. } => {
                if let Some(para) = scene.arenas().paragraph(para_slot) {
                    if para.text.is_empty() { return; }
                    let rect = translate_rect(local_rect, wx, wy);
                    if !rect.is_finite_non_empty() { return; }
                    self.flush_scopes(rect);
                    text::paint_paragraph(
                        &mut self.bufs.defs, &mut self.bufs.body, &mut self.bufs.text_cache,
                        self.text_engine, rect, para,
                    );
                }
            }
            LocalPaintOp::Plugin {
                node_id, local_rect, radius, inherited_text_color, phase, is_rtl,
                is_dark_color_scheme, ..
            } => {
                let Some((store, registry)) = self.plugins else { return };
                let mask = registry.active_phase_mask(store, node_id, phase);
                if mask == 0 { return; }
                let world = translate_rect(local_rect, wx, wy);
                if !world.is_finite_non_empty() { return; }
                self.flush_scopes(world);
                let inherited = ColorRgba::from_u32(inherited_text_color.to_word());
                registry.for_each_in_mask(mask, |sys| {
                    let mut painter = SvgPainter::new(
                        self.bufs, self.text_engine, world, radius, inherited, is_rtl,
                        is_dark_color_scheme,
                    );
                    let _ = sys.paint(store, node_id, &mut painter);
                    painter.finish();
                });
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

fn shadow_bounds(rect: LayoutRect, dx: f32, dy: f32, blur: f32, spread: f32, inset: bool) -> LayoutRect {
    if inset { return rect; }
    let pad = nativeview_engine::shape::physical_blur_sigma(blur, 1.0).unwrap_or(0.0) * 4.0;
    expanded(translate_rect(rect, dx, dy), pad + spread.max(0.0))
}
