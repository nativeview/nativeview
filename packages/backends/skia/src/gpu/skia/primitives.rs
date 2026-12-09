//! Reusable cached Skia drawing primitives shared by `SkiaCanvasRenderer` (flat `DisplayList`)
//! and the retained `CompositorScene` Skia replay.

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::tables::CornerCurve;
use skia_safe::{
    color_filters, BlendMode, Canvas, ClipOp, Color, FilterMode, FontMgr, IRect, Paint,
    PaintStyle, PathBuilder, PathFillType, RRect, Rect,
};

use crate::gpu::renderer_cache::SkiaRendererCaches;
use super::renderer::to_skia_color;
use crate::font::{for_each_bitmap_cell_in_glyph, for_each_bitmap_glyph_pass};
use crate::gpu::shadow_geometry::{
    linear_ctm_scales, physical_blur_sigma, plan_shadow_nine_slice, resolve_inset_geometry,
    InsetGeometry, InsetShadowPathKey, MAX_BLUR_SIGMA,
};
use crate::text::{CosmicTextEngine, TextAlign};
use crate::text_cache::{sanitize_font_size, sanitize_font_weight, wrap_width_from_rect, TextLayoutParams};

/// Returns `(geom_scale, min_axis_scale)` of `canvas`'s current local-to-device 2D affine CTM.
/// Delegates to [`linear_ctm_scales`] (`sx.sqrt() * sy.sqrt()`) to avoid `sx * sy` overflow.
#[inline]
fn canvas_ctm_blur_scales(canvas: &Canvas) -> (f32, f32) {
    let m = canvas.local_to_device_as_3x3();
    linear_ctm_scales(&[m.scale_x(), m.skew_y(), m.skew_x(), m.scale_y(), 0.0, 0.0])
}

/// Returns `true` when `rect` has finite coordinates and strictly positive width and height.
#[inline]
pub fn rect_is_valid(rect: LayoutRect) -> bool {
    rect.is_finite_non_empty()
}

#[inline]
pub(crate) fn safe_radius(radius: f32) -> f32 {
    if radius.is_finite() {
        radius.max(0.0)
    } else {
        0.0
    }
}

pub(crate) struct FramePaints {
    pub(crate) fill: Paint,
    pub(crate) text: Paint,
    pub(crate) image: Paint,
    pub(crate) shadow: Paint,
    pub(crate) gradient: Paint,
}

impl FramePaints {
    pub(crate) fn new() -> Self {
        let mut fill = Paint::default();
        fill.set_anti_alias(true);
        fill.set_style(PaintStyle::Fill);

        let mut text = Paint::default();
        text.set_anti_alias(true);
        text.set_style(PaintStyle::Fill);

        let mut image = Paint::default();
        image.set_anti_alias(true);

        let mut shadow = Paint::default();
        shadow.set_anti_alias(true);
        shadow.set_style(PaintStyle::Fill);

        let mut gradient = Paint::default();
        gradient.set_anti_alias(true);
        gradient.set_style(PaintStyle::Fill);

        Self {
            fill,
            text,
            image,
            shadow,
            gradient,
        }
    }
}

#[inline]
pub(crate) fn apply_clip(canvas: &Canvas, rect: LayoutRect, radius: f32) {
    if !rect.x.is_finite()
        || !rect.y.is_finite()
        || !rect.width.is_finite()
        || !rect.height.is_finite()
    {
        canvas.clip_rect(Rect::from_xywh(0.0, 0.0, 0.0, 0.0), ClipOp::Intersect, false);
        return;
    }
    let w = rect.width.max(0.0);
    let h = rect.height.max(0.0);
    let r = Rect::from_xywh(rect.x, rect.y, w, h);
    let clamped_r = safe_radius(radius).min(w * 0.5).min(h * 0.5);
    if clamped_r > 0.01 {
        canvas.clip_rrect(
            RRect::new_rect_xy(r, clamped_r, clamped_r),
            ClipOp::Intersect,
            true,
        );
    } else {
        canvas.clip_rect(r, ClipOp::Intersect, true);
    }
}

