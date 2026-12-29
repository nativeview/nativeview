//! Custom font loading ([`CosmicTextEngine::load_font_bytes`] / [`CosmicFontSource`]) and exact
//! HarfBuzz baseline / caret / hit-test queries for [`nativeview_layout::TextMeasurer`].

use std::sync::atomic::Ordering;
use std::sync::Arc;

use cosmic_text::fontdb::{Family as DbFamily, Query as DbQuery, Style as DbStyle, Weight as DbWeight};
use cosmic_text::{Buffer, Family, Metrics, Shaping, Style, Wrap};
use nativeview_layout::{
    clamp_char_boundary, fallback_line_metrics, HeuristicTextMeasurer, StyledRange, TextMeasurer,
    TextMetrics, TextStyle,
};
use nativeview_resources::{AssetBytes, AssetError, FontFaceData, FontQuery, FontSource, FontSourceChain};
use nativeview_tables::tables::FontStyle;

use crate::cache::{
    canonical_f32, hash_measure_key, is_min_content_probe, l1_measure_get, l1_measure_put,
    line_height_for, min_content_wrap, sanitize_font_size, sanitize_font_weight,
    sanitize_wrap_width, wrap_key, MeasureCacheEntry, MeasureKeyMeta, MIN_CONTENT_PROBE_WIDTH,
};
use crate::fallback::FontSystemSlot;
use crate::CosmicTextEngine;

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
    pub fn new(engine: Arc<CosmicTextEngine>) -> Self {
        Self { engine }
    }

    /// Creates a [`CosmicFontSource`] backed by [`CosmicTextEngine::shared`].
    #[inline]
    pub fn shared() -> Self {
        Self::new(CosmicTextEngine::shared())
    }
}

