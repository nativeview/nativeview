//! Custom font loading ([`CosmicTextEngine::load_font_bytes`] / [`CosmicFontSource`]) and exact
//! HarfBuzz baseline / caret / hit-test queries for [`nativeview_layout::TextMeasurer`].

use std::sync::atomic::Ordering;
use std::sync::Arc;

use cosmic_text::fontdb::{Family as DbFamily, Query as DbQuery, Style as DbStyle, Weight as DbWeight};
use cosmic_text::{Attrs, Buffer, FontSystem, Metrics, Shaping, Style, Weight, Wrap};
use nativeview_engine::editing::clamp_grapheme_boundary;
use nativeview_layout::{
    clamp_char_boundary, fallback_line_metrics, paragraph_start_byte, CaretRect,
    HeuristicTextMeasurer, TextHitPosition, TextMeasurer, TextMetrics, TextStyle,
};
use unicode_segmentation::UnicodeSegmentation;
use nativeview_resources::{AssetBytes, AssetError, FontFaceData, FontQuery, FontSource, FontSourceChain};
use nativeview_tables::tables::FontStyle;

use crate::text::CosmicTextEngine;
use crate::text_cache::{
    canonical_f32, hash_measure_key, is_min_content_probe, line_height_for, min_content_wrap,
    sanitize_font_size, sanitize_font_weight, sanitize_wrap_width, wrap_key, MeasureCacheEntry,
    MeasureKeyMeta, MIN_CONTENT_PROBE_WIDTH,
};

/// [`FontSource`] adapter exposing faces already loaded in a [`CosmicTextEngine`]'s `fontdb`.
#[derive(Debug, Clone)]
pub struct CosmicFontSource {
    engine: Arc<CosmicTextEngine>,
}

impl CosmicFontSource {
    /// Registered name of this [`FontSource`] implementation (`"cosmic-text"`).
    pub const SOURCE_NAME: &'static str = "cosmic-text";

    /// Wraps an explicit [`CosmicTextEngine`] as a [`FontSource`].
    #[inline]
    pub fn new(engine: Arc<CosmicTextEngine>) -> Self { Self { engine } }

    /// Creates a [`CosmicFontSource`] backed by [`CosmicTextEngine::shared`].
    #[inline]
    pub fn shared() -> Self { Self::new(CosmicTextEngine::shared()) }
}

impl FontSource for CosmicFontSource {
    fn name(&self) -> &'static str { Self::SOURCE_NAME }

    fn load_font(&self, query: &FontQuery<'_>) -> Option<Result<FontFaceData, AssetError>> {
        let family = query.family.trim();
        if family.is_empty() { return None; }
        let mut fs = self.engine.lock_font_system();
        if fs.ensure_fonts_for_text("", family) {
            self.engine.sync_loaded_font_count(&fs);
        }
        let db = fs.db();
        let resolved = crate::text_paragraph::resolve_css_font_family(db, family);
        let db_family = match resolved {
            cosmic_text::Family::Name(n) => DbFamily::Name(n),
            cosmic_text::Family::Serif => DbFamily::Serif,
            cosmic_text::Family::SansSerif => DbFamily::SansSerif,
            cosmic_text::Family::Cursive => DbFamily::Cursive,
            cosmic_text::Family::Fantasy => DbFamily::Fantasy,
            cosmic_text::Family::Monospace => DbFamily::Monospace,
        };
        let id = db.query(&DbQuery {
            families: &[db_family],
            weight: DbWeight(sanitize_font_weight(query.weight)),
            style: if query.italic { DbStyle::Italic } else { DbStyle::Normal },
            stretch: cosmic_text::fontdb::Stretch::Normal,
        })?;
        let info = db.face(id)?;
        let (weight, italic) = (info.weight.0, matches!(info.style, DbStyle::Italic | DbStyle::Oblique));
        db.with_face_data(id, |bytes, face_index| {
            Ok(FontFaceData { family: Arc::from(family), weight, italic, bytes: AssetBytes::Owned(bytes.to_vec()), face_index: nativeview_resources::FaceIndex(face_index) })
        })
    }
}

