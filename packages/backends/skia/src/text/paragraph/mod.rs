//! Multi-run rich paragraph measurement, strict visual-bounds BiDi hit-testing (zero trailing
//! whitespace clamping), and inline bounding-box queries backed by `cosmic-text`
//! (`Buffer::set_rich_text`). Skia shaping lives in the internal `paint` submodule.

mod focus;
mod paint;

use cosmic_text::{Align, Attrs, Buffer, Family, Metrics, Shaping, Style, Weight, Wrap};
use nativeview_abi::{
    ColorRgba, NodeId, NvFontVariationAxis, NvTextParagraphView, NvTextRun, TextRunFlags,
    Xxh64Hasher, NV_BASE_DIR_LTR, NV_BASE_DIR_RTL, NV_LINE_HEIGHT_AUTO,
};
use nativeview_engine::LayoutRect;
use nativeview_layout::{
    heuristic_hit_test_paragraph, heuristic_measure_paragraph, paragraph_run_variations,
    paragraph_runs, paragraph_text_str, paragraph_wraps, run_font_family, run_line_height_points,
    run_text_slice,
};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{FontStyle, OverflowWrap, TextAlign, VerticalAlign, WordBreak};

use crate::retained::paragraph_arena::is_same_or_inline_descendant;
use crate::text::{CosmicTextEngine, FontSystemSlot};
use crate::text_cache::{
    canonical_f32, line_align_offset_logical, line_height_for, normalize_text_align,
    sanitize_font_size, sanitize_font_weight, sanitize_wrap_width, wrap_width_from_rect,
};

/// Compact cached visual hitboxes for one laid-out paragraph (keyed by geometry-only layout hash
/// so 120 Hz `:hover` color/decoration toggles perform zero HarfBuzz reshapes and zero allocations).
#[derive(Debug, Clone, Copy)]
struct CachedHitLine {
    line_top: f32,
    line_height: f32,
    align_x: f32,
    glyph_start: u32,
    glyph_len: u32,
}

#[derive(Debug, Clone, Copy)]
struct CachedHitGlyph {
    x0: f32,
    x1: f32,
    run_idx: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct CachedParagraphHitLayout {
    layout_hash: u64,
    width_bits: u32,
    lines: Vec<CachedHitLine>,
    glyphs: Vec<CachedHitGlyph>,
}

impl CachedParagraphHitLayout {
    #[inline]
    fn hit_test(&self, runs: &[NvTextRun], local_x: f32, local_y: f32) -> Option<NodeId> {
        for line in &self.lines {
            if local_y < line.line_top || local_y >= line.line_top + line.line_height {
                continue;
            }
            let start = line.glyph_start as usize;
            let end = start + line.glyph_len as usize;
            if let Some(slice) = self.glyphs.get(start..end) {
                for g in slice {
                    if local_x >= line.align_x + g.x0 && local_x < line.align_x + g.x1 {
                        let run = runs.get(g.run_idx as usize)?;
                        if run.run_flags.contains(TextRunFlags::HIDDEN) {
                            return None;
                        }
                        return (!run.node_id.is_null()).then_some(run.node_id);
                    }
                }
            }
            return None;
        }
        None
    }
}

fn hash_paragraph_hit_layout(view: &NvTextParagraphView, width_bits: u32) -> (u64, u64) {
    let text = paragraph_text_str(view);
    let runs = paragraph_runs(view);
    let mut h = Xxh64Hasher::new(0x4849_5450);
    h.update(text.as_bytes());
    h.update(&[0xFF]);
    h.update_u32(view.max_lines);
    h.update(&[
        view.text_align,
        view.white_space,
        view.word_break,
        view.overflow_wrap,
        view.base_direction,
    ]);
    for r in runs {
        h.update_u32(r.text_off.raw());
        h.update_u32(r.text_len.raw());
        h.update_u32(r.font_size.to_bits());
        h.update_u32(r.letter_spacing.to_bits());
        h.update_u32(r.line_height.to_bits());
        h.update(&r.font_weight.to_le_bytes());
        h.update(&[r.line_height_unit, r.font_style, r.vertical_align]);
        if r.font_family_len.raw() > 0 {
            h.update(run_font_family(view, r).as_bytes());
            h.update(&[0xFE]);
        }
        for ax in paragraph_run_variations(view, r) {
            h.update_u32(ax.tag);
            h.update_u32(ax.value.to_bits());
        }
    }
    let layout_hash = h.digest();
    let mut kh = Xxh64Hasher::new(0x4849_544B);
    kh.update_u64(layout_hash);
    kh.update_u32(width_bits);
    (layout_hash, kh.digest())
}

/// Shaped glyph belonging to one colored/styled run inside a multi-run paragraph (used by Skia).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkiaParagraphGlyph {
    /// `fontdb` face identifier for this glyph.
    pub font_id: cosmic_text::fontdb::ID,
    /// Font-specific glyph index.
    pub glyph_id: u16,
    /// Logical font size in points/pixels.
    pub font_size: f32,
    /// Resolved CSS font weight (`100..=900`).
    pub font_weight: u16,
    /// Foreground RGBA color for this glyph run.
    pub color: ColorRgba,
    /// Owning run index inside `SceneParagraph::runs` (used to look up per-run `FontVariations`).
    pub run_idx: u32,
    /// Horizontal glyph baseline origin in logical paragraph-local coordinates.
    pub x: f32,
    /// Vertical glyph baseline origin in logical paragraph-local coordinates.
    pub y: f32,
}