#[inline]
pub(crate) fn draw_fill_rrect(
    canvas: &Canvas,
    paint: &mut Paint,
    rect: LayoutRect,
    radius: f32,
    color: ColorRgba,
) {
    if !rect_is_valid(rect) || color.a == 0 {
        return;
    }
    paint.set_color(to_skia_color(color));
    let r = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
    let clamped_r = safe_radius(radius)
        .min(rect.width * 0.5)
        .min(rect.height * 0.5);
    canvas.draw_rrect(RRect::new_rect_xy(r, clamped_r, clamped_r), paint);
}

#[inline]
/// Fills a uniform CSS border: the border box (corner radius `radius`, clamped to half the short
/// side) minus the padding box (inset by `width`, inner radius `radius - width`, square when that
/// is `<= 0`). A `width` of at least half the short side fills the whole border box. `paint` must
/// be a fill paint. Never a centered stroke: its miter joins and an unclamped width overflow the
/// box, and its outer corner loses the radius when `radius < width / 2`.
pub(crate) fn draw_border_rrect(
    canvas: &Canvas,
    paint: &mut Paint,
    rect: LayoutRect,
    radius: f32,
    width: f32,
    color: ColorRgba,
) {
    if !rect_is_valid(rect) || !width.is_finite() || width <= 0.0 || color.a == 0 {
        return;
    }
    paint.set_color(to_skia_color(color));
    let outer_radius = safe_radius(radius)
        .min(rect.width * 0.5)
        .min(rect.height * 0.5);
    let bounds = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
    let outer = RRect::new_rect_xy(bounds, outer_radius, outer_radius);
    if width * 2.0 >= rect.width.min(rect.height) {
        canvas.draw_rrect(outer, paint);
        return;
    }
    let inner_radius = (outer_radius - width).max(0.0);
    let inner = RRect::new_rect_xy(bounds.with_inset((width, width)), inner_radius, inner_radius);
    canvas.draw_drrect(outer, inner, paint);
}

/// Geometry and appearance parameters shared by outer and inset cached box-shadow drawing.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ShadowDrawParams {
    pub(crate) rect: LayoutRect,
    pub(crate) radius: f32,
    pub(crate) offset_x: f32,
    pub(crate) offset_y: f32,
    pub(crate) blur_radius: f32,
    pub(crate) spread_radius: f32,
    pub(crate) color: ColorRgba,
    pub(crate) corner_curve: CornerCurve,
}

/// Geometry, string slice, typography, and color for [`draw_bitmap_text_skia`] / [`draw_text_cached`].
#[derive(Debug, Clone, Copy)]
pub struct TextDrawParams<'a> {
    /// Clip and layout box in logical coordinates.
    pub rect: LayoutRect,
    /// UTF-8 text string to render.
    pub text: &'a str,
    /// Font size in logical pixels.
    pub font_size: f32,
    /// CSS font weight (`100..=900`).
    pub font_weight: u16,
    /// Horizontal alignment within [`Self::rect`].
    pub text_align: TextAlign,
    /// Foreground RGBA text color.
    pub color: ColorRgba,
}