impl CosmicTextEngine {
    /// Loads raw TrueType/OpenType/TTC font bytes into this engine's `fontdb`, invalidating cached
    /// text measurements when at least one face is added. Returns the number of added faces.
    pub fn load_font_bytes(&self, bytes: impl Into<Vec<u8>>) -> usize {
        let mut fs = self.lock_font_system();
        let before = fs.db().len();
        fs.db_mut().load_font_data(bytes.into());
        let after = fs.db().len();
        let delta = after.saturating_sub(before);
        if delta > 0 {
            let sans = DbQuery { families: &[DbFamily::SansSerif], ..DbQuery::default() };
            let fallback = if fs.db().query(&sans).is_none() {
                fs.db().faces().find_map(|f| f.families.first().map(|(n, _)| n.clone()))
            } else {
                None
            };
            if let Some(first) = fallback {
                fs.db_mut().set_sans_serif_family(first);
            }
            self.loaded_font_count.store(after, Ordering::Release);
            self.has_system_fonts.store(true, Ordering::Release);
            self.font_epoch.fetch_add(1, Ordering::AcqRel);
            self.clear_caches();
        }
        delta
    }

    /// Loads a resolved [`FontFaceData`] into this engine (moves `AssetBytes::Owned` with zero copy).
    #[inline]
    pub fn load_font_face(&self, face: FontFaceData) -> usize { self.load_font_bytes(face.bytes.into_vec()) }

    /// Queries [`FontSourceChain::global`] for `query` and loads the resulting face into this engine.
    pub fn load_from_font_source(&self, query: &FontQuery<'_>) -> Result<usize, AssetError> {
        let face = FontSourceChain::global().load_font(query).ok_or(AssetError::NotFound)??;
        Ok(self.load_font_face(face))
    }

    /// Loads a font from `uri` via [`FontSourceChain::global`] (falling back to `AssetSourceChain`).
    pub fn load_font_uri(&self, uri: &str) -> Result<usize, AssetError> {
        let face = FontSourceChain::global().load_uri(uri).ok_or(AssetError::NotFound)??;
        Ok(self.load_font_face(face))
    }

    /// Measures `text` without reading from or inserting into `measure_cache` (for sensitive /
    /// password inputs so raw secrets never enter shared text-measurement LRU caches).
    pub fn measure_metrics_uncached(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
    ) -> TextMetrics {
        self.measure_metrics_inner(text, style, max_width, false)
    }

    pub(crate) fn measure_metrics_styled(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>) -> TextMetrics {
        self.measure_metrics_inner(text, style, max_width, true)
    }