/// Shaped multi-run paragraph geometry ready for Skia `TextBlob` batching and decoration painting.
#[derive(Debug, Default)]
pub struct SkiaShapedParagraph {
    /// Shaped glyphs across all visible runs in the paragraph.
    pub glyphs: Vec<SkiaParagraphGlyph>,
    /// Inline background highlight rectangles and their fill colors.
    pub bg_rects: Vec<(LayoutRect, ColorRgba)>,
    /// Text decoration rectangles (underlines / strikethroughs) and their fill colors.
    pub decor_rects: Vec<(LayoutRect, ColorRgba)>,
    /// Focus ring rectangles around focused inline elements.
    pub focus_rects: Vec<LayoutRect>,
}

impl SkiaShapedParagraph {
    /// Clears all shaped vectors while retaining allocated capacity for reuse.
    pub fn clear(&mut self) {
        self.glyphs.clear();
        self.bg_rects.clear();
        self.decor_rects.clear();
        self.focus_rects.clear();
    }
}

/// Strips one matching pair of outer single or double quotes from a trimmed CSS font-family token.
#[inline]
fn unquote_family_token(raw: &str) -> &str {
    let t = raw.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"'))
            || (t.starts_with('\'') && t.ends_with('\'')))
    {
        t[1..t.len() - 1].trim()
    } else {
        t
    }
}

#[inline]
fn generic_css_family(t: &str) -> Option<Family<'static>> {
    const MAP: &[(&str, Family<'static>)] = &[
        ("sans-serif", Family::SansSerif), ("system-ui", Family::SansSerif),
        ("-apple-system", Family::SansSerif), ("blinkmacsystemfont", Family::SansSerif),
        ("ui-sans-serif", Family::SansSerif), ("serif", Family::Serif),
        ("ui-serif", Family::Serif), ("monospace", Family::Monospace),
        ("ui-monospace", Family::Monospace), ("cursive", Family::Cursive),
        ("fantasy", Family::Fantasy),
    ];
    MAP.iter().find_map(|&(k, f)| t.eq_ignore_ascii_case(k).then_some(f))
}

/// Resolves a comma-separated CSS `font-family` fallback list against `db`, returning the first
/// generic CSS family keyword or installed `fontdb` family (case-insensitive match).
pub(crate) fn resolve_css_font_family<'a>(
    db: &cosmic_text::fontdb::Database,
    raw: &'a str,
) -> Family<'a> {
    for token in raw
        .split(',')
        .map(unquote_family_token)
        .filter(|s| !s.is_empty())
    {
        if let Some(generic) = generic_css_family(token) {
            return generic;
        }
        let installed = db.faces().any(|face| {
            face.families
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(token))
        });
        if installed {
            return Family::Name(token);
        }
    }
    Family::SansSerif
}

