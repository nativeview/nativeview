//! Vector glyph-outline text and rich paragraph emission over `nativeview-text`.
//!
//! Every rendered glyph is interned once per unique `(font_id, glyph_id, font_weight, variations)`
//! as `<path id="pN" d="..."/>` in `<defs>` and instanced via `<use href="#pN" x="..." y="..."/>`
//! inside color/scale-grouped `<g transform="translate(rx ry) scale(s -s)">` wrappers. Exported
//! documents contain zero `<text>` elements and never depend on viewer-installed fonts.

use nativeview_abi::{ColorRgba, NvFontSetting};
use nativeview_compositor::SceneParagraph;
use nativeview_engine::LayoutRect;
use nativeview_hash::xxh64;
use nativeview_tables::tables::{CornerCurve, TextAlign};
use nativeview_text::{
    canonical_f32, effective_paragraph_align, for_each_bitmap_cell_in_glyph,
    for_each_bitmap_glyph_pass, sanitize_font_size, sanitize_font_weight, wrap_width_from_rect,
    CosmicTextEngine, OutlineCommand, ShapedParagraph, ShapedRuns, TextLayoutParams,
};
use rustc_hash::FxHashMap;

use super::defs::{DefKind, DefRegistry};
use super::primitives::paint_border_rrect;
use super::writer::{
    write_fill_attrs, write_font_coord, write_num, write_rrect_element_open, write_scale,
};

const MAX_SHAPED_CACHE_ENTRIES: usize = 512;
const FOCUS_RING_COLOR: ColorRgba = ColorRgba::rgba(59, 130, 246, 220);

struct CachedPlainRuns {
    text: String,
    font_size_bits: u32,
    font_weight: u16,
    text_align: TextAlign,
    width_bits: u32,
    runs: ShapedRuns,
}

struct CachedParagraphRuns {
    paint_hash: u64,
    width_bits: u32,
    shaped: ShapedParagraph,
}

/// Reusable shaped-text cache retained across warm exports on [`super::SvgDocumentBuffers`] so
/// repeated exports of unchanged scenes perform zero HarfBuzz reshapes and zero heap allocations.
#[derive(Default)]
pub(crate) struct TextShapingCache {
    font_epoch: u64,
    plain: FxHashMap<u64, CachedPlainRuns>,
    paragraphs: FxHashMap<u64, CachedParagraphRuns>,
}

impl TextShapingCache {
    /// Drops all cached shaped runs (used when switching [`CosmicTextEngine`] instances).
    pub(crate) fn clear(&mut self) {
        self.font_epoch = 0;
        self.plain.clear();
        self.paragraphs.clear();
    }

    #[inline]
    fn sync_epoch(&mut self, epoch: u64) {
        if self.font_epoch != epoch {
            self.font_epoch = epoch;
            self.plain.clear();
            self.paragraphs.clear();
        }
    }

    fn get_or_shape_plain(
        &mut self,
        engine: &CosmicTextEngine,
        text: &str,
        font_size: f32,
        font_weight: u16,
        text_align: TextAlign,
        box_width: f32,
    ) -> &ShapedRuns {
        self.sync_epoch(engine.font_epoch());
        let wrap_width = wrap_width_from_rect(box_width);
        let params = TextLayoutParams::new(font_size, font_weight, text_align, wrap_width, box_width);
        let width_bits = canonical_f32((box_width * 4.0).round() * 0.25).to_bits();
        let fs_bits = params.font_size_bits();
        let key = plain_cache_key(text, fs_bits, params.font_weight, params.text_align, width_bits);

        let hit = self.plain.get(&key).is_some_and(|e| {
            e.font_size_bits == fs_bits
                && e.font_weight == params.font_weight
                && e.text_align == params.text_align
                && e.width_bits == width_bits
                && e.text == text
        });
        if !hit {
            if self.plain.len() >= MAX_SHAPED_CACHE_ENTRIES && !self.plain.contains_key(&key) {
                self.plain.clear();
            }
            let mut runs = ShapedRuns::default();
            let _ = engine.shape_runs_params(text, params, &mut runs);
            self.plain.insert(
                key,
                CachedPlainRuns {
                    text: text.to_owned(),
                    font_size_bits: fs_bits,
                    font_weight: params.font_weight,
                    text_align: params.text_align,
                    width_bits,
                    runs,
                },
            );
        }
        &self.plain[&key].runs
    }

