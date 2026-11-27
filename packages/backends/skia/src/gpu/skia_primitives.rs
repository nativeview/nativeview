//! Reusable cached Skia drawing primitives shared by `SkiaCanvasRenderer` (flat `DisplayList`)
//! and the retained `CompositorScene` Skia replay (`--features skia`).

use nve_abi::ColorRgba;
use nve_components::tables::ImageFit;
use nve_engine::LayoutRect;
use nve_store::{NodeId as StoreNodeId, NodeStore, Rgba, TableEventBus};
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
use skia_safe::gpu::DirectContext;
use skia_safe::{
    canvas::SrcRectConstraint, Canvas, ClipOp, FilterMode, FontMgr, MipmapMode, Paint, PaintStyle,
    RRect, Rect, SamplingOptions,
};

use super::renderer_cache::SkiaRendererCaches;
use super::skia_renderer::to_skia_color;
use crate::font::{bitmap_font_metrics, glyph_bitmap, GLYPH_HEIGHT, GLYPH_WIDTH};
use crate::image_cache::{compute_image_placement, ImageCache};
use crate::table_system::SkiaTableRegistry;
use crate::text::{CosmicTextEngine, TextAlign};
use crate::text_cache::{sanitize_font_size, sanitize_font_weight, wrap_width_from_rect};

#[inline]
pub(crate) fn rect_is_valid(rect: LayoutRect) -> bool {
    rect.x.is_finite()
        && rect.y.is_finite()
        && rect.width.is_finite()
        && rect.height.is_finite()
        && rect.width > 0.0
        && rect.height > 0.0
}

#[inline]
fn safe_radius(radius: f32) -> f32 {
    if radius.is_finite() {
        radius.max(0.0)
    } else {
        0.0
    }
}

pub(crate) struct FramePaints {
    pub(crate) fill: Paint,
    pub(crate) stroke: Paint,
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

