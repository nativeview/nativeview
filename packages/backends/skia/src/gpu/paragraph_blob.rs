//! Multi-run rich paragraph `TextBlob` batching and bounded `SlabLru` cache (`--features skia`).

use std::sync::Arc;

use nve_abi::{ColorRgba, Xxh64Hasher};
use nve_engine::LayoutRect;
use skia_safe::font::Edging;
use skia_safe::{
    Canvas, ClipOp, Font, FontHinting, FontMgr, Paint, Point, Rect, TextBlob, TextBlobBuilder,
};

use super::skia_primitives::{draw_bitmap_text_skia, draw_stroke_rrect, rect_is_valid};
use super::skia_renderer::to_skia_color;
use super::text_blob::{resolve_typeface, BaseTypefaceEntry};
use crate::retained::paragraph_arena::SceneParagraph;
use crate::slab_lru::{FastBuildHasher, IdentityU64BuildHasher, SlabLru};
use crate::text::CosmicTextEngine;
use crate::text_cache::{canonical_f32, sanitize_font_size, sanitize_font_weight};
use crate::text_paragraph::{effective_paragraph_align, SkiaShapedParagraph};
use crate::FOCUS_RING_COLOR;

pub(crate) const MAX_PARAGRAPH_BLOBS: usize = 512;
pub(crate) const MAX_PARAGRAPH_BLOB_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone)]
pub(crate) struct CachedParagraphBlobs {
    pub(crate) paint_hash: u64,
    pub(crate) width_bits: u32,
    pub(crate) bg_rects: Vec<(LayoutRect, ColorRgba)>,
    pub(crate) color_blobs: Vec<(ColorRgba, TextBlob)>,
    pub(crate) decor_rects: Vec<(LayoutRect, ColorRgba)>,
    pub(crate) focus_rects: Vec<LayoutRect>,
}

#[inline]
fn paragraph_cache_key(paint_hash: u64, width_bits: u32) -> u64 {
    let mut h = Xxh64Hasher::new(0x5042_4C4F);
    h.update_u64(paint_hash);
    h.update_u32(width_bits);
    h.digest()
}