impl FontSource for CosmicFontSource {
    fn name(&self) -> &'static str {
        Self::SOURCE_NAME
    }

    fn load_font(&self, query: &FontQuery<'_>) -> Option<Result<FontFaceData, AssetError>> {
        let family = query.family.trim();
        if family.is_empty() {
            return None;
        }
        let mut fs = self.engine.lock_font_system();
        if fs.ensure_fonts_for_text("", family) {
            self.engine.sync_loaded_font_count(&fs);
        }
        let resolved = fs.resolve_css_family(family);
        let db_family = crate::family::cosmic_to_db_family(resolved);
        let db = fs.db();
        let id = db.query(&DbQuery {
            families: &[db_family],
            weight: DbWeight(sanitize_font_weight(query.weight)),
            style: if query.italic {
                DbStyle::Italic
            } else {
                DbStyle::Normal
            },
            stretch: cosmic_text::fontdb::Stretch::Normal,
        })?;
        let info = db.face(id)?;
        let (weight, italic) = (
            info.weight.0,
            matches!(info.style, DbStyle::Italic | DbStyle::Oblique),
        );
        db.with_face_data(id, |bytes, face_index| {
            Ok(FontFaceData {
                family: Arc::from(family),
                weight,
                italic,
                bytes: AssetBytes::Owned(bytes.to_vec()),
                face_index: nativeview_resources::FaceIndex(face_index),
            })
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
            let sans = DbQuery {
                families: &[DbFamily::SansSerif],
                ..DbQuery::default()
            };
            let fallback = if fs.db().query(&sans).is_none() {
                fs.db()
                    .faces()
                    .find_map(|f| f.families.first().map(|(n, _)| n.clone()))
            } else {
                None
            };
            if let Some(first) = fallback {
                fs.db_mut().set_sans_serif_family(first);
            }
            self.loaded_font_count.store(after, Ordering::Release);
            self.has_system_fonts.store(true, Ordering::Release);
            self.font_epoch.fetch_add(1, Ordering::AcqRel);
            drop(fs);
            self.clear_caches();
        }
        delta
    }

    /// Loads a resolved [`FontFaceData`] into this engine (moves `AssetBytes::Owned` with zero copy).
    #[inline]
    pub fn load_font_face(&self, face: FontFaceData) -> usize {
        self.load_font_bytes(face.bytes.into_vec())
    }

    /// Queries [`FontSourceChain::global`] for `query` and loads the resulting face into this engine.
    pub fn load_from_font_source(&self, query: &FontQuery<'_>) -> Result<usize, AssetError> {
        let face = FontSourceChain::global()
            .load_font(query)
            .ok_or(AssetError::NotFound)??;
        Ok(self.load_font_face(face))
    }

    /// Loads a font from `uri` via [`FontSourceChain::global`] (falling back to `AssetSourceChain`).
    pub fn load_font_uri(&self, uri: &str) -> Result<usize, AssetError> {
        let face = FontSourceChain::global()
            .load_uri(uri)
            .ok_or(AssetError::NotFound)??;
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

    pub(crate) fn measure_metrics_styled(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
    ) -> TextMetrics {
        self.measure_metrics_inner(text, style, max_width, true)
    }

    fn measure_metrics_inner(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        allow_cache: bool,
    ) -> TextMetrics {
        if text.is_empty() || style.font_size == 0.0 {
            return TextMetrics::default();
        }
        if !self.has_system_fonts() {
            return HeuristicTextMeasurer.measure_metrics(text, style, max_width);
        }
        let fs = sanitize_font_size(style.font_size);
        let lh = canonical_f32(
            style
                .line_height_points()
                .unwrap_or_else(|| line_height_for(fs)),
        );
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
            if let Some(m) = l1_measure_get(self.engine_id, fe, te, h) {
                return m;
            }
            if let Ok(mut cache) = self.measure_cache.lock()
                && let Some(entry) = cache.get_mut(&h)
                && entry.matches(text, family_key, meta)
            {
                l1_measure_put(self.engine_id, fe, te, h, entry.metrics);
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
            let buffer = shape_styled_buffer(
                &mut font_system,
                text,
                style,
                &[],
                Metrics::new(fs, lh),
                wrap_w,
                wrap,
            );
            let (mut max_w, mut total_h, mut first_b, mut last_b, mut lines) =
                (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0u32);
            for run in buffer.layout_runs() {
                if style.max_lines > 0 && lines >= style.max_lines {
                    break;
                }
                if run.line_w.is_finite() {
                    max_w = max_w.max(run.line_w);
                }
                let bottom = run.line_top + run.line_height;
                if bottom.is_finite() {
                    total_h = total_h.max(bottom);
                }
                let base = if run.line_y.is_finite() {
                    run.line_y
                } else {
                    run.line_top + fs * 0.80
                };
                if lines == 0 {
                    first_b = base;
                }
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
                TextMetrics {
                    width,
                    height,
                    first_baseline: first_b.clamp(0.0, height),
                    last_baseline: last_b.clamp(first_b.min(height), height),
                    line_count: lines,
                }
            };
            (m, epoch)
        };
        if let Some((h, te)) = cache_key
            && let Ok(mut cache) = self.measure_cache.lock()
            && self.font_epoch() == epoch
        {
            let entry_bytes = 96 + text.len() + family_key.len();
            cache.insert(
                h,
                MeasureCacheEntry {
                    text: text.to_owned(),
                    family: family_key.to_owned(),
                    meta,
                    metrics,
                },
                entry_bytes,
            );
            l1_measure_put(self.engine_id, epoch, te, h, metrics);
        }
        metrics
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

pub(crate) fn styled_wrap(
    style: &TextStyle<&str>,
    max_width: Option<f32>,
) -> (Option<f32>, Wrap, bool) {
    let raw = max_width.filter(|_| style.wraps());
    if is_min_content_probe(raw) {
        return (
            Some(MIN_CONTENT_PROBE_WIDTH),
            min_content_wrap(style.word_break, style.overflow_wrap),
            true,
        );
    }
    let wrap_w = sanitize_wrap_width(raw);
    (
        wrap_w,
        if wrap_w.is_some() {
            Wrap::WordOrGlyph
        } else {
            Wrap::None
        },
        false,
    )
}

pub(crate) fn shape_styled_buffer(
    font_system: &mut FontSystemSlot,
    text: &str,
    style: &TextStyle<&str>,
    ranges: &[StyledRange],
    metrics: Metrics,
    wrap_w: Option<f32>,
    wrap: Wrap,
) -> Buffer {
    let mut buffer = Buffer::new_empty(metrics);
    buffer.set_wrap(wrap);
    buffer.set_size(wrap_w, max_lines_shape_height(style.max_lines, metrics.line_height));
    let transformed = style.text_transform.apply_cow(text);
    let visible_text = prefix_at_max_explicit_lines(transformed.as_ref(), style.max_lines);
    let font_style = match style.font_style {
        FontStyle::Normal => Style::Normal,
        FontStyle::Italic => Style::Italic,
        FontStyle::Oblique => Style::Oblique,
    };
    {
        let family = font_system.resolve_css_family(style.font_family);
        let mut attrs = font_system.attrs(family, style.font_weight, font_style);
        let fs = metrics.font_size;
        if style.letter_spacing.is_finite() && style.letter_spacing != 0.0 && fs > 0.0 {
            attrs = attrs.letter_spacing(style.letter_spacing / fs);
        }
        if ranges.is_empty() {
            buffer.set_text(visible_text, &attrs, Shaping::Advanced, None);
        } else {
            let parts = styled_parts(visible_text, ranges);
            let rich = parts.iter().map(|&(part, range)| {
                let Some(range) = range else {
                    return (part, attrs.clone());
                };
                let family = if range.monospace { Family::Monospace } else { family };
                let weight = match range.font_weight {
                    0 => style.font_weight,
                    weight => weight,
                };
                let slant = if range.italic { Style::Italic } else { font_style };
                let mut own = font_system.attrs(family, weight, slant);
                own.letter_spacing_opt = attrs.letter_spacing_opt;
                (part, own)
            });
            buffer.set_rich_text(rich, &attrs, Shaping::Advanced, None);
        }
    }
    buffer.shape_until_scroll(&mut font_system.fs, false);
    buffer
}

/// Cuts `text` at the edges of `ranges`. Ranges that overlap an earlier one or reach past the text
/// are cut to what is left.
fn styled_parts<'t>(
    text: &'t str,
    ranges: &[StyledRange],
) -> Vec<(&'t str, Option<StyledRange>)> {
    let mut out = Vec::with_capacity(ranges.len() * 2 + 1);
    let mut at = 0;
    for range in ranges {
        let start = clamp_char_boundary(text, range.start).max(at);
        let end = clamp_char_boundary(text, range.end);
        if start >= end {
            continue;
        }
        if start > at {
            out.push((&text[at..start], None));
        }
        out.push((&text[start..end], Some(*range)));
        at = end;
    }
    if at < text.len() {
        out.push((&text[at..], None));
    }
    out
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
        let mut long_text =
            String::from("First visible line of message\nSecond visible line here");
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
