//! Multi-run rich paragraph measurement, strict visual-bounds BiDi hit-testing (zero trailing
//! whitespace clamping), inline bounding-box queries, and backend-neutral shaped paragraph
//! geometry powered by `cosmic-text` (`Buffer::set_rich_text`).

mod highlights;
mod inline_flow;
mod inline_flow_break;
mod shape;
mod wrap;
pub(crate) use inline_flow::{CachedInlineFlow, InlineFlowScratch};
#[cfg(test)]
mod features_tests;

use cosmic_text::{Align, Attrs, Buffer, Metrics, Shaping, Style, Wrap};
use nativeview_abi::{
    ColorRgba, NodeId, NvTextParagraphView, NvTextRun, TextRunFlags, Xxh64Hasher, NV_BASE_DIR_LTR,
    NV_BASE_DIR_RTL, NV_LINE_HEIGHT_AUTO, NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS,
};
use nativeview_compositor::paragraph_arena::is_same_or_inline_descendant;
use nativeview_engine::LayoutRect;
use nativeview_layout::{
    SelectionHandleGeometry, heuristic_hit_test_paragraph, heuristic_measure_paragraph,
    paragraph_run_features, paragraph_run_variations, paragraph_runs, paragraph_text_str,
    paragraph_wraps_with, run_font_family, run_line_height_points, run_text_slice,
};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{
    FontStyle, OverflowWrap, TextAlign, TextDecorationStyle, WordBreak,
};

use crate::cache::{
    canonical_f32, is_min_content_probe, line_align_offset_logical, line_height_for,
    min_content_wrap, normalize_text_align, sanitize_font_size,
    sanitize_wrap_width, wrap_width_from_rect, MIN_CONTENT_PROBE_WIDTH,
};
use crate::fallback::FontSystemSlot;
pub use crate::family::{
    resolve_css_font_family, resolve_css_font_family_with_overrides, GenericFamily,
    GenericFamilyOverrides,
};
use crate::CosmicTextEngine;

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
        view.text_wrap,
    ]);
    for r in runs {
        h.update_u32(r.text_off.raw());
        h.update_u32(r.text_len.raw());
        h.update_u32(r.font_size.to_bits());
        h.update_u32(r.letter_spacing.to_bits());
        h.update_u32(r.line_height.to_bits());
        h.update(&r.font_weight.to_le_bytes());
        h.update(&[r.line_height_unit, r.font_style]);
        if r.font_family_len.raw() > 0 {
            h.update(run_font_family(view, r).as_bytes());
            h.update(&[0xFE]);
        }
        for ax in paragraph_run_variations(view, r)
            .iter()
            .chain(paragraph_run_features(view, r))
        {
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

/// Shaped glyph belonging to one colored/styled run inside a multi-run paragraph, shared across
/// raster (Skia) and vector (SVG) backends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParagraphGlyph {
    /// `fontdb` face identifier for this glyph.
    pub font_id: cosmic_text::fontdb::ID,
    /// Font-specific glyph index.
    pub glyph_id: crate::GlyphId,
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

/// One shaped text decoration line (underline, overline, or line-through) with its style.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextDecorStroke {
    /// Paragraph-local decoration strip (`height` = stroke thickness).
    pub rect: LayoutRect,
    /// Paragraph-local baseline of the line of text it belongs to.
    pub baseline: f32,
    /// RGBA stroke color.
    pub color: ColorRgba,
    /// Stroke pattern. `Double` resolves to two parallel bars via [`Self::resolved_rects`]
    /// once the target surface's device pixel scale is known.
    pub style: TextDecorationStyle,
    /// A strike-through lies over the glyphs, underlines and overlines lie behind them.
    pub over_text: bool,
    /// Growth direction for `Double` and hairline clamping (`+1` underline down, `-1` overline up,
    /// `0` line-through / centered double).
    pub double_dir: i8,
    /// Minimum center-to-center pitch for auto-thickness `Double` strokes (`0.0` = `h + 1.0`).
    pub double_pitch: f32,
}

impl TextDecorStroke {
    /// Minimum visible stroke thickness in logical units for a device pixel `scale` (`1 / scale`,
    /// falling back to `1.0` for vector/unscaled surfaces or non-positive scales). Matches CSS
    /// Text Decoration 4 §3.3 (a `0` thickness resolves to one device pixel).
    #[inline]
    pub fn hairline(scale: f32) -> f32 {
        if scale.is_finite() && scale > 0.0 {
            scale.recip()
        } else {
            1.0
        }
    }

    /// Effective painted thickness of this stroke in logical units at `scale` (clamped up to
    /// [`Self::hairline`], never below one device pixel). Returns `None` when geometry is
    /// non-finite, `width <= 0`, or `height < 0`.
    #[inline]
    pub fn stroke_thickness(&self, scale: f32) -> Option<f32> {
        let r = self.rect;
        if !r.x.is_finite()
            || !r.y.is_finite()
            || !r.width.is_finite()
            || !r.height.is_finite()
            || r.width <= 0.0
            || r.height < 0.0
        {
            return None;
        }
        Some(r.height.max(Self::hairline(scale)))
    }

    /// Resolves the stroke into 1 (or 2 for [`TextDecorationStyle::Double`]) painted rectangles in
    /// paragraph-local coordinates at device pixel `scale`.
    ///
    /// Clamps thickness up to [`Self::hairline`] *before* computing double-line separation so a
    /// zero-thickness double line stays two separated bars at every scale.
    #[inline]
    pub fn resolved_rects(&self, scale: f32) -> ([LayoutRect; 2], usize) {
        let Some(h) = self.stroke_thickness(scale) else {
            return ([LayoutRect::default(); 2], 0);
        };
        let delta = h - self.rect.height;
        let base_y = if self.double_dir > 0 {
            self.rect.y
        } else if self.double_dir < 0 {
            self.rect.y - delta
        } else {
            self.rect.y - delta * 0.5
        };
        if self.style != TextDecorationStyle::Double {
            return ([LayoutRect { y: base_y, height: h, ..self.rect }, LayoutRect::default()], 1);
        }
        let pitch = if self.double_pitch > 0.0 {
            self.double_pitch.max(h + 1.0)
        } else {
            h + 1.0
        };
        let (y0, y1) = if self.double_dir > 0 {
            (base_y, base_y + pitch)
        } else if self.double_dir < 0 {
            (base_y, base_y - pitch)
        } else {
            (base_y - pitch * 0.5, base_y + pitch * 0.5)
        };
        (
            [
                LayoutRect { y: y0, height: h, ..self.rect },
                LayoutRect { y: y1, height: h, ..self.rect },
            ],
            2,
        )
    }

    /// Whether its line of text begins inside a box of `height`. An underline may lie below that
    /// box (`text-underline-offset`), but the line of a clipped text goes with its text.
    #[inline]
    pub fn is_visible_in(&self, height: f32) -> bool {
        self.baseline <= height
    }

    /// The strokes of `strokes` that [show](Self::is_visible_in) in a box of `height`, over the
    /// glyphs or behind them.
    pub fn visible(strokes: &[Self], height: f32, over_text: bool) -> impl Iterator<Item = Self> + '_ {
        strokes.iter().copied().filter(move |s| s.over_text == over_text && s.is_visible_in(height))
    }
}