#[inline]
fn map_font_style(raw: u8) -> Style {
    match FontStyle::from_word(u32::from(raw)) {
        FontStyle::Italic => Style::Italic,
        FontStyle::Oblique => Style::Oblique,
        FontStyle::Normal => Style::Normal,
    }
}

#[inline]
pub(crate) fn effective_paragraph_align(text_align: u8, base_direction: u8) -> TextAlign {
    let rtl = base_direction == NV_BASE_DIR_RTL;
    match TextAlign::from_word(u32::from(text_align)) {
        TextAlign::Start => if rtl { TextAlign::Right } else { TextAlign::Left },
        TextAlign::End => if rtl { TextAlign::Left } else { TextAlign::Right },
        other => normalize_text_align(other),
    }
}

#[inline]
pub(super) fn vertical_align_shift(vertical_align: u8, font_size: f32) -> f32 {
    match VerticalAlign::from_word(u32::from(vertical_align)) {
        VerticalAlign::Super => -font_size * 0.35,
        VerticalAlign::Sub => font_size * 0.18,
        _ => 0.0,
    }
}

#[inline]
fn run_attrs<'a>(
    db: &cosmic_text::fontdb::Database,
    view: &'a NvTextParagraphView,
    run: &NvTextRun,
    run_idx: usize,
    axes: &[NvFontVariationAxis],
) -> Attrs<'a> {
    let fs = sanitize_font_size(run.font_size);
    let lh = run_line_height_points(run).unwrap_or_else(|| line_height_for(fs));
    let mut attrs = Attrs::new()
        .family(resolve_css_font_family(db, run_font_family(view, run)))
        .weight(Weight(sanitize_font_weight(run.font_weight)))
        .style(map_font_style(run.font_style))
        .metrics(Metrics::new(fs, lh))
        .metadata(run_idx);
    if run.letter_spacing.is_finite() && run.letter_spacing != 0.0 && fs > 0.0 {
        attrs = attrs.letter_spacing(run.letter_spacing / fs);
    }
    if !axes.is_empty() {
        attrs = paint::apply_variation_attrs(attrs, axes);
    }
    attrs
}

pub(super) fn build_paragraph_buffer(
    font_system: &mut FontSystemSlot,
    view: &NvTextParagraphView,
    wrap_width: Option<f32>,
) -> Option<Buffer> {
    let runs = paragraph_runs(view);
    build_paragraph_buffer_with_axes(font_system, view, wrap_width, |idx| {
        runs.get(idx).map_or(&[], |r| paragraph_run_variations(view, r))
    })
}

