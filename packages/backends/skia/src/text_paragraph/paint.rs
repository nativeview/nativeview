//! Software rasterization and Skia `TextBlob` shaping for multi-run [`SceneParagraph`]s.

use std::sync::Arc;

use cosmic_text::SwashContent;
use nve_abi::{ColorRgba, TextRunFlags, Xxh64Hasher};
use nve_engine::LayoutRect;
use nve_tables::tables::TextDecoration;

use super::{
    build_paragraph_buffer, effective_paragraph_align, vertical_align_shift, SkiaParagraphGlyph,
    SkiaShapedParagraph,
};
use crate::raster::{
    blend_color_glyph, blend_mask_glyph, blend_subpixel_glyph, draw_bitmap_text, PixelBuffer,
};
use crate::retained::paragraph_arena::SceneParagraph;
use crate::text::CosmicTextEngine;
use crate::text_cache::{
    canonical_f32, line_align_offset_logical, sanitize_font_size, sanitize_font_weight,
    sanitize_scale, wrap_width_from_rect, CachedGlyphImage,
};
use crate::FOCUS_RING_COLOR;

type PositionedParagraphGlyph = (i32, i32, u32, u32, SwashContent, Arc<[u8]>, ColorRgba);

/// Bounded software-paint cache entry for one shaped & rasterized multi-run [`SceneParagraph`].
#[derive(Debug, Clone)]
pub(crate) struct CachedParagraphPaint {
    paint_hash: u64,
    width_bits: u32,
    scale_bits: u32,
    bg_rects: Vec<(LayoutRect, ColorRgba)>,
    decor_rects: Vec<(LayoutRect, ColorRgba)>,
    focus_rects: Vec<LayoutRect>,
    positioned: Vec<PositionedParagraphGlyph>,
}

#[inline]
fn para_paint_cache_key(paint_hash: u64, width_bits: u32, scale_bits: u32) -> u64 {
    let mut h = Xxh64Hasher::new(0x5041_494E);
    h.update(&paint_hash.to_le_bytes());
    h.update_u32(width_bits);
    h.update_u32(scale_bits);
    h.digest()
}

