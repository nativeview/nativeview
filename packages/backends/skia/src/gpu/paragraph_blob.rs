//! Multi-run rich paragraph `TextBlob` batching and bounded `SlabLru` cache.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, Xxh64Hasher};
use nativeview_engine::LayoutRect;
use skia_safe::{Canvas, ClipOp, FontMgr, Paint, Rect, TextBlob, TextBlobBuilder};

use super::skia_primitives::{
    draw_bitmap_text_skia, draw_border_rrect, rect_is_valid, FramePaints, TextDrawParams,
};
use super::skia_renderer::to_skia_color;
use super::text_blob::{append_glyph_run, GlyphRunSpec, TypefaceResolveCtx};
use crate::retained::paragraph_arena::SceneParagraph;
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

fn build_cached_paragraph_blobs(
    ctx: &mut TypefaceResolveCtx<'_>,
    shaped: &mut SkiaShapedParagraph,
    para: &SceneParagraph,
    box_width: f32,
    width_bits: u32,
) -> Option<CachedParagraphBlobs> {
    if !ctx.text_engine.shape_paragraph_for_skia(para, box_width, shaped) { return None; }
    // Group glyphs by distinct `ColorRgba` so each color draws in one `draw_text_blob` call.
    let mut colors: Vec<ColorRgba> = Vec::new();
    for g in &shaped.glyphs {
        if !colors.contains(&g.color) { colors.push(g.color); }
    }
    let mut color_blobs = Vec::with_capacity(colors.len());
    for color in colors {
        let mut builder = TextBlobBuilder::new();
        let glyphs = &shaped.glyphs;
        let mut i = 0usize;
        while i < glyphs.len() {
            if glyphs[i].color != color { i += 1; continue; }
            let (run_font_id, run_fs_bits, run_weight) = (glyphs[i].font_id, glyphs[i].font_size.to_bits(), glyphs[i].font_weight);
            let run_axes = para.run_variations(glyphs[i].run_idx as usize);
            let mut j = i + 1;
            while j < glyphs.len()
                && glyphs[j].color == color
                && glyphs[j].font_id == run_font_id
                && glyphs[j].font_size.to_bits() == run_fs_bits
                && glyphs[j].font_weight == run_weight
                && para.run_variations(glyphs[j].run_idx as usize) == run_axes
            {
                j += 1;
            }
            append_glyph_run(
                &mut builder,
                ctx,
                GlyphRunSpec {
                    font_id: run_font_id,
                    font_size: glyphs[i].font_size,
                    weight: run_weight,
                    axes: run_axes,
                },
                &glyphs[i..j],
                |g| (g.glyph_id, g.x, g.y),
            )?;
            i = j;
        }
        if let Some(blob) = builder.make() { color_blobs.push((color, blob)); }
    }
    Some(CachedParagraphBlobs {
        paint_hash: para.paint_hash, width_bits,
        bg_rects: std::mem::take(&mut shaped.bg_rects), color_blobs,
        decor_rects: std::mem::take(&mut shaped.decor_rects),
        focus_rects: std::mem::take(&mut shaped.focus_rects),
    })
}

impl super::renderer_cache::SkiaRendererCaches {
    pub(crate) fn get_or_build_paragraph_blobs(
        &mut self,
        font_mgr: &FontMgr,
        text_engine: &CosmicTextEngine,
        para: &SceneParagraph,
        box_width: f32,
    ) -> Option<Arc<CachedParagraphBlobs>> {
        if para.text.is_empty() || para.runs.is_empty() { return None; }
        let width_bits = canonical_f32((box_width * 4.0).round() * 0.25).to_bits();
        let key = paragraph_cache_key(para.paint_hash, width_bits);
        if let Some(entry) = self.paragraph_blobs.get_mut(&key)
            && entry.paint_hash == para.paint_hash
            && entry.width_bits == width_bits
        {
            self.stats.text_blob_hits = self.stats.text_blob_hits.saturating_add(1);
            return Some(Arc::clone(entry));
        }
        self.stats.text_blob_misses = self.stats.text_blob_misses.saturating_add(1);
        let mut ctx = TypefaceResolveCtx {
            font_mgr,
            text_engine,
            base_typefaces: &mut self.base_typefaces,
            hits: &mut self.stats.typeface_hits,
            misses: &mut self.stats.typeface_misses,
        };
        let built = Arc::new(build_cached_paragraph_blobs(
            &mut ctx,
            &mut self.para_shaped_scratch,
            para,
            box_width,
            width_bits,
        )?);
        let est_bytes = 256
            + built.bg_rects.len() * 20
            + built.decor_rects.len() * 20
            + built.focus_rects.len() * 16
            + built.color_blobs.len() * 256;
        self.paragraph_blobs.insert(key, Arc::clone(&built), est_bytes);
        Some(built)
    }
}

pub(crate) fn paint_paragraph_cached(
    canvas: &Canvas,
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    caches: &mut super::renderer_cache::SkiaRendererCaches,
    paints: &mut FramePaints,
    rect: LayoutRect,
    para: &SceneParagraph,
) {
    if para.text.is_empty() || para.runs.is_empty() || !rect_is_valid(rect) { return; }
    let cached = text_engine.has_system_fonts()
        .then(|| caches.get_or_build_paragraph_blobs(font_mgr, text_engine, para, rect.width)).flatten();
    let Some(cached) = cached else {
        let r0 = &para.runs[0];
        let align = effective_paragraph_align(para.span.text_align, para.span.base_direction);
        draw_bitmap_text_skia(
            canvas,
            &mut paints.text,
            &TextDrawParams {
                rect,
                text: &para.text,
                font_size: sanitize_font_size(r0.font_size),
                font_weight: sanitize_font_weight(r0.font_weight),
                text_align: align,
                color: ColorRgba::from_u32(r0.color),
            },
        );
        return;
    };
    canvas.save();
    canvas.clip_rect(Rect::from_xywh(rect.x, rect.y, rect.width, rect.height), ClipOp::Intersect, true);
    let draw_rects = |rects: &[(LayoutRect, ColorRgba)], paint: &mut Paint| {
        for &(r, c) in rects {
            paint.set_color(to_skia_color(c));
            canvas.draw_rect(Rect::from_xywh(rect.x + r.x, rect.y + r.y, r.width, r.height), paint);
        }
    };
    draw_rects(&cached.bg_rects, &mut paints.fill);
    for (color, blob) in &cached.color_blobs {
        paints.text.set_color(to_skia_color(*color));
        canvas.draw_text_blob(blob, (rect.x, rect.y), &paints.text);
    }
    draw_rects(&cached.decor_rects, &mut paints.fill);
    for &r in &cached.focus_rects {
        let dst = LayoutRect { x: rect.x + r.x, y: rect.y + r.y, width: r.width, height: r.height };
        draw_border_rrect(canvas, &mut paints.fill, dst, 2.0, 1.5, FOCUS_RING_COLOR);
    }
    canvas.restore();
}