    fn measure_metrics_inner(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        allow_cache: bool,
    ) -> TextMetrics {
        if text.is_empty() || style.font_size == 0.0 { return TextMetrics::default(); }
        if !self.has_system_fonts() { return HeuristicTextMeasurer.measure_metrics(text, style, max_width); }
        let fs = sanitize_font_size(style.font_size);
        let lh = canonical_f32(style.line_height_points().unwrap_or_else(|| line_height_for(fs)));
        let (wrap_w, wrap, min_content) = styled_wrap(style, max_width);
        let family_key = style.font_family.trim();
        let letter_spacing = if style.letter_spacing.is_finite() {
            canonical_f32(style.letter_spacing)
        } else {
            0.0
        };
        let meta = MeasureKeyMeta {
            font_size_bits: canonical_f32(fs).to_bits(),
            line_height_bits: lh.to_bits(),
            letter_spacing_bits: letter_spacing.to_bits(),
            font_weight: sanitize_font_weight(style.font_weight),
            font_style: style.font_style as u8,
            text_transform: style.text_transform as u8,
            max_lines: style.max_lines,
            max_width_bits: wrap_w.map_or(u32::MAX, |w| canonical_f32(w).to_bits()),
            wrap: wrap_key(wrap),
        };
        let cache_key = if allow_cache {
            let h = hash_measure_key(text, family_key, meta);
            let fe = self.font_epoch.load(Ordering::Acquire);
            let te = self.trim_epoch.load(Ordering::Acquire);
            if let Some(m) = crate::text_cache::l1_measure_get(self.engine_id, fe, te, h) {
                return m;
            }
            if let Ok(mut cache) = self.measure_cache.lock()
                && let Some(entry) = cache.get_mut(&h)
                && entry.matches(text, family_key, meta)
            {
                crate::text_cache::l1_measure_put(self.engine_id, fe, te, h, entry.metrics);
                return entry.metrics;
            }
            Some((h, te))
        } else {
            None
        };
        let (metrics, epoch) = {
            let mut font_system = self.lock_font_system();
            if font_system.ensure_fonts_for_text(text, style.font_family) {
                self.sync_loaded_font_count(&font_system);
            }
            let epoch = self.font_epoch();
            let buffer = shape_styled_buffer(&mut font_system, text, style, fs, lh, wrap_w, wrap);
            let (mut max_w, mut total_h, mut first_b, mut last_b, mut lines) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0u32);
            for run in buffer.layout_runs() {
                if style.max_lines > 0 && lines >= style.max_lines { break; }
                if run.line_w.is_finite() { max_w = max_w.max(run.line_w); }
                let bottom = run.line_top + run.line_height;
                if bottom.is_finite() { total_h = total_h.max(bottom); }
                let base = if run.line_y.is_finite() { run.line_y } else { run.line_top + fs * 0.80 };
                if lines == 0 { first_b = base; }
                last_b = base;
                lines = lines.saturating_add(1);
            }
            let m = if lines == 0 {
                fallback_line_metrics(text, style.max_lines, fs, lh, 1.0)
            } else {
                let ceiled_w = (max_w + 1.0).ceil().max(1.0);
                let width = match wrap_w {
                    Some(mw) if !min_content => ceiled_w.min(mw),
                    _ => ceiled_w,
                };
                let height = total_h.max(lh).ceil();
                TextMetrics { width, height, first_baseline: first_b.clamp(0.0, height), last_baseline: last_b.clamp(first_b.min(height), height), line_count: lines }
            };
            (m, epoch)
        };
        if let Some((h, te)) = cache_key
            && let Ok(mut cache) = self.measure_cache.lock()
            && self.font_epoch() == epoch
        {
            let entry_bytes = 96 + text.len() + family_key.len();
            cache.insert(h, MeasureCacheEntry { text: text.to_owned(), family: family_key.to_owned(), meta, metrics }, entry_bytes);
            crate::text_cache::l1_measure_put(self.engine_id, epoch, te, h, metrics);
        }
        metrics
    }

    pub(crate) fn caret_rect_styled(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>, byte_offset: usize) -> CaretRect {
        if style.font_size == 0.0 { return CaretRect::default(); }
        if !self.has_system_fonts() { return HeuristicTextMeasurer.caret_rect(text, style, max_width, byte_offset); }
        let fs = sanitize_font_size(style.font_size);
        let lh = style.line_height_points().unwrap_or_else(|| line_height_for(fs));
        if text.is_empty() { return CaretRect { x: 0.0, y: 0.0, width: 1.0, height: lh }; }
        let target = clamp_grapheme_boundary(text, byte_offset);
        let (wrap_w, wrap, _) = styled_wrap(style, max_width);
        let mut font_system = self.lock_font_system();
        if font_system.ensure_fonts_for_text(text, style.font_family) {
            self.sync_loaded_font_count(&font_system);
        }
        let buffer = shape_styled_buffer(&mut font_system, text, style, fs, lh, wrap_w, wrap);

        let (mut first_rect, mut pending_end, mut visual_line) = (None, None, 0u32);
        for run in buffer.layout_runs() {
            if style.max_lines > 0 && visual_line >= style.max_lines { break; }
            visual_line = visual_line.saturating_add(1);
            let line_base = paragraph_start_byte(text, run.line_i);
            let run_h = run.line_height.max(lh);
            let (run_start, run_end) = run_byte_span(text, line_base, &run);
            let lead = CaretRect { x: run_edge_x(&run, true), y: run.line_top, width: 1.0, height: run_h };
            if first_rect.is_none() { first_rect = Some(lead); }
            if run.glyphs.is_empty() {
                if target == line_base { return lead; }
                if target > line_base { pending_end = Some(lead); }
                continue;
            }
            if target >= run_start && target < run_end {
                let start_span = cluster_span_for(run.glyphs, |g| {
                    let s = line_base.saturating_add(g.start);
                    let e = line_base.saturating_add(g.end);
                    target >= s && target < e
                });
                let end_span = cluster_span_for(run.glyphs, |g| {
                    line_base.saturating_add(g.end) == target
                });
                if let (
                    Some((ex0, ex1, _, _, end_rtl)),
                    Some((sx0, sx1, sgs, sge, start_rtl)),
                ) = (end_span, start_span)
                {
                    // Align LTR/RTL run-boundary precedence with `ShapedLineLayout::caret_x_at`:
                    // when leaving a paragraph-direction cluster into an opposite-direction run,
                    // anchor at the trailing edge of the preceding cluster.
                    if target == line_base.saturating_add(sgs)
                        && end_rtl == run.rtl
                        && start_rtl != run.rtl
                    {
                        let trailing = if end_rtl { ex0 } else { ex1 };
                        return CaretRect {
                            x: trailing.max(0.0),
                            y: run.line_top,
                            width: 1.0,
                            height: run_h,
                        };
                    }
                    let x = caret_x_in_span(
                        text,
                        line_base.saturating_add(sgs),
                        line_base.saturating_add(sge),
                        sx0,
                        (sx1 - sx0).max(0.0),
                        start_rtl,
                        target,
                    );
                    return CaretRect { x: x.max(0.0), y: run.line_top, width: 1.0, height: run_h };
                }
                if let Some((sx0, sx1, sgs, sge, start_rtl)) = start_span {
                    let x = caret_x_in_span(
                        text,
                        line_base.saturating_add(sgs),
                        line_base.saturating_add(sge),
                        sx0,
                        (sx1 - sx0).max(0.0),
                        start_rtl,
                        target,
                    );
                    return CaretRect { x: x.max(0.0), y: run.line_top, width: 1.0, height: run_h };
                }
                if let Some((ex0, ex1, _, _, end_rtl)) = end_span {
                    let trailing = if end_rtl { ex0 } else { ex1 };
                    return CaretRect {
                        x: trailing.max(0.0),
                        y: run.line_top,
                        width: 1.0,
                        height: run_h,
                    };
                }
            }
            if target >= run_end {
                pending_end = Some(CaretRect { x: run_edge_x(&run, false), y: run.line_top, width: 1.0, height: run_h });
            }
        }
        pending_end.or(first_rect).unwrap_or(CaretRect { x: 0.0, y: 0.0, width: 1.0, height: lh })
    }

    pub(crate) fn hit_test_offset_styled(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>, local_x: f32, local_y: f32) -> TextHitPosition {
        if text.is_empty() || style.font_size == 0.0 || !local_x.is_finite() || !local_y.is_finite() {
            return TextHitPosition::default();
        }
        if !self.has_system_fonts() { return HeuristicTextMeasurer.hit_test_offset(text, style, max_width, local_x, local_y); }
        let fs = sanitize_font_size(style.font_size);
        let lh = style.line_height_points().unwrap_or_else(|| line_height_for(fs));
        let (wrap_w, wrap, _) = styled_wrap(style, max_width);
        let mut font_system = self.lock_font_system();
        if font_system.ensure_fonts_for_text(text, style.font_family) {
            self.sync_loaded_font_count(&font_system);
        }
        let buffer = shape_styled_buffer(&mut font_system, text, style, fs, lh, wrap_w, wrap);

        let (mut chosen, mut visual_line) = (None, 0u32);
        for run in buffer.layout_runs() {
            if style.max_lines > 0 && visual_line >= style.max_lines { break; }
            visual_line = visual_line.saturating_add(1);
            let bottom = run.line_top + run.line_height;
            chosen = Some((paragraph_start_byte(text, run.line_i), run));
            if local_y < bottom { break; }
        }
        let Some((line_base, run)) = chosen else { return TextHitPosition::default(); };
        if run.glyphs.is_empty() {
            return TextHitPosition { byte_offset: clamp_grapheme_boundary(text, line_base), trailing: false };
        }
        let has_pos = run.glyphs.iter().any(|g| g.w > 0.0);
        let mut candidates = run.glyphs.iter().filter(|g| !has_pos || g.w > 0.0);
        let first = candidates.next().unwrap_or(&run.glyphs[0]);
        let (mut leftmost, mut rightmost) = (first, first);
        for g in candidates {
            if g.x < leftmost.x { leftmost = g; }
            if g.x + g.w.max(0.0) > rightmost.x + rightmost.w.max(0.0) { rightmost = g; }
        }
        if local_x <= leftmost.x {
            let rtl = leftmost.level.is_rtl();
            let raw = line_base.saturating_add(if rtl { leftmost.end } else { leftmost.start });
            return TextHitPosition { byte_offset: clamp_grapheme_boundary(text, raw), trailing: rtl };
        }
        if local_x >= rightmost.x + rightmost.w.max(0.0) {
            let rtl = rightmost.level.is_rtl();
            let raw = line_base.saturating_add(if rtl { rightmost.start } else { rightmost.end });
            return TextHitPosition { byte_offset: clamp_grapheme_boundary(text, raw), trailing: !rtl };
        }
        let (mut best, mut best_dist) = (leftmost, f32::INFINITY);
        for g in run.glyphs {
            if has_pos && g.w <= 0.0 { continue; }
            let (x0, x1) = (g.x, g.x + g.w.max(0.0));
            if local_x >= x0 && local_x <= x1 { best = g; break; }
            let dist = (local_x - (x0 + (x1 - x0) * 0.5)).abs();
            if dist < best_dist { best_dist = dist; best = g; }
        }
        let (x0, x1, gs, ge, rtl) = cluster_span_for(run.glyphs, |g| g.start == best.start && g.end == best.end)
            .unwrap_or((best.x, best.x + best.w.max(0.0), best.start, best.end, best.level.is_rtl()));
        hit_offset_in_span(text, line_base.saturating_add(gs), line_base.saturating_add(ge), x0, (x1 - x0).max(0.0), rtl, local_x)
    }
}