pub(crate) fn draw_shadow_cached(
    canvas: &Canvas,
    caches: &mut SkiaRendererCaches,
    shadow_paint: &mut Paint,
    params: &ShadowDrawParams,
    use_nine_slice_cache: bool,
) {
    let ShadowDrawParams {
        rect,
        radius,
        offset_x,
        offset_y,
        blur_radius,
        spread_radius,
        color,
        corner_curve,
    } = *params;
    if !rect_is_valid(rect)
        || !offset_x.is_finite()
        || !offset_y.is_finite()
        || !blur_radius.is_finite()
        || !spread_radius.is_finite()
        || color.a == 0
    {
        return;
    }
    let sw = rect.width + spread_radius * 2.0;
    let sh = rect.height + spread_radius * 2.0;
    if !sw.is_finite() || !sh.is_finite() || sw <= 0.0 || sh <= 0.0 {
        return;
    }
    let sx = rect.x + offset_x - spread_radius;
    let sy = rect.y + offset_y - spread_radius;
    if !sx.is_finite() || !sy.is_finite() {
        return;
    }
    let r = safe_radius(radius);
    let base_r = if r > 0.01 {
        (r + spread_radius).max(0.0)
    } else {
        0.0
    };
    let clamped_r = base_r.min(sw * 0.5).min(sh * 0.5);
    let is_continuous = corner_curve == CornerCurve::Continuous && clamped_r > 0.01;

    shadow_paint.set_color(to_skia_color(color));
    let m = canvas.local_to_device_as_3x3();
    let ctm = [m.scale_x(), m.skew_y(), m.skew_x(), m.scale_y(), 0.0, 0.0];
    if use_nine_slice_cache
        && !is_continuous
        && let Some(plan) = plan_shadow_nine_slice(
            &ctm,
            m.has_perspective(),
            sw,
            sh,
            clamped_r,
            blur_radius,
        )
        && let Some(img) = caches.get_or_create_shadow_tile(&plan)
    {
        shadow_paint.set_mask_filter(None);
        let tinted = color.r != 0 || color.g != 0 || color.b != 0;
        if tinted {
            shadow_paint.set_color(Color::WHITE);
            shadow_paint.set_color_filter(color_filters::blend(
                to_skia_color(color),
                BlendMode::SrcIn,
            ));
        }
        let pad_f = plan.pad as f32;
        let center = IRect::from_ltrb(plan.border, plan.border, plan.border + 1, plan.border + 1);
        if (plan.ctm_scale - 1.0).abs() <= 1e-6 {
            let dst = Rect::from_xywh(
                sx - pad_f,
                sy - pad_f,
                plan.phys_w + 2.0 * pad_f,
                plan.phys_h + 2.0 * pad_f,
            );
            canvas.draw_image_nine(img, center, dst, FilterMode::Linear, Some(shadow_paint));
        } else {
            let dst = Rect::from_xywh(
                -pad_f,
                -pad_f,
                plan.phys_w + 2.0 * pad_f,
                plan.phys_h + 2.0 * pad_f,
            );
            canvas.save();
            canvas.translate((sx, sy));
            let inv = 1.0 / plan.ctm_scale;
            canvas.scale((inv, inv));
            canvas.draw_image_nine(img, center, dst, FilterMode::Linear, Some(shadow_paint));
            canvas.restore();
        }
        if tinted {
            shadow_paint.set_color_filter(None);
        }
        return;
    }
    let (ctm_scale, _) = linear_ctm_scales(&ctm);
    if let Some(phys_sigma) = physical_blur_sigma(blur_radius, ctm_scale) {
        let logical_sigma = phys_sigma / ctm_scale;
        shadow_paint.set_mask_filter(caches.get_or_create_blur_filter(logical_sigma));
    } else {
        shadow_paint.set_mask_filter(None);
    }
    if is_continuous {
        let path = super::shapes::build_continuous_rrect_path(
            LayoutRect { x: sx, y: sy, width: sw, height: sh },
            clamped_r,
        );
        canvas.draw_path(&path, shadow_paint);
    } else {
        let sr = Rect::from_xywh(sx, sy, sw, sh);
        canvas.draw_rrect(RRect::new_rect_xy(sr, clamped_r, clamped_r), shadow_paint);
    }
}