/// Backend-neutral shaped multi-run paragraph geometry ready for glyph rendering (Skia
/// `TextBlob` batching, SVG outlined `<path>`/`<use>`, etc.) and decoration painting.
#[derive(Debug, Default)]
pub struct ShapedParagraph {
    /// Shaped glyphs across all visible runs in the paragraph.
    pub glyphs: Vec<ParagraphGlyph>,
    /// Inline background highlight rectangles and their fill colors.
    pub bg_rects: Vec<(LayoutRect, ColorRgba)>,
    /// Text decoration strokes (underlines / overlines / strikethroughs) and their style.
    pub decor_rects: Vec<TextDecorStroke>,
    /// Focus ring rectangles around focused inline elements.
    pub focus_rects: Vec<LayoutRect>,
    /// Selection and find-in-page highlight rectangles painted behind glyphs (ordered passive ->
    /// active -> selection).
    pub highlight_rects: Vec<(LayoutRect, ColorRgba)>,
    /// Touch selection drag handles painted above glyphs.
    pub handles: Vec<(SelectionHandleGeometry, ColorRgba)>,
}

impl ShapedParagraph {
    /// Clears all shaped vectors while retaining allocated capacity for reuse.
    pub fn clear(&mut self) {
        self.glyphs.clear();
        self.bg_rects.clear();
        self.decor_rects.clear();
        self.focus_rects.clear();
        self.highlight_rects.clear();
        self.handles.clear();
    }
}

#[inline]
fn map_font_style(raw: u8) -> Style {
    match FontStyle::from_word(u32::from(raw)) {
        FontStyle::Italic => Style::Italic,
        FontStyle::Oblique => Style::Oblique,
        FontStyle::Normal => Style::Normal,
    }
}