    fn get_or_shape_paragraph(
        &mut self,
        engine: &CosmicTextEngine,
        para: &SceneParagraph,
        box_width: f32,
    ) -> Option<&ShapedParagraph> {
        self.sync_epoch(engine.font_epoch());
        let width_bits = canonical_f32((box_width * 4.0).round() * 0.25).to_bits();
        let key = paragraph_cache_key(para.paint_hash, width_bits);

        let hit = self
            .paragraphs
            .get(&key)
            .is_some_and(|e| e.paint_hash == para.paint_hash && e.width_bits == width_bits);
        if !hit {
            if self.paragraphs.len() >= MAX_SHAPED_CACHE_ENTRIES
                && !self.paragraphs.contains_key(&key)
            {
                self.paragraphs.clear();
            }
            let mut shaped = ShapedParagraph::default();
            if !engine.shape_paragraph(para, box_width, &mut shaped) {
                return None;
            }
            self.paragraphs.insert(
                key,
                CachedParagraphRuns {
                    paint_hash: para.paint_hash,
                    width_bits,
                    shaped,
                },
            );
        }
        self.paragraphs.get(&key).map(|e| &e.shaped)
    }
}

#[inline]
fn plain_cache_key(
    text: &str,
    font_size_bits: u32,
    font_weight: u16,
    text_align: TextAlign,
    width_bits: u32,
) -> u64 {
    let mut meta = [0u8; 11];
    meta[0..4].copy_from_slice(&font_size_bits.to_le_bytes());
    meta[4..8].copy_from_slice(&width_bits.to_le_bytes());
    meta[8..10].copy_from_slice(&font_weight.to_le_bytes());
    meta[10] = text_align as u8;
    let seed = xxh64(&meta, 0x5458_544B);
    xxh64(text.as_bytes(), seed)
}

#[inline]
fn paragraph_cache_key(paint_hash: u64, width_bits: u32) -> u64 {
    let mut buf = [0u8; 12];
    buf[0..8].copy_from_slice(&paint_hash.to_le_bytes());
    buf[8..12].copy_from_slice(&width_bits.to_le_bytes());
    xxh64(&buf, 0x5041_524B)
}

/// Emits a plain single-run string at `rect` as deduplicated vector glyph outlines.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_plain_text(
    defs: &mut DefRegistry,
    body: &mut String,
    cache: &mut TextShapingCache,
    engine: Option<&CosmicTextEngine>,
    rect: LayoutRect,
    text: &str,
    font_size: f32,
    font_weight: u16,
    text_align: TextAlign,
    color: ColorRgba,
) {
    if text.is_empty() || !rect.is_finite_non_empty() || color.a == 0 {
        return;
    }
    let Some(engine) = engine else {
        paint_bitmap_fallback(defs, body, rect, text, font_size, font_weight, text_align, color);
        return;
    };
    if !engine.has_system_fonts() {
        paint_bitmap_fallback(defs, body, rect, text, font_size, font_weight, text_align, color);
        return;
    }
    let weight = sanitize_font_weight(font_weight);
    let runs = cache.get_or_shape_plain(engine, text, font_size, weight, text_align, rect.width);
    if runs.glyphs.is_empty() {
        return;
    }
    let needs_clip = plain_text_needs_clip(rect, runs);
    let mut clip_open = false;
    let mut group_open = false;
    let mut active_scale_bits = 0u32;
    let mut active_scale = 0.0f32;

    for g in &runs.glyphs {
        let Some((outline, scale)) =
            engine.glyph_outline_scaled(g.font_id, g.glyph_id, g.font_size, weight, &[])
        else {
            continue;
        };
        if outline.is_empty() || !scale.is_finite() || scale <= 0.0 {
            continue;
        }
        if needs_clip && !clip_open {
            open_rect_clip(defs, body, rect);
            clip_open = true;
        }
        let scale_bits = scale.to_bits();
        if !group_open || scale_bits != active_scale_bits {
            if group_open {
                body.push_str("</g>");
            }
            open_glyph_group(body, rect.x, rect.y, scale, color);
            group_open = true;
            active_scale_bits = scale_bits;
            active_scale = scale;
        }
        let def_id = defs.intern_glyph(outline.key, |out| {
            write_outline_commands(out, &outline.commands);
        });
        emit_glyph_use(
            body,
            defs.id_prefix(),
            def_id.index,
            g.x / active_scale,
            -g.y / active_scale,
        );
    }
    if group_open {
        body.push_str("</g>");
    }
    if clip_open {
        body.push_str("</g>");
    }
}