/// Slices `text` to at most `max_lines` explicit `\n`-separated lines so `cosmic-text` never
/// allocates `BufferLine`s or shapes hidden paragraphs past a `max_lines` clamp.
#[inline]
fn prefix_at_max_explicit_lines(text: &str, max_lines: u32) -> &str {
    if max_lines == 0 {
        return text;
    }
    let mut seen = 0u32;
    for (idx, b) in text.bytes().enumerate() {
        if b == b'\n' {
            seen += 1;
            if seen >= max_lines {
                let end = if idx > 0 && text.as_bytes()[idx - 1] == b'\r' {
                    idx - 1
                } else {
                    idx
                };
                return &text[..end];
            }
        }
    }
    text
}

/// Upper height bound for `cosmic-text` `Buffer::set_size` so `shape_until_scroll` stops shaping
/// hidden paragraphs past `max_lines` while guaranteeing `LayoutRunIter` still yields all
/// `max_lines` visible lines.
#[inline]
pub(crate) fn max_lines_shape_height(max_lines: u32, max_line_height: f32) -> Option<f32> {
    if max_lines == 0 || !max_line_height.is_finite() || max_line_height <= 0.0 {
        return None;
    }
    let h = (max_lines as f32) * max_line_height + 1.0;
    (h.is_finite() && h > 0.0).then_some(h)
}