/// Appends background, underline, strikethrough, and focus rects for one laid-out visual line.
#[allow(clippy::too_many_arguments)]
fn collect_line_span_rects(
    glyphs: &[cosmic_text::LayoutGlyph],
    para: &SceneParagraph,
    align_x: f32,
    line_top: f32,
    line_y: f32,
    line_height: f32,
    bg_rects: &mut Vec<(LayoutRect, ColorRgba)>,
    decor_rects: &mut Vec<(LayoutRect, ColorRgba)>,
    focus_rects: &mut Vec<LayoutRect>,
) {
    let mut i = 0usize;
    while i < glyphs.len() {
        let run_idx = glyphs[i].metadata;
        let Some(run) = para.runs.get(run_idx) else {
            i += 1;
            continue;
        };
        let mut x0 = align_x + glyphs[i].x;
        let mut x1 = x0 + glyphs[i].w.max(0.0);
        let mut j = i + 1;
        while j < glyphs.len() && glyphs[j].metadata == run_idx {
            let gx0 = align_x + glyphs[j].x;
            let gx1 = gx0 + glyphs[j].w.max(0.0);
            x0 = x0.min(gx0);
            x1 = x1.max(gx1);
            j += 1;
        }
        let seg_w = x1 - x0;
        if seg_w > 0.0 && seg_w.is_finite() {
            let hidden = run.run_flags.contains(TextRunFlags::HIDDEN);
            let bg = ColorRgba::from_u32(run.background);
            if !hidden && bg.a > 0 {
                bg_rects.push((
                    LayoutRect {
                        x: x0,
                        y: line_top,
                        width: seg_w,
                        height: line_height,
                    },
                    bg,
                ));
            }
            let fg = ColorRgba::from_u32(run.color);
            let fs = sanitize_font_size(run.font_size);
            let vshift = vertical_align_shift(run.vertical_align, fs);
            if !hidden && fg.a > 0 {
                let thickness = (fs * 0.075).max(1.0);
                let deco = TextDecoration::from_bits_truncate(run.text_decoration);
                if deco.contains(TextDecoration::UNDERLINE) {
                    decor_rects.push((
                        LayoutRect {
                            x: x0,
                            y: line_y + vshift + (fs * 0.14).max(1.5),
                            width: seg_w,
                            height: thickness,
                        },
                        fg,
                    ));
                }
                if deco.contains(TextDecoration::LINE_THROUGH) {
                    decor_rects.push((
                        LayoutRect {
                            x: x0,
                            y: line_y + vshift - fs * 0.30,
                            width: seg_w,
                            height: thickness,
                        },
                        fg,
                    ));
                }
            }
            if para.is_run_focused(run_idx) {
                focus_rects.push(LayoutRect {
                    x: (x0 - 1.0).max(0.0),
                    y: line_top,
                    width: seg_w + 2.0,
                    height: line_height,
                });
            }
        }
        i = j;
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn fill_clamped_logical_rect(
    buf: &mut PixelBuffer,
    origin: LayoutRect,
    local: LayoutRect,
    scale: f32,
    color: ColorRgba,
    opacity: f32,
    min_x: i32,
    min_y: i32,
    max_x: i32,
    max_y: i32,
) {
    if color.a == 0 || opacity <= 0.0 || local.width <= 0.0 || local.height <= 0.0 {
        return;
    }
    let px0 = (((origin.x + local.x) * scale).floor() as i32).clamp(min_x, max_x);
    let py0 = (((origin.y + local.y) * scale).floor() as i32).clamp(min_y, max_y);
    let px1 = (((origin.x + local.x + local.width) * scale).ceil() as i32).clamp(min_x, max_x);
    let py1 = (((origin.y + local.y + local.height) * scale).ceil() as i32).clamp(min_y, max_y);
    if px0 >= px1 || py0 >= py1 {
        return;
    }
    for py in py0..py1 {
        buf.blend_span(py, px0, px1, color, opacity);
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn stroke_focus_box_software(
    buf: &mut PixelBuffer,
    origin: LayoutRect,
    local: LayoutRect,
    scale: f32,
    opacity: f32,
    min_x: i32,
    min_y: i32,
    max_x: i32,
    max_y: i32,
) {
    let t = 1.5f32;
    for edge in [
        LayoutRect {
            x: local.x,
            y: local.y,
            width: local.width,
            height: t,
        },
        LayoutRect {
            x: local.x,
            y: local.y + (local.height - t).max(0.0),
            width: local.width,
            height: t,
        },
        LayoutRect {
            x: local.x,
            y: local.y,
            width: t,
            height: local.height,
        },
        LayoutRect {
            x: local.x + (local.width - t).max(0.0),
            y: local.y,
            width: t,
            height: local.height,
        },
    ] {
        fill_clamped_logical_rect(
            buf,
            origin,
            edge,
            scale,
            FOCUS_RING_COLOR,
            opacity,
            min_x,
            min_y,
            max_x,
            max_y,
        );
    }
}

impl CosmicTextEngine {
    /// Software-rasterizes a multi-run [`SceneParagraph`] into `buf` with per-run backgrounds,
    /// colors, styles, decorations, visibility hiding, and optional inline focus rings.
    #[allow(clippy::too_many_arguments)]
    pub fn rasterize_paragraph_software(
        &self,
        buf: &mut PixelBuffer,
        rect: LayoutRect,
        para: &SceneParagraph,
        scale_factor: f32,
        opacity: f32,
        phys_clip: Option<[i32; 4]>,
    ) {
        if para.text.is_empty()
            || para.runs.is_empty()
            || !rect.x.is_finite()
            || !rect.y.is_finite()
            || !rect.width.is_finite()
            || !rect.height.is_finite()
            || !opacity.is_finite()
            || rect.width <= 0.0
            || rect.height <= 0.0
            || opacity <= 0.0
        {
            return;
        }
        let scale = sanitize_scale(scale_factor);
        let align = effective_paragraph_align(para.span.text_align, para.span.base_direction);
        if !self.has_system_fonts() {
            let r0 = &para.runs[0];
            draw_bitmap_text(
                buf,
                rect,
                &para.text,
                sanitize_font_size(r0.font_size),
                sanitize_font_weight(r0.font_weight),
                align,
                scale,
                ColorRgba::from_u32(r0.color),
                opacity,
                phys_clip,
            );
            return;
        }

        let buf_w = buf.width() as i32;
        let buf_h = buf.height() as i32;
        if buf_w <= 0 || buf_h <= 0 {
            return;
        }
        let origin_x = (rect.x * scale).round() as i32;
        let origin_y = (rect.y * scale).round() as i32;
        let clip_x0 = (rect.x * scale).floor() as i32;
        let clip_y0 = (rect.y * scale).floor() as i32;
        let clip_x1 = ((rect.x + rect.width) * scale).ceil() as i32;
        let clip_y1 = ((rect.y + rect.height) * scale).ceil() as i32;
        let (min_x, min_y, max_x, max_y) = match phys_clip {
            Some([px0, py0, px1, py1]) => (
                clip_x0.max(px0).max(0),
                clip_y0.max(py0).max(0),
                clip_x1.min(px1).min(buf_w),
                clip_y1.min(py1).min(buf_h),
            ),
            None => (
                clip_x0.max(0),
                clip_y0.max(0),
                clip_x1.min(buf_w),
                clip_y1.min(buf_h),
            ),
        };
        if min_x >= max_x || min_y >= max_y {
            return;
        }

        let opacity_clamped = opacity.clamp(0.0, 1.0);
        let opacity_u32 = (opacity_clamped * 255.0).round() as u32;
        let width_bits = canonical_f32(rect.width).to_bits();
        let scale_bits = canonical_f32(scale).to_bits();
        let cache_key = para_paint_cache_key(para.paint_hash, width_bits, scale_bits);

        let cached = {
            let mut cache = self
                .para_paint_cache
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            cache
                .get_mut(&cache_key)
                .filter(|entry| {
                    entry.paint_hash == para.paint_hash
                        && entry.width_bits == width_bits
                        && entry.scale_bits == scale_bits
                })
                .cloned()
        };

        let shaped = if let Some(hit) = cached {
            hit
        } else {
            let view = para.as_view();
            let wrap_w = wrap_width_from_rect(rect.width);
            let mut bg_rects = Vec::new();
            let mut decor_rects = Vec::new();
            let mut focus_rects = Vec::new();
            let mut positioned = Vec::new();

            {
                let mut font_system = self.lock_font_system();
                let Some(buffer) = build_paragraph_buffer(&mut font_system, &view, wrap_w) else {
                    return;
                };
                let mut swash_cache = self
                    .swash_cache
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let mut glyph_images = self
                    .glyph_images
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());

                for (line_idx, layout_run) in buffer.layout_runs().enumerate() {
                    if view.max_lines > 0 && line_idx >= view.max_lines as usize {
                        break;
                    }
                    let align_x = line_align_offset_logical(align, rect.width, layout_run.line_w);
                    collect_line_span_rects(
                        layout_run.glyphs,
                        para,
                        align_x,
                        layout_run.line_top,
                        layout_run.line_y,
                        layout_run.line_height,
                        &mut bg_rects,
                        &mut decor_rects,
                        &mut focus_rects,
                    );
                    for glyph in layout_run.glyphs {
                        let Some(run) = para.runs.get(glyph.metadata) else {
                            continue;
                        };
                        if run.run_flags.contains(TextRunFlags::HIDDEN) {
                            continue;
                        }
                        let color = ColorRgba::from_u32(run.color);
                        if color.a == 0 {
                            continue;
                        }
                        let vshift = vertical_align_shift(
                            run.vertical_align,
                            sanitize_font_size(run.font_size),
                        );
                        let origin_px = (align_x * scale, (layout_run.line_y + vshift) * scale);
                        let physical = glyph.physical(origin_px, scale);
                        let cached_img =
                            if let Some(hit) = glyph_images.get_mut(&physical.cache_key) {
                                hit.clone()
                            } else {
                                let built = swash_cache
                                    .get_image_uncached(&mut font_system, physical.cache_key)
                                    .filter(|img| {
                                        img.placement.width > 0 && img.placement.height > 0
                                    })
                                    .map(|img| CachedGlyphImage {
                                        left: img.placement.left,
                                        top: img.placement.top,
                                        width: img.placement.width,
                                        height: img.placement.height,
                                        content: img.content,
                                        data: Arc::from(img.data.as_slice()),
                                    });
                                let bytes = 64 + built.as_ref().map_or(0, |b| b.data.len());
                                glyph_images.insert(physical.cache_key, built.clone(), bytes);
                                built
                            };
                        if let Some(img) = cached_img {
                            positioned.push((
                                physical.x + img.left,
                                physical.y - img.top,
                                img.width,
                                img.height,
                                img.content,
                                img.data,
                                color,
                            ));
                        }
                    }
                }
            }

            let approx_bytes = 96
                + bg_rects.len() * 24
                + decor_rects.len() * 24
                + focus_rects.len() * 16
                + positioned.len() * 48;
            let entry = Arc::new(CachedParagraphPaint {
                paint_hash: para.paint_hash,
                width_bits,
                scale_bits,
                bg_rects,
                decor_rects,
                focus_rects,
                positioned,
            });
            let mut cache = self
                .para_paint_cache
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            cache.insert(cache_key, Arc::clone(&entry), approx_bytes);
            entry
        };

        let bg_rects = &shaped.bg_rects;
        let decor_rects = &shaped.decor_rects;
        let focus_rects = &shaped.focus_rects;
        let positioned = &shaped.positioned;

        for &(r, bg) in bg_rects {
            fill_clamped_logical_rect(
                buf,
                rect,
                r,
                scale,
                bg,
                opacity_clamped,
                min_x,
                min_y,
                max_x,
                max_y,
            );
        }

        let stride = buf_w as usize;
        let pixels = buf.pixels_mut();
        for (px, py, gw_u32, gh_u32, content, data, color) in positioned {
            let base_alpha = ((color.a as f32) * opacity_clamped).round() as u32;
            if base_alpha == 0 && opacity_u32 == 0 {
                continue;
            }
            let gx = origin_x + *px;
            let gy = origin_y + *py;
            let dst_x0 = gx.max(min_x);
            let dst_y0 = gy.max(min_y);
            let dst_x1 = (gx + *gw_u32 as i32).min(max_x);
            let dst_y1 = (gy + *gh_u32 as i32).min(max_y);
            if dst_x0 >= dst_x1 || dst_y0 >= dst_y1 {
                continue;
            }
            let src_x = (dst_x0 - gx) as usize;
            let src_y = (dst_y0 - gy) as usize;
            let span_w = (dst_x1 - dst_x0) as usize;
            let rows = (dst_y1 - dst_y0) as usize;
            let gw = *gw_u32 as usize;
            match content {
                SwashContent::Mask => blend_mask_glyph(
                    pixels,
                    stride,
                    data,
                    gw,
                    dst_x0 as usize,
                    dst_y0 as usize,
                    src_x,
                    src_y,
                    span_w,
                    rows,
                    *color,
                    base_alpha,
                ),
                SwashContent::SubpixelMask => blend_subpixel_glyph(
                    pixels,
                    stride,
                    data,
                    gw,
                    dst_x0 as usize,
                    dst_y0 as usize,
                    src_x,
                    src_y,
                    span_w,
                    rows,
                    *color,
                    base_alpha,
                ),
                SwashContent::Color => blend_color_glyph(
                    pixels,
                    stride,
                    data,
                    gw,
                    dst_x0 as usize,
                    dst_y0 as usize,
                    src_x,
                    src_y,
                    span_w,
                    rows,
                    opacity_u32,
                ),
            }
        }

        for &(r, fg) in decor_rects {
            fill_clamped_logical_rect(
                buf,
                rect,
                r,
                scale,
                fg,
                opacity_clamped,
                min_x,
                min_y,
                max_x,
                max_y,
            );
        }
        for &r in focus_rects {
            stroke_focus_box_software(
                buf,
                rect,
                r,
                scale,
                opacity_clamped,
                min_x,
                min_y,
                max_x,
                max_y,
            );
        }
    }

    /// Shapes a multi-run [`SceneParagraph`] into per-color logical glyphs and decoration/highlight
    /// rectangles for Skia `TextBlob` assembly (`--features skia`).
    pub fn shape_paragraph_for_skia(
        &self,
        para: &SceneParagraph,
        box_width: f32,
        out: &mut SkiaShapedParagraph,
    ) -> bool {
        out.clear();
        if para.text.is_empty() || para.runs.is_empty() || !self.has_system_fonts() {
            return self.has_system_fonts();
        }
        let view = para.as_view();
        let wrap_w = wrap_width_from_rect(box_width);
        let align = effective_paragraph_align(para.span.text_align, para.span.base_direction);
        let mut font_system = self.lock_font_system();
        let Some(buffer) = build_paragraph_buffer(&mut font_system, &view, wrap_w) else {
            return true;
        };

        for (line_idx, layout_run) in buffer.layout_runs().enumerate() {
            if view.max_lines > 0 && line_idx >= view.max_lines as usize {
                break;
            }
            let align_x = line_align_offset_logical(align, box_width, layout_run.line_w);
            collect_line_span_rects(
                layout_run.glyphs,
                para,
                align_x,
                layout_run.line_top,
                layout_run.line_y,
                layout_run.line_height,
                &mut out.bg_rects,
                &mut out.decor_rects,
                &mut out.focus_rects,
            );
            for glyph in layout_run.glyphs {
                let Some(run) = para.runs.get(glyph.metadata) else {
                    continue;
                };
                if run.run_flags.contains(TextRunFlags::HIDDEN) {
                    continue;
                }
                let color = ColorRgba::from_u32(run.color);
                if color.a == 0 {
                    continue;
                }
                let vshift =
                    vertical_align_shift(run.vertical_align, sanitize_font_size(run.font_size));
                let gx = align_x + glyph.x + glyph.font_size * glyph.x_offset;
                let gy = layout_run.line_y + vshift + glyph.y - glyph.font_size * glyph.y_offset;
                if gx.is_finite() && gy.is_finite() && glyph.font_size.is_finite() {
                    out.glyphs.push(SkiaParagraphGlyph {
                        font_id: glyph.font_id,
                        glyph_id: glyph.glyph_id,
                        font_size: glyph.font_size,
                        font_weight: sanitize_font_weight(run.font_weight),
                        color,
                        x: gx,
                        y: gy,
                    });
                }
            }
        }
        true
    }
}