/// Emits a rich multi-run [`SceneParagraph`] at `rect`: inline backgrounds, deduplicated vector
/// glyph outlines, text decorations, and focus rings.
pub(crate) fn paint_paragraph(
    defs: &mut DefRegistry,
    body: &mut String,
    cache: &mut TextShapingCache,
    engine: Option<&CosmicTextEngine>,
    rect: LayoutRect,
    para: &SceneParagraph,
) {
    if para.text.is_empty() || para.runs.is_empty() || !rect.is_finite_non_empty() {
        return;
    }
    let Some(engine) = engine else {
        paint_paragraph_bitmap_fallback(defs, body, rect, para);
        return;
    };
    if !engine.has_system_fonts() {
        paint_paragraph_bitmap_fallback(defs, body, rect, para);
        return;
    }
    let Some(shaped) = cache.get_or_shape_paragraph(engine, para, rect.width) else {
        paint_paragraph_bitmap_fallback(defs, body, rect, para);
        return;
    };
    if shaped.bg_rects.is_empty()
        && shaped.glyphs.is_empty()
        && shaped.decor_rects.is_empty()
        && shaped.focus_rects.is_empty()
    {
        return;
    }

    let needs_clip = paragraph_needs_clip(rect, para, shaped);
    if needs_clip {
        open_rect_clip(defs, body, rect);
    }

    for &(r, c) in &shaped.bg_rects {
        emit_offset_rect(body, rect, r, c);
    }

    let mut group_open = false;
    let mut active_color = ColorRgba::TRANSPARENT;
    let mut active_scale_bits = 0u32;
    let mut active_scale = 0.0f32;

    for g in &shaped.glyphs {
        if g.color.a == 0 {
            continue;
        }
        let variations: &[NvFontSetting] = para.run_variations(g.run_idx as usize);
        let Some((outline, scale)) = engine.glyph_outline_scaled(
            g.font_id,
            g.glyph_id,
            g.font_size,
            g.font_weight,
            variations,
        ) else {
            continue;
        };
        if outline.is_empty() || !scale.is_finite() || scale <= 0.0 {
            continue;
        }
        let scale_bits = scale.to_bits();
        if !group_open || g.color != active_color || scale_bits != active_scale_bits {
            if group_open {
                body.push_str("</g>");
            }
            open_glyph_group(body, rect.x, rect.y, scale, g.color);
            group_open = true;
            active_color = g.color;
            active_scale_bits = scale_bits;
            active_scale = scale;
        }
        let def_id = defs.intern_glyph(outline.key, |out| {
            write_outline_commands(out, &outline.commands);
        });
        emit_glyph_use(
            body,
            defs.id_prefix(),
            def_id.index,
            g.x / active_scale,
            -g.y / active_scale,
        );
    }
    if group_open {
        body.push_str("</g>");
    }

    for &(r, c) in &shaped.decor_rects {
        emit_offset_rect(body, rect, r, c);
    }

    for &r in &shaped.focus_rects {
        let dst = LayoutRect {
            x: rect.x + r.x,
            y: rect.y + r.y,
            width: r.width,
            height: r.height,
        };
        paint_border_rrect(body, dst, 2.0, 1.5, FOCUS_RING_COLOR, CornerCurve::Circular);
    }

    if needs_clip {
        body.push_str("</g>");
    }
}

#[inline]
fn glyph_may_overflow_rect(rect: LayoutRect, gx: f32, gy: f32, font_size: f32) -> bool {
    let fs = font_size.max(0.0);
    gx < -0.5
        || gx + fs * 1.05 > rect.width + 0.5
        || gy - fs * 0.95 < -0.5
        || gy + fs * 0.30 > rect.height + 0.5
}

fn plain_text_needs_clip(rect: LayoutRect, runs: &ShapedRuns) -> bool {
    if runs.max_line_width > rect.width + 0.5 || runs.total_height > rect.height + 0.5 {
        return true;
    }
    runs.glyphs
        .iter()
        .any(|g| glyph_may_overflow_rect(rect, g.x, g.y, g.font_size))
}

fn paragraph_needs_clip(rect: LayoutRect, para: &SceneParagraph, shaped: &ShapedParagraph) -> bool {
    if para.span.max_lines > 0 {
        return true;
    }
    for &(r, _) in shaped.bg_rects.iter().chain(shaped.decor_rects.iter()) {
        if r.x < -0.5
            || r.y < -0.5
            || r.x + r.width > rect.width + 0.5
            || r.y + r.height > rect.height + 0.5
        {
            return true;
        }
    }
    for &r in &shaped.focus_rects {
        if r.x - 1.5 < -0.5
            || r.y - 1.5 < -0.5
            || r.x + r.width + 1.5 > rect.width + 0.5
            || r.y + r.height + 1.5 > rect.height + 0.5
        {
            return true;
        }
    }
    for g in &shaped.glyphs {
        if glyph_may_overflow_rect(rect, g.x, g.y, g.font_size) {
            return true;
        }
    }
    false
}

fn open_rect_clip(defs: &mut DefRegistry, body: &mut String, rect: LayoutRect) {
    let clip_id = defs.intern(DefKind::Clip, "<clipPath", |out| {
        out.push('>');
        write_rrect_element_open(out, rect, 0.0, CornerCurve::Circular);
        out.push_str("/></clipPath>");
    });
    body.push_str("<g clip-path=\"");
    clip_id.write_url(defs.id_prefix(), body);
    body.push_str("\">");
}