/// Wrap width and mode of single-run `style` under `max_width`, and whether it is a min-content
/// probe (shaped at [`MIN_CONTENT_PROBE_WIDTH`] so the widest line is the longest unbreakable
/// segment, never clamped to the probe width).
fn styled_wrap(style: &TextStyle<&str>, max_width: Option<f32>) -> (Option<f32>, Wrap, bool) {
    let raw = max_width.filter(|_| style.wraps());
    if is_min_content_probe(raw) {
        return (Some(MIN_CONTENT_PROBE_WIDTH), min_content_wrap(style.word_break, style.overflow_wrap), true);
    }
    let wrap_w = sanitize_wrap_width(raw);
    (wrap_w, if wrap_w.is_some() { Wrap::WordOrGlyph } else { Wrap::None }, false)
}

fn shape_styled_buffer(font_system: &mut FontSystem, text: &str, style: &TextStyle<&str>, fs: f32, lh: f32, wrap_w: Option<f32>, wrap: Wrap) -> Buffer {
    let mut buffer = Buffer::new_empty(Metrics::new(fs, lh));
    buffer.set_wrap(wrap);
    buffer.set_size(wrap_w, max_lines_shape_height(style.max_lines, lh));
    let transformed = style.text_transform.apply_cow(text);
    let visible_text = prefix_at_max_explicit_lines(transformed.as_ref(), style.max_lines);
    let font_style = match style.font_style { FontStyle::Normal => Style::Normal, FontStyle::Italic => Style::Italic, FontStyle::Oblique => Style::Oblique };
    {
        let family = crate::text_paragraph::resolve_css_font_family(font_system.db(), style.font_family);
        let mut attrs = Attrs::new().family(family).weight(Weight(sanitize_font_weight(style.font_weight))).style(font_style);
        if style.letter_spacing.is_finite() && style.letter_spacing != 0.0 && fs > 0.0 {
            attrs = attrs.letter_spacing(style.letter_spacing / fs);
        }
        buffer.set_text(visible_text, &attrs, Shaping::Advanced, None);
    }
    buffer.shape_until_scroll(font_system, false);
    buffer
}

