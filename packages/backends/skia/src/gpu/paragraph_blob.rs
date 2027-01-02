//! Multi-run rich paragraph `TextBlob` batching and bounded `SlabLru` cache.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, Xxh64Hasher};
use nativeview_engine::LayoutRect;
use nativeview_layout::{
    SelectionHandleGeometry, TextHighlightKind, resolve_highlight_color, selection_handle_color,
};
use nativeview_tables::tables::TextDecorationStyle;
use skia_safe::{
    Canvas, ClipOp, FontMgr, Paint, PaintCap, PaintStyle, Path, PathBuilder, PathEffect, Rect,
    TextBlob, TextBlobBuilder,
};

use super::skia_primitives::{
    draw_bitmap_text_skia, draw_border_rrect, rect_is_valid, FramePaints, TextDrawParams,
};
use super::skia_renderer::to_skia_color;
use super::text_blob::{append_glyph_run, GlyphRunSpec, TypefaceResolveCtx};
use crate::retained::paragraph_arena::SceneParagraph;
use crate::text::CosmicTextEngine;
use crate::text_cache::{canonical_f32, sanitize_font_size, sanitize_font_weight};
use crate::text_paragraph::{effective_paragraph_align, ShapedParagraph, TextDecorStroke};
use crate::FOCUS_RING_COLOR;

pub(crate) const MAX_PARAGRAPH_BLOBS: usize = 512;
pub(crate) const MAX_PARAGRAPH_BLOB_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone)]
pub(crate) enum CachedDecorGeom {
    Solid,
    Dotted(Option<PathEffect>),
    Dashed(Option<PathEffect>),
    Wavy(Path),
}

#[derive(Debug, Clone)]
pub(crate) struct CachedDecorStroke {
    pub(crate) stroke: TextDecorStroke,
    pub(crate) geom: CachedDecorGeom,
}

#[derive(Debug)]
pub(crate) struct CachedParagraphBlobs {
    pub(crate) layout_hash: u64,
    pub(crate) width_bits: u32,
    pub(crate) bg_rects: Vec<(LayoutRect, ColorRgba)>,
    pub(crate) color_blobs: Vec<(ColorRgba, TextBlob)>,
    pub(crate) decor_strokes: Vec<CachedDecorStroke>,
    pub(crate) focus_rects: Vec<LayoutRect>,
    pub(crate) highlight_layout: std::sync::OnceLock<nativeview_layout::TextLayout>,
}

fn build_cached_decor_stroke(stroke: TextDecorStroke) -> CachedDecorStroke {
    let h = stroke.rect.height;
    let geom = match stroke.style {
        TextDecorationStyle::Solid | TextDecorationStyle::Double => CachedDecorGeom::Solid,
        TextDecorationStyle::Dotted => {
            CachedDecorGeom::Dotted(PathEffect::dash(&[0.01, (h * 2.4).max(2.5)], 0.0))
        }
        TextDecorationStyle::Dashed => {
            CachedDecorGeom::Dashed(PathEffect::dash(&[(h * 3.5).max(3.5), (h * 2.2).max(2.2)], 0.0))
        }
        TextDecorationStyle::Wavy => {
            // Pre-build in paragraph-local coordinates so warm paint frames allocate 0 bytes.
            // Quadratic Bézier peaks at `0.5 * ctrl_amp`; `ctrl_amp = 2.0 * peak` yields a crisp
            // sinusoidal wave (~1.6px crest, ~7px period on 12px text).
            let x = stroke.rect.x;
            let cy = stroke.rect.y + h * 0.5;
            let w = stroke.rect.width;
            let ctrl_amp = (h * 3.0).max(3.2);
            let step = (h * 3.0).max(3.5);
            let mut pb = PathBuilder::new();
            if w > 0.0 && x.is_finite() && cy.is_finite() && w.is_finite() {
                pb.move_to((x, cy));
                let mut cx = x;
                let mut dir = -1.0f32;
                while cx < x + w {
                    let nx = (cx + step).min(x + w);
                    let frac = (nx - cx) / step;
                    let mid = (cx + nx) * 0.5;
                    pb.quad_to((mid, cy + dir * ctrl_amp * frac), (nx, cy));
                    cx = nx;
                    dir = -dir;
                }
            }
            CachedDecorGeom::Wavy(pb.detach())
        }
    };
    CachedDecorStroke { stroke, geom }
}