#[inline]
fn open_glyph_group(body: &mut String, rx: f32, ry: f32, scale: f32, color: ColorRgba) {
    body.push_str("<g");
    write_fill_attrs(body, color);
    body.push_str(" transform=\"translate(");
    write_num(body, rx);
    body.push(' ');
    write_num(body, ry);
    body.push_str(") scale(");
    write_scale(body, scale);
    body.push(' ');
    write_scale(body, -scale);
    body.push_str(")\">");
}

#[inline]
fn emit_glyph_use(body: &mut String, id_prefix: &str, id: u32, ux: f32, uy: f32) {
    use core::fmt::Write as _;
    body.push_str("<use href=\"#");
    body.push_str(id_prefix);
    let _ = write!(body, "p{id}\" x=\"");
    write_font_coord(body, ux);
    body.push_str("\" y=\"");
    write_font_coord(body, uy);
    body.push_str("\"/>");
}

fn emit_offset_rect(body: &mut String, origin: LayoutRect, local: LayoutRect, color: ColorRgba) {
    if color.a == 0 || !local.is_finite_non_empty() {
        return;
    }
    let dst = LayoutRect {
        x: origin.x + local.x,
        y: origin.y + local.y,
        width: local.width,
        height: local.height,
    };
    write_rrect_element_open(body, dst, 0.0, CornerCurve::Circular);
    write_fill_attrs(body, color);
    body.push_str("/>");
}

fn write_outline_commands(out: &mut String, commands: &[OutlineCommand]) {
    for &cmd in commands {
        match cmd {
            OutlineCommand::MoveTo { x, y } => {
                out.push('M');
                write_font_coord(out, x);
                out.push(' ');
                write_font_coord(out, y);
            }
            OutlineCommand::LineTo { x, y } => {
                out.push('L');
                write_font_coord(out, x);
                out.push(' ');
                write_font_coord(out, y);
            }
            OutlineCommand::QuadTo { cx, cy, x, y } => {
                out.push('Q');
                write_font_coord(out, cx);
                out.push(' ');
                write_font_coord(out, cy);
                out.push(' ');
                write_font_coord(out, x);
                out.push(' ');
                write_font_coord(out, y);
            }
            OutlineCommand::CurveTo {
                cx0,
                cy0,
                cx1,
                cy1,
                x,
                y,
            } => {
                out.push('C');
                write_font_coord(out, cx0);
                out.push(' ');
                write_font_coord(out, cy0);
                out.push(' ');
                write_font_coord(out, cx1);
                out.push(' ');
                write_font_coord(out, cy1);
                out.push(' ');
                write_font_coord(out, x);
                out.push(' ');
                write_font_coord(out, y);
            }
            OutlineCommand::Close => {
                out.push('Z');
            }
        }
    }
}

fn paint_paragraph_bitmap_fallback(
    defs: &mut DefRegistry,
    body: &mut String,
    rect: LayoutRect,
    para: &SceneParagraph,
) {
    let r0 = &para.runs[0];
    let align = effective_paragraph_align(para.span.text_align, para.span.base_direction);
    paint_bitmap_fallback(
        defs,
        body,
        rect,
        &para.text,
        sanitize_font_size(r0.font_size),
        sanitize_font_weight(r0.font_weight),
        align,
        ColorRgba::from_u32(r0.color),
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_bitmap_fallback(
    defs: &mut DefRegistry,
    body: &mut String,
    rect: LayoutRect,
    text: &str,
    font_size: f32,
    font_weight: u16,
    text_align: TextAlign,
    color: ColorRgba,
) {
    if text.is_empty() || !rect.is_finite_non_empty() || color.a == 0 {
        return;
    }
    let fs = sanitize_font_size(font_size);
    let weight = sanitize_font_weight(font_weight);
    open_rect_clip(defs, body, rect);
    let mark = body.len();
    body.push_str("<path d=\"");
    let mut any = false;
    for_each_bitmap_glyph_pass(rect, text, fs, weight, text_align, |gx, gy, gw, gh, bitmap| {
        for_each_bitmap_cell_in_glyph(gx, gy, gw, gh, bitmap, |rx, ry, cw, ch| {
            any = true;
            body.push('M');
            write_num(body, rx);
            body.push(' ');
            write_num(body, ry);
            body.push('h');
            write_num(body, cw);
            body.push('v');
            write_num(body, ch);
            body.push('h');
            write_num(body, -cw);
            body.push('Z');
        });
    });
    if any {
        body.push('"');
        write_fill_attrs(body, color);
        body.push_str("/></g>");
    } else {
        body.truncate(mark);
        body.push_str("</g>");
    }
}