/// Resolves logical `TextAlign` for a paragraph given its raw alignment and `base_direction`
/// (`Start` / `End` flip under RTL).
#[inline]
pub fn effective_paragraph_align(text_align: u8, base_direction: u8) -> TextAlign {
    let rtl = base_direction == NV_BASE_DIR_RTL;
    match TextAlign::from_word(u32::from(text_align)) {
        TextAlign::Start => {
            if rtl {
                TextAlign::Right
            } else {
                TextAlign::Left
            }
        }
        TextAlign::End => {
            if rtl {
                TextAlign::Left
            } else {
                TextAlign::Right
            }
        }
        other => normalize_text_align(other),
    }
}

#[inline]
fn run_attrs<'a>(
    slot: &'a FontSystemSlot,
    view: &'a NvTextParagraphView,
    run: &NvTextRun,
    run_idx: usize,
) -> Attrs<'a> {
    let fs = sanitize_font_size(run.font_size);
    let lh = run_line_height_points(run).unwrap_or_else(|| line_height_for(fs));
    let family = slot.resolve_css_family(run_font_family(view, run));
    let mut attrs = slot
        .attrs(family, run.font_weight, map_font_style(run.font_style))
        .metrics(Metrics::new(fs, lh))
        .metadata(run_idx);
    if run.letter_spacing.is_finite() && run.letter_spacing != 0.0 && fs > 0.0 {
        attrs = attrs.letter_spacing(run.letter_spacing / fs);
    }
    let axes = paragraph_run_variations(view, run);
    if !axes.is_empty() {
        attrs = shape::apply_variation_attrs(attrs, axes);
    }
    let features = paragraph_run_features(view, run);
    if !features.is_empty() {
        attrs = attrs.font_features(cosmic_text::FontFeatures {
            features: features
                .iter()
                .filter(|f| f.value.is_finite() && f.value >= 0.0)
                .map(|f| cosmic_text::Feature {
                    tag: cosmic_text::FeatureTag::new(&f.tag.to_be_bytes()),
                    value: f.value as u32,
                })
                .collect(),
        });
    }
    attrs
}

pub(super) fn build_paragraph_buffer(
    font_system: &mut FontSystemSlot,
    view: &NvTextParagraphView,
    wrap_width: Option<f32>,
) -> Option<crate::ShapedText> {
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

    let wraps = paragraph_wraps_with(view.white_space, view.text_wrap);
    let word_break = WordBreak::from_word(u32::from(view.word_break));
    let overflow_wrap = OverflowWrap::from_word(u32::from(view.overflow_wrap));
    let min_content = wraps && is_min_content_probe(wrap_width);
    let wrap_mode = if !wraps {
        Wrap::None
    } else if min_content {
        min_content_wrap(word_break, overflow_wrap)
    } else if word_break == WordBreak::BreakAll {
        Wrap::Glyph
    } else if overflow_wrap == OverflowWrap::Normal {
        Wrap::Word
    } else {
        Wrap::WordOrGlyph
    };
    buffer.set_wrap(wrap_mode);
    let effective_w = if min_content {
        Some(MIN_CONTENT_PROBE_WIDTH)
    } else if wraps {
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
    let max_h = crate::font_source::max_lines_shape_height(view.max_lines, max_run_lh);
    buffer.set_size(effective_w, max_h);

    {
        let slot: &FontSystemSlot = font_system;
        let default_attrs = run_attrs(slot, view, &runs[0], 0);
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
                let attrs = run_attrs(slot, view, r, idx);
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
            let spans = runs
                .iter()
                .enumerate()
                .map(|(idx, r)| (run_text_slice(full_text, r), run_attrs(slot, view, r, idx)));
            buffer.set_rich_text(spans, &default_attrs, Shaping::Advanced, Some(Align::Left));
        }
    }
    let mut buffer = crate::ShapedText::new(buffer);
    buffer.shape(font_system, Some(view));
    if !min_content && wraps {
        wrap::refine_buffer_text_wrap(font_system, &mut buffer, view, effective_w, max_h);
    }
    Some(buffer)
}

#[inline]
fn is_fast_single_run_measure(view: &NvTextParagraphView) -> bool {
    if view.run_count != 1
        || view.max_lines != 0
        || view.text_wrap != 0
        || (view.flags & NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS) != 0
    {
        return false;
    }
    let Some(run) = paragraph_runs(view).first() else {
        return false;
    };
    run.font_family_len.raw() == 0
        && run.font_var_len == 0
        && run.font_feat_len == 0
        && FontStyle::from_word(u32::from(run.font_style)) == FontStyle::Normal
        && run.letter_spacing == 0.0
        && run.line_height_unit == NV_LINE_HEIGHT_AUTO
        && WordBreak::from_word(u32::from(view.word_break)) == WordBreak::Normal
        && OverflowWrap::from_word(u32::from(view.overflow_wrap)) != OverflowWrap::Anywhere
}