pub(crate) fn draw_inset_shadow_cached(
    canvas: &Canvas,
    caches: &mut SkiaRendererCaches,
    shadow_paint: &mut Paint,
    params: &ShadowDrawParams,
    border_width: f32,
) {
    let ShadowDrawParams {
        rect,
        radius,
        offset_x,
        offset_y,
        blur_radius,
        spread_radius,
        color,
        corner_curve,
    } = *params;
    if color.a == 0 {
        return;
    }
    let (ctm_scale, min_axis_scale) = canvas_ctm_blur_scales(canvas);
    if ctm_scale <= 0.0 {
        return;
    }
    let phys_sigma = physical_blur_sigma(blur_radius, ctm_scale);
    let eff_min_axis = min_axis_scale.max(1e-3);
    let capped_phys_sigma = phys_sigma.unwrap_or(0.0).min(MAX_BLUR_SIGMA);
    let blur_margin = if phys_sigma.is_some() {
        (capped_phys_sigma * 4.0 + 2.0) / eff_min_axis
    } else {
        1.0 / eff_min_axis
    };

    let (inner_rect, inner_r, hole_rect, base_hole_r) = match resolve_inset_geometry(
        rect,
        radius,
        border_width,
        offset_x,
        offset_y,
        blur_radius,
        spread_radius,
        1.0,
        blur_margin,
    ) {
        InsetGeometry::Empty => return,
        InsetGeometry::SolidFill {
            inner_rect,
            inner_radius,
        } => {
            shadow_paint.set_color(to_skia_color(color));
            shadow_paint.set_mask_filter(None);
            if corner_curve == CornerCurve::Continuous && inner_radius > 0.01 {
                let path = super::shapes::build_continuous_rrect_path(inner_rect, inner_radius);
                canvas.draw_path(&path, shadow_paint);
            } else {
                let padding_rrect = RRect::new_rect_xy(
                    Rect::from_xywh(inner_rect.x, inner_rect.y, inner_rect.width, inner_rect.height),
                    inner_radius,
                    inner_radius,
                );
                canvas.draw_rrect(padding_rrect, shadow_paint);
            }
            return;
        }
        InsetGeometry::Ring {
            inner_rect,
            inner_radius,
            hole_rect,
            base_hole_r,
        } => (inner_rect, inner_radius, hole_rect, base_hole_r),
    };

    canvas.save();
    super::shapes::apply_clip_curved(canvas, inner_rect, inner_r, corner_curve);
    shadow_paint.set_color(to_skia_color(color));
    if let Some(sigma) = phys_sigma {
        let logical_sigma = sigma / ctm_scale;
        shadow_paint.set_mask_filter(caches.get_or_create_blur_filter(logical_sigma));
    } else {
        shadow_paint.set_mask_filter(None);
    }

    // Outset bounded by `MAX_BLUR_SIGMA` converted into logical units via `min_axis_scale`.
    let outset = (capped_phys_sigma * 4.0 + 4.0) / eff_min_axis;
    let outer_l = inner_rect.x.min(hole_rect.x) - outset;
    let outer_t = inner_rect.y.min(hole_rect.y) - outset;
    let outer_r = (inner_rect.x + inner_rect.width).max(hole_rect.x + hole_rect.width) + outset;
    let outer_b = (inner_rect.y + inner_rect.height).max(hole_rect.y + hole_rect.height) + outset;
    if !outer_l.is_finite()
        || !outer_t.is_finite()
        || !outer_r.is_finite()
        || !outer_b.is_finite()
        || !(outer_r - outer_l).is_finite()
        || !(outer_b - outer_t).is_finite()
    {
        canvas.restore();
        return;
    }
    let clamped_hole_r = base_hole_r
        .min(hole_rect.width * 0.5)
        .min(hole_rect.height * 0.5);
    let hole_curve = if clamped_hole_r > 0.01 {
        corner_curve
    } else {
        CornerCurve::Circular
    };
    if phys_sigma.is_some()
        && let Some(path_key) = InsetShadowPathKey::new(
            outer_l - inner_rect.x,
            outer_t - inner_rect.y,
            outer_r - inner_rect.x,
            outer_b - inner_rect.y,
            hole_rect.x - inner_rect.x,
            hole_rect.y - inner_rect.y,
            hole_rect.width,
            hole_rect.height,
            clamped_hole_r,
            hole_curve,
        )
    {
        let local_outer = RRect::new_rect(Rect::from_ltrb(
            outer_l - inner_rect.x,
            outer_t - inner_rect.y,
            outer_r - inner_rect.x,
            outer_b - inner_rect.y,
        ));
        let local_hole = LayoutRect {
            x: hole_rect.x - inner_rect.x,
            y: hole_rect.y - inner_rect.y,
            width: hole_rect.width,
            height: hole_rect.height,
        };
        let path = caches.get_or_create_inset_shadow_path(
            path_key,
            local_outer,
            local_hole,
            clamped_hole_r,
            hole_curve,
        );
        canvas.translate((inner_rect.x, inner_rect.y));
        canvas.draw_path(path, shadow_paint);
    } else if hole_curve == CornerCurve::Continuous {
        let mut pb = PathBuilder::new_with_fill_type(PathFillType::EvenOdd);
        pb.add_rect(Rect::from_ltrb(outer_l, outer_t, outer_r, outer_b), None, None);
        super::shapes::append_continuous_rrect(&mut pb, hole_rect, clamped_hole_r);
        canvas.draw_path(&pb.detach(), shadow_paint);
    } else {
        let outer_rrect = RRect::new_rect(Rect::from_ltrb(outer_l, outer_t, outer_r, outer_b));
        let hole_rrect = RRect::new_rect_xy(
            Rect::from_xywh(hole_rect.x, hole_rect.y, hole_rect.width, hole_rect.height),
            clamped_hole_r,
            clamped_hole_r,
        );
        canvas.draw_drrect(outer_rrect, hole_rrect, shadow_paint);
    }
    canvas.restore();
}