type ClusterSpan = (f32, f32, usize, usize, bool);

/// Aggregates `(min_x, max_x, min_start, max_end, rtl)` across matching glyphs, preferring
/// positive-width glyphs so zero-width combining marks never collapse a cluster or ligature span.
#[inline]
fn cluster_span_for(
    glyphs: &[cosmic_text::LayoutGlyph],
    mut pred: impl FnMut(&cosmic_text::LayoutGlyph) -> bool,
) -> Option<ClusterSpan> {
    let (mut pos, mut any): (Option<ClusterSpan>, Option<ClusterSpan>) = (None, None);
    for g in glyphs {
        if !pred(g) { continue; }
        let (x0, x1, rtl) = (g.x, g.x + g.w.max(0.0), g.level.is_rtl());
        let acc = if g.w > 0.0 { &mut pos } else { &mut any };
        *acc = Some(match *acc {
            Some((ax0, ax1, as0, ae0, artl)) => (ax0.min(x0), ax1.max(x1), as0.min(g.start), ae0.max(g.end), artl),
            None => (x0, x1, g.start, g.end, rtl),
        });
    }
    pos.or(any)
}

#[inline]
fn caret_x_in_span(text: &str, raw_s: usize, raw_e: usize, x0: f32, w: f32, rtl: bool, target: usize) -> f32 {
    let gs = clamp_char_boundary(text, raw_s);
    let ge = clamp_char_boundary(text, raw_e).max(gs);
    let (mut total, mut slot) = (0usize, 0usize);
    for (off, _) in text[gs..ge].grapheme_indices(true) {
        if gs + off < target { slot += 1; }
        total += 1;
    }
    let frac = if total > 1 { (slot as f32) / (total as f32) } else { 0.0 };
    if rtl { x0 + w * (1.0 - frac) } else { x0 + w * frac }
}

#[inline]
fn hit_offset_in_span(text: &str, raw_s: usize, raw_e: usize, x0: f32, w: f32, rtl: bool, local_x: f32) -> TextHitPosition {
    let gs = clamp_char_boundary(text, raw_s);
    let ge = clamp_char_boundary(text, raw_e).max(gs);
    let count = text[gs..ge].graphemes(true).count();
    if count > 1 && w > 0.0 {
        let rel = ((local_x - x0) / w).clamp(0.0, 1.0);
        let frac = if rtl { 1.0 - rel } else { rel };
        let idx = ((frac * count as f32).floor() as usize).min(count - 1);
        let sub_right = (frac * count as f32) - (idx as f32) >= 0.5;
        if let Some((off, gr)) = text[gs..ge].grapheme_indices(true).nth(idx) {
            let byte_offset = clamp_grapheme_boundary(text, gs + off + if sub_right { gr.len() } else { 0 });
            return TextHitPosition { byte_offset, trailing: sub_right };
        }
    }
    let right_half = local_x >= x0 + w * 0.5;
    let trailing = right_half != rtl;
    let byte_offset = clamp_grapheme_boundary(text, if trailing { ge } else { gs });
    TextHitPosition { byte_offset, trailing }
}