#[allow(clippy::too_many_arguments)]
fn build_cached_paragraph_blobs(
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    base_typefaces: &mut SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    shaped: &mut SkiaShapedParagraph,
    para: &SceneParagraph,
    box_width: f32,
    width_bits: u32,
    typeface_hits: &mut u64,
    typeface_misses: &mut u64,
) -> Option<CachedParagraphBlobs> {
    if !text_engine.shape_paragraph_for_skia(para, box_width, shaped) {
        return None;
    }

    // Group glyphs by distinct `ColorRgba` so each color draws in one `draw_text_blob` call.
    let mut colors: Vec<ColorRgba> = Vec::new();
    for g in &shaped.glyphs {
        if !colors.contains(&g.color) {
            colors.push(g.color);
        }
    }

    let mut color_blobs = Vec::with_capacity(colors.len());
    for color in colors {
        let mut builder = TextBlobBuilder::new();
        let glyphs = &shaped.glyphs;
        let mut i = 0usize;
        while i < glyphs.len() {
            if glyphs[i].color != color {
                i += 1;
                continue;
            }
            let run_font_id = glyphs[i].font_id;
            let run_fs_bits = glyphs[i].font_size.to_bits();
            let run_weight = glyphs[i].font_weight;
            let mut j = i + 1;
            while j < glyphs.len()
                && glyphs[j].color == color
                && glyphs[j].font_id == run_font_id
                && glyphs[j].font_size.to_bits() == run_fs_bits
                && glyphs[j].font_weight == run_weight
            {
                j += 1;
            }
            let run_slice = &glyphs[i..j];
            let tf = resolve_typeface(
                font_mgr,
                text_engine,
                base_typefaces,
                run_font_id,
                run_weight,
                typeface_hits,
                typeface_misses,
            )?;
            let mut font = Font::from_typeface(tf, glyphs[i].font_size);
            font.set_subpixel(true);
            font.set_edging(Edging::AntiAlias);
            font.set_hinting(FontHinting::None);
            let (dst_glyphs, dst_pos) = builder.alloc_run_pos(&font, run_slice.len(), None);
            for (k, g) in run_slice.iter().enumerate() {
                dst_glyphs[k] = g.glyph_id;
                dst_pos[k] = Point::new(g.x, g.y);
            }
            i = j;
        }
        if let Some(blob) = builder.make() {
            color_blobs.push((color, blob));
        }
    }

    Some(CachedParagraphBlobs {
        paint_hash: para.paint_hash,
        width_bits,
        bg_rects: std::mem::take(&mut shaped.bg_rects),
        color_blobs,
        decor_rects: std::mem::take(&mut shaped.decor_rects),
        focus_rects: std::mem::take(&mut shaped.focus_rects),
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn get_or_build_paragraph_blobs(
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    base_typefaces: &mut SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    paragraph_blobs: &mut SlabLru<u64, Arc<CachedParagraphBlobs>, IdentityU64BuildHasher>,
    shaped: &mut SkiaShapedParagraph,
    para: &SceneParagraph,
    box_width: f32,
    blob_hits: &mut u64,
    blob_misses: &mut u64,
    typeface_hits: &mut u64,
    typeface_misses: &mut u64,
) -> Option<Arc<CachedParagraphBlobs>> {
    if para.text.is_empty() || para.runs.is_empty() {
        return None;
    }
    let width_bits = canonical_f32((box_width * 4.0).round() * 0.25).to_bits();
    let key = paragraph_cache_key(para.paint_hash, width_bits);
    if let Some(entry) = paragraph_blobs.get_mut(&key)
        && entry.paint_hash == para.paint_hash
        && entry.width_bits == width_bits
    {
        *blob_hits = blob_hits.saturating_add(1);
        return Some(Arc::clone(entry));
    }
    *blob_misses = blob_misses.saturating_add(1);

    let built = Arc::new(build_cached_paragraph_blobs(
        font_mgr,
        text_engine,
        base_typefaces,
        shaped,
        para,
        box_width,
        width_bits,
        typeface_hits,
        typeface_misses,
    )?);
    let est_bytes = 256
        + built.bg_rects.len() * 20
        + built.decor_rects.len() * 20
        + built.focus_rects.len() * 16
        + built.color_blobs.len() * 256;
    paragraph_blobs.insert(key, Arc::clone(&built), est_bytes);
    Some(built)
}

impl super::renderer_cache::SkiaRendererCaches {
    pub(crate) fn get_or_build_paragraph_blobs(
        &mut self,
        font_mgr: &FontMgr,
        text_engine: &CosmicTextEngine,
        para: &SceneParagraph,
        box_width: f32,
    ) -> Option<Arc<CachedParagraphBlobs>> {
        get_or_build_paragraph_blobs(
            font_mgr,
            text_engine,
            &mut self.base_typefaces,
            &mut self.paragraph_blobs,
            &mut self.para_shaped_scratch,
            para,
            box_width,
            &mut self.stats.text_blob_hits,
            &mut self.stats.text_blob_misses,
            &mut self.stats.typeface_hits,
            &mut self.stats.typeface_misses,
        )
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_paragraph_cached(
    canvas: &Canvas,
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    caches: &mut super::renderer_cache::SkiaRendererCaches,
    fill_paint: &mut Paint,
    stroke_paint: &mut Paint,
    text_paint: &mut Paint,
    rect: LayoutRect,
    para: &SceneParagraph,
) {
    if para.text.is_empty() || para.runs.is_empty() || !rect_is_valid(rect) {
        return;
    }
    if !text_engine.has_system_fonts() {
        let r0 = &para.runs[0];
        let align = effective_paragraph_align(para.span.text_align, para.span.base_direction);
        draw_bitmap_text_skia(
            canvas,
            text_paint,
            rect,
            &para.text,
            sanitize_font_size(r0.font_size),
            sanitize_font_weight(r0.font_weight),
            align,
            ColorRgba::from_u32(r0.color),
        );
        return;
    }

    let Some(cached) = caches.get_or_build_paragraph_blobs(font_mgr, text_engine, para, rect.width)
    else {
        let r0 = &para.runs[0];
        let align = effective_paragraph_align(para.span.text_align, para.span.base_direction);
        draw_bitmap_text_skia(
            canvas,
            text_paint,
            rect,
            &para.text,
            sanitize_font_size(r0.font_size),
            sanitize_font_weight(r0.font_weight),
            align,
            ColorRgba::from_u32(r0.color),
        );
        return;
    };

    let clip = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
    canvas.save();
    canvas.clip_rect(clip, ClipOp::Intersect, true);

    for &(local_r, bg) in &cached.bg_rects {
        fill_paint.set_color(to_skia_color(bg));
        canvas.draw_rect(
            Rect::from_xywh(
                rect.x + local_r.x,
                rect.y + local_r.y,
                local_r.width,
                local_r.height,
            ),
            fill_paint,
        );
    }
    for (color, blob) in &cached.color_blobs {
        text_paint.set_color(to_skia_color(*color));
        canvas.draw_text_blob(blob, (rect.x, rect.y), text_paint);
    }
    for &(local_r, fg) in &cached.decor_rects {
        fill_paint.set_color(to_skia_color(fg));
        canvas.draw_rect(
            Rect::from_xywh(
                rect.x + local_r.x,
                rect.y + local_r.y,
                local_r.width,
                local_r.height,
            ),
            fill_paint,
        );
    }
    for &local_r in &cached.focus_rects {
        draw_stroke_rrect(
            canvas,
            stroke_paint,
            LayoutRect {
                x: rect.x + local_r.x,
                y: rect.y + local_r.y,
                width: local_r.width,
                height: local_r.height,
            },
            2.0,
            1.5,
            FOCUS_RING_COLOR,
        );
    }
    canvas.restore();
}