pub(super) fn build_paragraph_buffer_with_axes<'a, F>(
    font_system: &mut FontSystemSlot,
    view: &'a NvTextParagraphView,
    wrap_width: Option<f32>,
    run_axes: F,
) -> Option<Buffer>
where
    F: Fn(usize) -> &'a [NvFontVariationAxis],
{
    let full_text = paragraph_text_str(view);
    let runs = paragraph_runs(view);
    if full_text.is_empty() || runs.is_empty() {
        return None;
    }
    let _ = font_system.ensure_fonts_for_text(full_text, "");
    for r in runs {
        let fam = run_font_family(view, r);
        if !fam.is_empty() {
            let _ = font_system.ensure_fonts_for_text("", fam);
        }
    }

    let first_fs = sanitize_font_size(runs[0].font_size);
    let first_lh = run_line_height_points(&runs[0]).unwrap_or_else(|| line_height_for(first_fs));
    let mut buffer = Buffer::new_empty(Metrics::new(first_fs, first_lh));

    let wraps = paragraph_wraps(view.white_space);
    let wrap_mode = if !wraps {
        Wrap::None
    } else if WordBreak::from_word(u32::from(view.word_break)) == WordBreak::BreakAll {
        Wrap::Glyph
    } else if OverflowWrap::from_word(u32::from(view.overflow_wrap)) == OverflowWrap::Normal {
        Wrap::Word
    } else {
        Wrap::WordOrGlyph
    };
    buffer.set_wrap(wrap_mode);
    let effective_w = if wraps {
        sanitize_wrap_width(wrap_width)
    } else {
        None
    };
    let max_run_lh = if view.max_lines > 0 {
        runs.iter().fold(first_lh, |acc, r| {
            let fs = sanitize_font_size(r.font_size);
            let lh = run_line_height_points(r).unwrap_or_else(|| line_height_for(fs));
            acc.max(lh)
        })
    } else {
        first_lh
    };
    buffer.set_size(
        effective_w,
        crate::text::font_source::max_lines_shape_height(view.max_lines, max_run_lh),
    );

    {
        let db = font_system.db();
        let default_attrs = run_attrs(db, view, &runs[0], 0, run_axes(0));
        // `cosmic-text` 0.19 calls `unicode_bidi::BidiInfo::new(line, None)` (first-strong P2/P3
        // auto-detection), so inject a zero-width strong directional mark (`RLM`/`LRM`, tagged with
        // sentinel `metadata = usize::MAX`) at the start of every line whenever `base_direction` is
        // explicitly RTL or LTR. Passing `Some(Align::Left)` normalizes `glyph.x` to `[0, line_w]` in
        // both LTR and RTL so `line_align_offset_logical` applies the exact single alignment shift.
        let dir_mark = match view.base_direction {
            NV_BASE_DIR_RTL => Some("\u{200F}"),
            NV_BASE_DIR_LTR => Some("\u{200E}"),
            _ => None,
        };
        if let Some(mark) = dir_mark {
            let mark_attrs = default_attrs.clone().metadata(usize::MAX);
            let mut spans: Vec<(&str, Attrs<'_>)> = Vec::with_capacity(runs.len() + 2);
            spans.push((mark, mark_attrs.clone()));
            for (idx, r) in runs.iter().enumerate() {
                let slice = run_text_slice(full_text, r);
                let attrs = run_attrs(db, view, r, idx, run_axes(idx));
                if slice.contains('\n') {
                    let mut rest = slice;
                    while let Some(pos) = rest.find('\n') {
                        spans.push((&rest[..=pos], attrs.clone()));
                        spans.push((mark, mark_attrs.clone()));
                        rest = &rest[pos + 1..];
                    }
                    if !rest.is_empty() {
                        spans.push((rest, attrs));
                    }
                } else {
                    spans.push((slice, attrs));
                }
            }
            buffer.set_rich_text(spans, &default_attrs, Shaping::Advanced, Some(Align::Left));
        } else {
            let spans = runs.iter().enumerate().map(|(idx, r)| {
                (run_text_slice(full_text, r), run_attrs(db, view, r, idx, run_axes(idx)))
            });
            buffer.set_rich_text(spans, &default_attrs, Shaping::Advanced, Some(Align::Left));
        }
    }
    buffer.shape_until_scroll(font_system, false);
    Some(buffer)
}

#[inline]
fn is_fast_single_run_measure(view: &NvTextParagraphView) -> bool {
    if view.run_count != 1 || view.max_lines != 0 {
        return false;
    }
    let Some(run) = paragraph_runs(view).first() else {
        return false;
    };
    run.font_family_len.raw() == 0
        && run.font_var_len == 0
        && FontStyle::from_word(u32::from(run.font_style)) == FontStyle::Normal
        && run.letter_spacing == 0.0
        && run.line_height_unit == NV_LINE_HEIGHT_AUTO
        && WordBreak::from_word(u32::from(view.word_break)) == WordBreak::Normal
}

impl CosmicTextEngine {
    /// Measures a multi-run [`NvTextParagraphView`] under an optional `max_width` wrapping bound.
    pub fn measure_paragraph_view(
        &self,
        view: &NvTextParagraphView,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        let text = paragraph_text_str(view);
        let runs = paragraph_runs(view);
        if text.is_empty() || runs.is_empty() {
            return (0.0, 0.0);
        }
        let wraps = paragraph_wraps(view.white_space);
        let effective_mw = max_width.filter(|_| wraps);
        if is_fast_single_run_measure(view) {
            return self.measure_text_with_weight(
                text,
                runs[0].font_size,
                runs[0].font_weight,
                effective_mw,
            );
        }
        if !self.has_system_fonts() {
            return heuristic_measure_paragraph(view, max_width);
        }
        if let Some(mw) = effective_mw
            && (!mw.is_finite() || mw <= 0.0)
        {
            let fs = sanitize_font_size(runs[0].font_size);
            let lh = run_line_height_points(&runs[0]).unwrap_or_else(|| line_height_for(fs));
            let explicit_lines = text.split('\n').count().max(1);
            let capped = if view.max_lines > 0 {
                explicit_lines.min(view.max_lines as usize)
            } else {
                explicit_lines
            };
            return (0.0, (capped as f32 * lh).ceil());
        }

        let norm_mw = effective_mw.map(canonical_f32);
        let has_variations = view.variation_count > 0 && !view.variations.is_null();
        let buffer = {
            let mut font_system = self.lock_font_system();
            let buf = build_paragraph_buffer(&mut font_system, view, norm_mw);
            self.sync_loaded_font_count(&font_system);
            buf
        };
        let Some(buffer) = buffer else {
            return (0.0, 0.0);
        };
        if has_variations {
            return self.measure_varied_paragraph_buffer(view, &buffer, norm_mw);
        }

        let mut max_line_w = 0.0f32;
        let mut total_h = 0.0f32;
        let mut line_count = 0usize;
        for layout_run in buffer.layout_runs() {
            if view.max_lines > 0 && line_count >= view.max_lines as usize {
                break;
            }
            if layout_run.line_w.is_finite() {
                max_line_w = max_line_w.max(layout_run.line_w);
            }
            let bottom = layout_run.line_top + layout_run.line_height;
            if bottom.is_finite() {
                total_h = total_h.max(bottom);
            }
            line_count += 1;
        }
        let fallback_lh = run_line_height_points(&runs[0])
            .unwrap_or_else(|| line_height_for(sanitize_font_size(runs[0].font_size)));
        if line_count == 0 {
            let explicit_lines = text.split('\n').count().max(1) as f32;
            return (1.0, (explicit_lines * fallback_lh).ceil());
        }
        let ceiled_w = (max_line_w + 1.0).ceil().max(1.0);
        let final_w = match norm_mw {
            Some(mw) => ceiled_w.min(mw),
            None => ceiled_w,
        };
        (final_w, total_h.max(fallback_lh).ceil())
    }

    /// Strictly hit-tests `(local_x, local_y)` against visual glyph bounds of `view`.
    ///
    /// Never clamps coordinates on trailing empty whitespace or before the line start
    /// (`[INV:bidi-hit-test-no-clamp]`).
    pub fn hit_test_paragraph_view(
        &self,
        view: &NvTextParagraphView,
        box_width: f32,
        local_x: f32,
        local_y: f32,
    ) -> Option<NodeId> {
        if !local_x.is_finite()
            || !local_y.is_finite()
            || !box_width.is_finite()
            || local_x < 0.0
            || local_y < 0.0
        {
            return None;
        }
        let runs = paragraph_runs(view);
        if runs.is_empty() || paragraph_text_str(view).is_empty() {
            return None;
        }
        if !self.has_system_fonts() {
            return heuristic_hit_test_paragraph(view, box_width, local_x, local_y);
        }

        let width_bits = canonical_f32((box_width * 4.0).round() * 0.25).to_bits();
        let (layout_hash, cache_key) = hash_paragraph_hit_layout(view, width_bits);
        if let Ok(mut cache) = self.para_hit_cache.lock()
            && let Some(entry) = cache.get_mut(&cache_key)
            && entry.layout_hash == layout_hash
            && entry.width_bits == width_bits
        {
            return entry.hit_test(runs, local_x, local_y);
        }

        let wrap_w = wrap_width_from_rect(box_width);
        let align = effective_paragraph_align(view.text_align, view.base_direction);
        let (entry, epoch) = {
            let mut font_system = self.lock_font_system();
            let epoch = self.font_epoch();
            let buffer = build_paragraph_buffer(&mut font_system, view, wrap_w)?;
            self.sync_loaded_font_count(&font_system);
            let mut lines = Vec::new();
            let mut glyphs = Vec::new();
            for (line_idx, layout_run) in buffer.layout_runs().enumerate() {
                if view.max_lines > 0 && line_idx >= view.max_lines as usize {
                    break;
                }
                let align_x = line_align_offset_logical(align, box_width, layout_run.line_w);
                let g_start = glyphs.len() as u32;
                for glyph in layout_run.glyphs {
                    if glyph.metadata >= runs.len() {
                        continue;
                    }
                    glyphs.push(CachedHitGlyph {
                        x0: glyph.x,
                        x1: glyph.x + glyph.w.max(0.0),
                        run_idx: glyph.metadata as u32,
                    });
                }
                let g_len = (glyphs.len() as u32) - g_start;
                lines.push(CachedHitLine {
                    line_top: layout_run.line_top,
                    line_height: layout_run.line_height,
                    align_x,
                    glyph_start: g_start,
                    glyph_len: g_len,
                });
            }
            (CachedParagraphHitLayout { layout_hash, width_bits, lines, glyphs }, epoch)
        };
        let hit = entry.hit_test(runs, local_x, local_y);
        if let Ok(mut cache) = self.para_hit_cache.lock()
            && self.font_epoch() == epoch
        {
            let est_bytes = 96
                + entry.lines.len() * std::mem::size_of::<CachedHitLine>()
                + entry.glyphs.len() * std::mem::size_of::<CachedHitGlyph>();
            cache.insert(cache_key, entry, est_bytes);
        }
        hit
    }

    /// Computes the union bounding box (in paragraph-local coordinates) of all visual glyphs
    /// belonging to inline `target` (or its inline descendants) inside `view`.
    pub fn inline_node_bounds(
        &self,
        view: &NvTextParagraphView,
        box_width: f32,
        target: NodeId,
        store: &NodeStore,
    ) -> Option<LayoutRect> {
        let runs = paragraph_runs(view);
        if runs.is_empty() || paragraph_text_str(view).is_empty() || !self.has_system_fonts() {
            return None;
        }
        let wrap_w = wrap_width_from_rect(box_width);
        let align = effective_paragraph_align(view.text_align, view.base_direction);
        let mut font_system = self.lock_font_system();
        let buffer = build_paragraph_buffer(&mut font_system, view, wrap_w)?;
        self.sync_loaded_font_count(&font_system);

        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut found = false;

        for (line_idx, layout_run) in buffer.layout_runs().enumerate() {
            if view.max_lines > 0 && line_idx >= view.max_lines as usize {
                break;
            }
            let align_x = line_align_offset_logical(align, box_width, layout_run.line_w);
            for glyph in layout_run.glyphs {
                let Some(run) = runs.get(glyph.metadata) else {
                    continue;
                };
                if !is_same_or_inline_descendant(store, run.node_id, target) {
                    continue;
                }
                let gx0 = align_x + glyph.x;
                let gx1 = gx0 + glyph.w.max(0.0);
                min_x = min_x.min(gx0);
                max_x = max_x.max(gx1);
                min_y = min_y.min(layout_run.line_top);
                max_y = max_y.max(layout_run.line_top + layout_run.line_height);
                found = true;
            }
        }
        found.then_some(LayoutRect {
            x: min_x,
            y: min_y,
            width: (max_x - min_x).max(0.0),
            height: (max_y - min_y).max(0.0),
        })
    }
}