#[inline]
fn run_byte_span(text: &str, line_base: usize, run: &cosmic_text::LayoutRun<'_>) -> (usize, usize) {
    if run.glyphs.is_empty() {
        let base = clamp_char_boundary(text, line_base);
        return (base, base);
    }
    let (mut min_s, mut max_e) = (usize::MAX, 0usize);
    for g in run.glyphs { min_s = min_s.min(g.start); max_e = max_e.max(g.end); }
    let s = clamp_char_boundary(text, line_base.saturating_add(min_s));
    let e = clamp_char_boundary(text, line_base.saturating_add(max_e)).max(s);
    (s, e)
}

#[inline]
fn run_edge_x(run: &cosmic_text::LayoutRun<'_>, leading: bool) -> f32 {
    let Some(edge) = (if leading {
        run.glyphs.iter().map(|g| g.start).min()
    } else {
        run.glyphs.iter().map(|g| g.end).max()
    }) else { return 0.0; };
    let Some((x0, x1, _, _, rtl)) = cluster_span_for(run.glyphs, |g| if leading { g.start == edge } else { g.end == edge }) else {
        return 0.0;
    };
    (if rtl == leading { x1 } else { x0 }).max(0.0)
}

#[cfg(test)]
mod max_lines_shaping_tests {
    use super::*;
    use nativeview_layout::TextMeasurer;

    #[test]
    fn prefix_at_max_explicit_lines_handles_bounds_and_crlf() {
        assert_eq!(prefix_at_max_explicit_lines("a\nb\nc", 0), "a\nb\nc");
        assert_eq!(prefix_at_max_explicit_lines("a\nb\nc", 1), "a");
        assert_eq!(prefix_at_max_explicit_lines("a\nb\nc", 2), "a\nb");
        assert_eq!(prefix_at_max_explicit_lines("a\nb\nc", 3), "a\nb\nc");
        assert_eq!(prefix_at_max_explicit_lines("a\nb\nc", 10), "a\nb\nc");
        assert_eq!(prefix_at_max_explicit_lines("a\r\nb\r\nc", 2), "a\r\nb");
        assert_eq!(prefix_at_max_explicit_lines("\n\n\n", 2), "\n");
    }

    #[test]
    fn max_lines_early_stop_matches_prefix_metrics_caret_and_hit_test() {
        let engine = CosmicTextEngine::shared();
        if !engine.has_system_fonts() {
            return;
        }
        let mut long_text = String::from("First visible line of message\nSecond visible line here");
        for i in 0..400 {
            long_text.push_str("\nHidden overflow paragraph line number ");
            long_text.push_str(&i.to_string());
        }
        let short_prefix = "First visible line of message\nSecond visible line here";
        let style = TextStyle {
            font_size: 16.0,
            max_lines: 2,
            ..TextStyle::default()
        };
        let long_metrics = engine.measure_metrics(&long_text, &style, Some(300.0));
        let short_metrics = engine.measure_metrics(short_prefix, &style, Some(300.0));
        assert_eq!(long_metrics, short_metrics);
        assert_eq!(long_metrics.line_count, 2);

        // Caret on visible line 1 and clamped tail past max_lines match identically.
        assert_eq!(
            engine.caret_rect(&long_text, &style, Some(300.0), 5),
            engine.caret_rect(short_prefix, &style, Some(300.0), 5),
        );
        assert_eq!(
            engine.caret_rect(&long_text, &style, Some(300.0), long_text.len()),
            engine.caret_rect(short_prefix, &style, Some(300.0), short_prefix.len()),
        );
        assert_eq!(
            engine.hit_test_offset(&long_text, &style, Some(300.0), 20.0, 8.0),
            engine.hit_test_offset(short_prefix, &style, Some(300.0), 20.0, 8.0),
        );
    }

    #[test]
    fn caret_rect_styled_matches_shaped_line_layout_at_bidi_run_boundary() {
        let engine = CosmicTextEngine::shared();
        if !engine.has_system_fonts() {
            return;
        }
        let text = "abc שלום";
        let style = TextStyle {
            font_size: 16.0,
            ..TextStyle::default()
        };
        let shaped = engine.shape_single_line(text, 16.0, 400);
        let expected_x = shaped.caret_x_at(text, 4);
        let caret = engine.caret_rect(text, &style, None, 4);
        assert!(
            (caret.x - expected_x).abs() <= 1.0,
            "BiDi boundary caret_rect(byte 4) x={} must match ShapedLineLayout::caret_x_at x={}",
            caret.x,
            expected_x
        );
    }
}