fn fallback_first_baseline(runs: &[NvTextRun], height: f32) -> Option<f32> {
    let run = runs.first()?;
    if !height.is_finite() || height <= 0.0 { return None; }
    let fs = sanitize_font_size(run.font_size);
    let lh = run_line_height_points(run).unwrap_or_else(|| line_height_for(fs));
    Some(((lh - fs) * 0.5 + fs * 0.80).clamp(0.0, lh).min(height))
}

impl CosmicTextEngine {
    /// Measures a multi-run [`NvTextParagraphView`] under an optional `max_width` wrapping bound.
    pub fn measure_paragraph_view(&self, view: &NvTextParagraphView, max_width: Option<f32>) -> (f32, f32) {
        let (w, h, _) = self.measure_paragraph_view_with_baseline(view, max_width);
        (w, h)
    }

    /// Measures `view` and returns `(width, height, first_baseline)` where `first_baseline` is
    /// the first line's alphabetic baseline from the content-box top (`None` when empty).
    pub fn measure_paragraph_view_with_baseline(
        &self, view: &NvTextParagraphView, max_width: Option<f32>,
    ) -> (f32, f32, Option<f32>) {
        let (text, runs) = (paragraph_text_str(view), paragraph_runs(view));
        if text.is_empty() || runs.is_empty() { return (0.0, 0.0, None); }
        if (view.flags & NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS) != 0 {
            let (w, h) = self.layout_placeholder_paragraph(view, max_width, &mut Vec::new());
            return (w, h, fallback_first_baseline(runs, h));
        }
        let wraps = paragraph_wraps_with(view.white_space, view.text_wrap);
        let effective_mw = max_width.filter(|_| wraps);
        if is_fast_single_run_measure(view) {
            let style = nativeview_layout::single_run_text_style(view, &runs[0]);
            let m = self.measure_metrics_styled(text, &style, effective_mw);
            return (m.width, m.height, (m.line_count > 0 && m.first_baseline.is_finite()).then_some(m.first_baseline));
        }
        if !self.has_system_fonts() {
            let (w, h) = heuristic_measure_paragraph(view, max_width);
            return (w, h, fallback_first_baseline(runs, h));
        }
        // A min-content probe shapes at the probe width and is never clamped to it.
        let norm_mw = effective_mw.map(canonical_f32);
        let clamp_mw = norm_mw.filter(|_| !is_min_content_probe(effective_mw));
        let buffer = {
            let mut font_system = self.lock_font_system();
            let buf = build_paragraph_buffer(&mut font_system, view, norm_mw);
            self.sync_loaded_font_count(&font_system);
            buf
        };
        let Some(buffer) = buffer else { return (0.0, 0.0, None); };
        let (mut max_line_w, mut total_h, mut first_baseline, mut line_count) = (0.0f32, 0.0f32, None, 0usize);
        for layout_run in buffer.layout_runs() {
            if view.max_lines > 0 && line_count >= view.max_lines as usize { break; }
            if line_count == 0 && layout_run.line_y.is_finite() { first_baseline = Some(layout_run.line_y); }
            if layout_run.line_w.is_finite() { max_line_w = max_line_w.max(layout_run.line_w); }
            let bottom = layout_run.line_top + layout_run.line_height;
            if bottom.is_finite() { total_h = total_h.max(bottom); }
            line_count += 1;
        }
        let fallback_lh = run_line_height_points(&runs[0])
            .unwrap_or_else(|| line_height_for(sanitize_font_size(runs[0].font_size)));
        if line_count == 0 {
            let h = (text.split('\n').count().max(1) as f32 * fallback_lh).ceil();
            return (1.0, h, fallback_first_baseline(runs, h));
        }
        let final_w = clamp_mw.map_or((max_line_w + 1.0).ceil().max(1.0), |mw| (max_line_w + 1.0).ceil().max(1.0).min(mw));
        let final_h = total_h.max(fallback_lh).ceil();
        let fb = first_baseline.map(|y| y.clamp(0.0, final_h)).or_else(|| fallback_first_baseline(runs, final_h));
        (final_w, final_h, fb)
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
        if (view.flags & NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS) != 0 {
            return self.hit_test_placeholder_paragraph(view, box_width, local_x, local_y);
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
            (
                CachedParagraphHitLayout {
                    layout_hash,
                    width_bits,
                    lines,
                    glyphs,
                },
                epoch,
            )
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
        if (view.flags & NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS) != 0 {
            return self.inline_node_bounds_placeholder(view, box_width, target, store);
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