        let mut stroke = Paint::default();
        stroke.set_anti_alias(true);
        stroke.set_style(PaintStyle::Stroke);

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
            stroke,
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
pub(crate) fn draw_stroke_rrect(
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
    paint.set_stroke_width(width);
    paint.set_color(to_skia_color(color));
    let half = (width * 0.5).min(rect.width * 0.5).min(rect.height * 0.5);
    let inset_w = (rect.width - half * 2.0).max(0.0);
    let inset_h = (rect.height - half * 2.0).max(0.0);
    let r = Rect::from_xywh(rect.x + half, rect.y + half, inset_w, inset_h);
    let clamped_r = (safe_radius(radius) - half)
        .max(0.0)
        .min(inset_w * 0.5)
        .min(inset_h * 0.5);
    canvas.draw_rrect(RRect::new_rect_xy(r, clamped_r, clamped_r), paint);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_shadow_cached(
    canvas: &Canvas,
    caches: &mut SkiaRendererCaches,
    shadow_paint: &mut Paint,
    rect: LayoutRect,
    radius: f32,
    offset_x: f32,
    offset_y: f32,
    blur_radius: f32,
    spread_radius: f32,
    color: ColorRgba,
) {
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
    shadow_paint.set_color(to_skia_color(color));
    if blur_radius > 0.5 {
        let sigma = (blur_radius * 0.5).max(0.5);
        shadow_paint.set_mask_filter(caches.get_or_create_blur_filter(sigma));
    } else {
        shadow_paint.set_mask_filter(None);
    }
    let sr = Rect::from_xywh(
        rect.x + offset_x - spread_radius,
        rect.y + offset_y - spread_radius,
        sw,
        sh,
    );
    let r = safe_radius(radius);
    let base_r = if r > 0.01 {
        (r + spread_radius).max(0.0)
    } else {
        0.0
    };
    let clamped_r = base_r.min(sw * 0.5).min(sh * 0.5);
    canvas.draw_rrect(RRect::new_rect_xy(sr, clamped_r, clamped_r), shadow_paint);
}

/// Renders embedded 5x7 bitmap fallback glyphs onto a Skia `Canvas` when zero system fonts are
/// installed (matching software `draw_bitmap_text` geometry and faux-bold weight >= 600).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_bitmap_text_skia(
    canvas: &Canvas,
    paint: &mut Paint,
    rect: LayoutRect,
    text: &str,
    font_size: f32,
    font_weight: u16,
    text_align: TextAlign,
    color: ColorRgba,
) {
    if text.is_empty() || !rect_is_valid(rect) || color.a == 0 {
        return;
    }
    let fs = sanitize_font_size(font_size);
    let weight = sanitize_font_weight(font_weight);
    let metrics = bitmap_font_metrics(fs);
    let cell_w = metrics.glyph_w / GLYPH_WIDTH as f32;
    let cell_h = metrics.glyph_h / GLYPH_HEIGHT as f32;
    let faux_bold = weight >= 600;
    let vertical_pad = if !text.contains('\n') && rect.height > metrics.glyph_h {
        ((rect.height - metrics.glyph_h) * 0.5).min(fs * 0.25)
    } else {
        0.0
    };

    paint.set_color(to_skia_color(color));
    let clip = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
    canvas.save();
    canvas.clip_rect(clip, ClipOp::Intersect, false);

    let mut cursor_y = rect.y + vertical_pad;
    let passes: &[f32] = if faux_bold { &[0.0, 0.75] } else { &[0.0] };

    for line in text.split('\n') {
        let char_count = line.chars().count();
        let line_w = if char_count == 0 {
            0.0
        } else {
            (char_count as f32) * metrics.advance_x - (metrics.advance_x - metrics.glyph_w).max(0.0)
        };
        let align_offset = match text_align {
            TextAlign::Left => 0.0,
            TextAlign::Center => ((rect.width - line_w) * 0.5).max(0.0),
            TextAlign::Right => (rect.width - line_w).max(0.0),
        };
        let mut cursor_x = rect.x + align_offset;
        for ch in line.chars() {
            if ch != ' ' {
                let bitmap = glyph_bitmap(ch);
                for &dx in passes {
                    let gx = cursor_x + dx;
                    for (row_idx, &row_bits) in bitmap.iter().enumerate() {
                        if row_bits == 0 {
                            continue;
                        }
                        let ry = cursor_y + row_idx as f32 * cell_h;
                        for col_idx in 0..GLYPH_WIDTH {
                            if ((row_bits >> (GLYPH_WIDTH - 1 - col_idx)) & 1) != 0 {
                                let rx = gx + col_idx as f32 * cell_w;
                                canvas.draw_rect(Rect::from_xywh(rx, ry, cell_w, cell_h), paint);
                            }
                        }
                    }
                }
            }
            cursor_x += metrics.advance_x;
        }
        cursor_y += metrics.line_height;
    }

    canvas.restore();
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_text_cached(
    canvas: &Canvas,
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    caches: &mut SkiaRendererCaches,
    text_paint: &mut Paint,
    rect: LayoutRect,
    text: &str,
    font_size: f32,
    font_weight: u16,
    text_align: TextAlign,
    color: ColorRgba,
) {
    if text.is_empty() || !rect_is_valid(rect) || color.a == 0 {
        return;
    }
    if !text_engine.has_system_fonts() {
        draw_bitmap_text_skia(
            canvas, text_paint, rect, text, font_size, font_weight, text_align, color,
        );
        return;
    }
    let wrap_width = wrap_width_from_rect(rect.width);
    let Some(blob) = caches.get_or_build_text_blob(
        font_mgr,
        text_engine,
        text,
        font_size,
        font_weight,
        text_align,
        wrap_width,
        rect.width,
    ) else {
        return;
    };
    text_paint.set_color(to_skia_color(color));
    let clip = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
    canvas.save();
    canvas.clip_rect(clip, ClipOp::Intersect, true);
    canvas.draw_text_blob(&blob, (rect.x, rect.y), text_paint);
    canvas.restore();
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_image_cached(
    canvas: &Canvas,
    caches: &mut SkiaRendererCaches,
    image_paint: &Paint,
    rect: LayoutRect,
    radius: f32,
    src: &str,
    fit: ImageFit,
    context_tag: u32,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    direct_context: Option<&mut DirectContext>,
) {
    if !rect_is_valid(rect) {
        return;
    }
    let Ok(decoded) = ImageCache::shared().get_or_decode(src) else {
        return;
    };
    let Some(placement) = compute_image_placement(rect, decoded.width, decoded.height, fit) else {
        return;
    };
    let Some(sk_img) = caches.get_or_upload_image(
        &decoded,
        context_tag,
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        direct_context,
    ) else {
        return;
    };

    canvas.save();
    apply_clip(canvas, rect, radius);
    let src_r = Rect::from_xywh(
        placement.src_x,
        placement.src_y,
        placement.src_w,
        placement.src_h,
    );
    let dst_r = Rect::from_xywh(
        placement.dst_x,
        placement.dst_y,
        placement.dst_w,
        placement.dst_h,
    );
    let filter = if (placement.dst_w - placement.src_w).abs() < 0.01
        && (placement.dst_h - placement.src_h).abs() < 0.01
    {
        FilterMode::Nearest
    } else {
        FilterMode::Linear
    };
    canvas.draw_image_rect_with_sampling_options(
        &sk_img,
        Some((&src_r, SrcRectConstraint::Strict)),
        dst_r,
        SamplingOptions::new(filter, MipmapMode::None),
        image_paint,
    );
    canvas.restore();
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_plugin_cached(
    canvas: &Canvas,
    caches: &mut SkiaRendererCaches,
    image_paint: &Paint,
    node_id: StoreNodeId,
    plugin_epoch: u64,
    rect: LayoutRect,
    scale: f32,
    inherited_text_color: Rgba,
    store: &NodeStore,
    registry: &SkiaTableRegistry,
    events: &mut TableEventBus,
    context_tag: u32,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    direct_context: Option<&mut DirectContext>,
) {
    if !rect_is_valid(rect) || !scale.is_finite() || scale <= 0.0 {
        return;
    }
    let max_dim = (rect.width * scale).max(rect.height * scale);
    let eff_scale = if max_dim > 4096.0 {
        scale * (4096.0 / max_dim)
    } else {
        scale
    };
    let pw = (rect.width * eff_scale).round().clamp(1.0, 4096.0) as u32;
    let ph = (rect.height * eff_scale).round().clamp(1.0, 4096.0) as u32;
    let Some(img) = caches.get_or_render_plugin(
        node_id,
        plugin_epoch,
        pw,
        ph,
        eff_scale,
        inherited_text_color,
        store,
        registry,
        events,
        context_tag,
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        direct_context,
    ) else {
        return;
    };
    let dst = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
    canvas.draw_image_rect_with_sampling_options(
        &img,
        None,
        dst,
        SamplingOptions::new(FilterMode::Linear, MipmapMode::None),
        image_paint,
    );
}