#[inline]
fn paragraph_cache_key(layout_hash: u64, width_bits: u32) -> u64 {
    let mut h = Xxh64Hasher::new(0x5042_4C4F);
    h.update_u64(layout_hash);
    h.update_u32(width_bits);
    h.digest()
}

fn build_cached_paragraph_blobs(
    ctx: &mut TypefaceResolveCtx<'_>,
    shaped: &mut ShapedParagraph,
    para: &SceneParagraph,
    box_width: f32,
    width_bits: u32,
) -> Option<CachedParagraphBlobs> {
    if !ctx.text_engine.shape_paragraph(para, box_width, shaped) { return None; }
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
                |g| (g.glyph_id.raw(), g.x, g.y),
            )?;
            i = j;
        }
        if let Some(blob) = builder.make() { color_blobs.push((color, blob)); }
    }
    let decor_strokes = shaped
        .decor_rects
        .drain(..)
        .map(build_cached_decor_stroke)
        .collect();
    Some(CachedParagraphBlobs {
        layout_hash: para.layout_hash, width_bits,
        bg_rects: std::mem::take(&mut shaped.bg_rects),
        color_blobs,
        decor_strokes,
        focus_rects: std::mem::take(&mut shaped.focus_rects),
        highlight_layout: std::sync::OnceLock::new(),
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
        let key = paragraph_cache_key(para.layout_hash, width_bits);
        if let Some(entry) = self.paragraph_blobs.get_mut(&key)
            && entry.layout_hash == para.layout_hash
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
        // `SkiaGpuCache` requires `Send` across render threads while Skia `TextBlob` is `!Sync`.
        #[allow(clippy::arc_with_non_send_sync)]
        let built = Arc::new(build_cached_paragraph_blobs(
            &mut ctx,
            &mut self.para_shaped_scratch,
            para,
            box_width,
            width_bits,
        )?);
        let est_bytes = 256
            + built.bg_rects.len() * 20
            + built.decor_strokes.len() * 96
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
    caches.sync_font_epoch(text_engine.font_epoch());
    let width_bits = canonical_f32((rect.width * 4.0).round() * 0.25).to_bits();
    let cached = text_engine.has_system_fonts()
        .then(|| caches.get_or_build_paragraph_blobs(font_mgr, text_engine, para, rect.width)).flatten();
    let Some(cached) = cached else {
        let r0 = &para.runs[0];
        let align = effective_paragraph_align(para.span.text_align, para.span.base_direction);
        canvas.save();
        canvas.clip_rect(Rect::from_xywh(rect.x, rect.y, rect.width, rect.height), ClipOp::Intersect, true);
        if para.highlights.is_empty() {
            caches.para_shaped_scratch.handles.clear();
        } else {
            let key = paragraph_cache_key(para.layout_hash, width_bits);
            if let Some(layout) = caches.fallback_highlight_layouts.get_mut(&key) {
                paint_highlights_with_layout(
                    canvas,
                    &mut paints.fill,
                    rect,
                    para,
                    layout,
                    &mut caches.highlight_rects_scratch,
                    &mut caches.para_shaped_scratch.handles,
                );
            } else {
                let tl = text_engine.paragraph_text_layout(para, rect.width);
                let need = tl.lines.len().saturating_mul(2).max(32);
                if caches.highlight_rects_scratch.capacity() < need {
                    caches.highlight_rects_scratch.reserve(need - caches.highlight_rects_scratch.len());
                }
                // Paint directly using `&tl` before inserting so oversized entries rejected by
                // SlabLru still render visible highlights faithfully.
                paint_highlights_with_layout(
                    canvas,
                    &mut paints.fill,
                    rect,
                    para,
                    &tl,
                    &mut caches.highlight_rects_scratch,
                    &mut caches.para_shaped_scratch.handles,
                );
                let est = 128 + tl.lines.len() * 40 + tl.clusters.len() * 32;
                caches.fallback_highlight_layouts.insert(key, tl, est);
            }
        }
        canvas.restore();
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
        draw_selection_handles(canvas, rect, &caches.para_shaped_scratch.handles, &mut paints.fill);
        return;
    };
    let clip_to_box = || {
        canvas.save();
        canvas.clip_rect(Rect::from_xywh(rect.x, rect.y, rect.width, rect.height), ClipOp::Intersect, true);
    };
    clip_to_box();
    let draw_rects = |rects: &[(LayoutRect, ColorRgba)], paint: &mut Paint| {
        for &(r, c) in rects {
            paint.set_color(to_skia_color(c));
            canvas.draw_rect(Rect::from_xywh(rect.x + r.x, rect.y + r.y, r.width, r.height), paint);
        }
    };
    draw_rects(&cached.bg_rects, &mut paints.fill);
    if para.highlights.is_empty() {
        caches.para_shaped_scratch.handles.clear();
    } else {
        let mut newly_built = false;
        let layout = cached.highlight_layout.get_or_init(|| {
            newly_built = true;
            text_engine.paragraph_text_layout(para, rect.width)
        });
        if newly_built {
            let need = layout.lines.len().saturating_mul(2).max(32);
            if caches.highlight_rects_scratch.capacity() < need {
                caches.highlight_rects_scratch.reserve(need - caches.highlight_rects_scratch.len());
            }
            if caches.para_shaped_scratch.handles.capacity() < 8 {
                caches.para_shaped_scratch.handles.reserve(8 - caches.para_shaped_scratch.handles.len());
            }
        }
        paint_highlights_with_layout(
            canvas,
            &mut paints.fill,
            rect,
            para,
            layout,
            &mut caches.highlight_rects_scratch,
            &mut caches.para_shaped_scratch.handles,
        );
    }
    if cached.decor_strokes.iter().any(|d| !d.stroke.over_text) {
        canvas.restore();
        draw_decor_strokes(canvas, rect, &cached.decor_strokes, false, &mut paints.fill);
        clip_to_box();
    }
    for (color, blob) in &cached.color_blobs {
        paints.text.set_color(to_skia_color(*color));
        canvas.draw_text_blob(blob, (rect.x, rect.y), &paints.text);
    }
    for &r in &cached.focus_rects {
        let dst = LayoutRect { x: rect.x + r.x, y: rect.y + r.y, width: r.width, height: r.height };
        draw_border_rrect(canvas, &mut paints.fill, dst, 2.0, 1.5, FOCUS_RING_COLOR);
    }
    canvas.restore();
    draw_decor_strokes(canvas, rect, &cached.decor_strokes, true, &mut paints.fill);
    draw_selection_handles(canvas, rect, &caches.para_shaped_scratch.handles, &mut paints.fill);
}

fn paint_highlights_with_layout(
    canvas: &Canvas,
    paint: &mut Paint,
    rect: LayoutRect,
    para: &SceneParagraph,
    layout: &nativeview_layout::TextLayout,
    rects: &mut Vec<nativeview_layout::CaretRect>,
    handles: &mut Vec<(SelectionHandleGeometry, ColorRgba)>,
) {
    handles.clear();
    for pass in [TextHighlightKind::FindPassive, TextHighlightKind::FindActive, TextHighlightKind::Selection] {
        for &hl in &para.highlights {
            if hl.kind != pass || hl.start_byte >= hl.end_byte { continue; }
            let dark = para.dark_scheme;
            let (start_handle, end_handle) = layout.selection_geometry_into(
                &para.text,
                hl.start_byte as usize..hl.end_byte as usize,
                hl.show_start_handle(),
                hl.show_end_handle(),
                rects,
            );
            paint.set_style(PaintStyle::Fill);
            paint.set_color(to_skia_color(resolve_highlight_color(hl.kind, hl.color, dark)));
            for r in rects.iter() {
                if r.width > 0.0 && r.height > 0.0 {
                    canvas.draw_rect(Rect::from_xywh(rect.x + r.x, rect.y + r.y, r.width, r.height), paint);
                }
            }
            let hcol = selection_handle_color(dark);
            if let Some(h) = start_handle { handles.push((h, hcol)); }
            if let Some(h) = end_handle { handles.push((h, hcol)); }
        }
    }
}

fn draw_selection_handles(
    canvas: &Canvas,
    origin: LayoutRect,
    handles: &[(SelectionHandleGeometry, ColorRgba)],
    paint: &mut Paint,
) {
    if handles.is_empty() { return; }
    paint.set_style(PaintStyle::Fill);
    paint.set_path_effect(None);
    for &(h, col) in handles {
        let x = origin.x + h.x;
        let top = origin.y + h.top_y;
        let height = (h.bottom_y - h.top_y).max(1.0);
        paint.set_color(to_skia_color(col));
        canvas.draw_rect(Rect::from_xywh(x - h.stem_width * 0.5, top, h.stem_width, height), paint);
        canvas.draw_circle((origin.x + h.knob_cx, origin.y + h.knob_cy), h.knob_radius, paint);
    }
}

/// Draws the lines of text that lie over the glyphs, or those behind them.
///
/// They are clipped to the width of the box and to a margin above and below it, so that the waves of
/// a tight single line are not cut, while a paragraph of limited height shows no line of a cut line
/// of text. An underline of a visible line may lie as far below the box as its offset says.
fn draw_decor_strokes(
    canvas: &Canvas,
    origin: LayoutRect,
    strokes: &[CachedDecorStroke],
    over_text: bool,
    paint: &mut Paint,
) {
    // A line is never thinner than one pixel of the screen.
    let scale = canvas.local_to_device_as_3x3().map_radius(1.0).unwrap_or(1.0);
    let pixel = TextDecorStroke::hairline(scale);
    let visible = || strokes.iter().filter(|d| d.stroke.over_text == over_text && d.stroke.is_visible_in(origin.height));
    let (top, bottom, thickest) = visible().fold((0.0f32, origin.height, 0.0f32), |(mut top, mut bottom, mut h), d| {
        let (bars, count) = d.stroke.resolved_rects(scale);
        for bar in &bars[..count] {
            top = top.min(bar.y);
            bottom = bottom.max(bar.y + bar.height);
            h = h.max(bar.height.max(1.0));
        }
        (top, bottom, h)
    });
    if thickest <= 0.0 {
        return;
    }
    let margin = (2.0 * thickest).max(4.0);
    canvas.save();
    canvas.clip_rect(
        Rect::from_ltrb(origin.x, origin.y + top - margin, origin.x + origin.width, origin.y + bottom + margin),
        ClipOp::Intersect,
        true,
    );
    for entry in visible() {
        let s = entry.stroke;
        let (bars, count) = s.resolved_rects(scale);
        if count == 0 { continue; }
        let first = bars[0];
        let h = first.height;
        let x = origin.x + first.x;
        let y = origin.y + first.y;
        let w = first.width;
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        paint.set_color(to_skia_color(s.color));
        match &entry.geom {
            CachedDecorGeom::Solid => {
                paint.set_style(PaintStyle::Fill);
                paint.set_path_effect(None);
                for bar in &bars[..count] {
                    let bx = origin.x + bar.x;
                    let by = origin.y + bar.y;
                    if bx.is_finite() && by.is_finite() {
                        canvas.draw_rect(Rect::from_xywh(bx, by, bar.width, bar.height), paint);
                    }
                }
            }
            CachedDecorGeom::Dotted(effect) => {
                let cy = y + h * 0.5;
                paint.set_style(PaintStyle::Stroke);
                paint.set_stroke_width(h);
                paint.set_stroke_cap(PaintCap::Round);
                paint.set_path_effect(effect.clone());
                canvas.draw_line((x + h * 0.5, cy), (x + w, cy), paint);
                paint.set_path_effect(None);
                paint.set_stroke_cap(PaintCap::Butt);
                paint.set_style(PaintStyle::Fill);
            }
            CachedDecorGeom::Dashed(effect) => {
                let cy = y + h * 0.5;
                paint.set_style(PaintStyle::Stroke);
                paint.set_stroke_width(h);
                paint.set_stroke_cap(PaintCap::Butt);
                paint.set_path_effect(effect.clone());
                canvas.draw_line((x, cy), (x + w, cy), paint);
                paint.set_path_effect(None);
                paint.set_style(PaintStyle::Fill);
            }
            CachedDecorGeom::Wavy(path) => {
                paint.set_style(PaintStyle::Stroke);
                paint.set_stroke_width((h * 0.95).max(pixel));
                paint.set_stroke_cap(PaintCap::Round);
                paint.set_path_effect(None);
                canvas.save();
                canvas.translate((origin.x, origin.y));
                canvas.draw_path(path, paint);
                canvas.restore();
                paint.set_stroke_cap(PaintCap::Butt);
                paint.set_style(PaintStyle::Fill);
            }
        }
    }
    canvas.restore();
}