/// Renders embedded 5x7 bitmap fallback glyphs onto a Skia `Canvas` when zero system fonts are
/// installed or when a font file fails to decode (layout & faux-bold `+1.0` geometry from
/// `font::for_each_bitmap_glyph_pass`).
pub fn draw_bitmap_text_skia(
    canvas: &Canvas,
    paint: &mut Paint,
    params: &TextDrawParams<'_>,
) {
    let TextDrawParams {
        rect,
        text,
        font_size,
        font_weight,
        text_align,
        color,
    } = *params;
    if text.is_empty() || !rect_is_valid(rect) || color.a == 0 {
        return;
    }
    let fs = sanitize_font_size(font_size);
    let weight = sanitize_font_weight(font_weight);

    let prev_aa = paint.is_anti_alias();
    paint.set_anti_alias(false);
    paint.set_color(to_skia_color(color));
    let clip = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
    canvas.save();
    canvas.clip_rect(clip, ClipOp::Intersect, false);

    for_each_bitmap_glyph_pass(rect, text, fs, weight, text_align, |gx, gy, gw, gh, bitmap| {
        for_each_bitmap_cell_in_glyph(gx, gy, gw, gh, bitmap, |rx, ry, cw, ch| {
            canvas.draw_rect(Rect::from_xywh(rx, ry, cw, ch), paint);
        });
    });

    canvas.restore();
    paint.set_anti_alias(prev_aa);
}

pub(crate) fn draw_text_cached(
    canvas: &Canvas,
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    caches: &mut SkiaRendererCaches,
    text_paint: &mut Paint,
    params: &TextDrawParams<'_>,
) {
    let TextDrawParams {
        rect,
        text,
        font_size,
        font_weight,
        text_align,
        color,
    } = *params;
    if text.is_empty() || !rect_is_valid(rect) || color.a == 0 {
        return;
    }
    if !text_engine.has_system_fonts() {
        draw_bitmap_text_skia(canvas, text_paint, params);
        return;
    }
    let wrap_width = wrap_width_from_rect(rect.width);
    let layout_params = TextLayoutParams::new(font_size, font_weight, text_align, wrap_width, rect.width);
    let Some(blob) = caches.get_or_build_text_blob(font_mgr, text_engine, text, layout_params) else {
        // If typeface decoding failed (e.g. corrupt font file), degrade gracefully to the
        // embedded 5x7 bitmap fallback so text never silently vanishes.
        draw_bitmap_text_skia(canvas, text_paint, params);
        return;
    };
    text_paint.set_color(to_skia_color(color));
    let clip = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
    canvas.save();
    canvas.clip_rect(clip, ClipOp::Intersect, true);
    canvas.draw_text_blob(&blob, (rect.x, rect.y), text_paint);
    canvas.restore();
}

