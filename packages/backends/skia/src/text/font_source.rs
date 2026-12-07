//! Custom font loading ([`CosmicTextEngine::load_font_bytes`] / [`CosmicFontSource`]) and exact
//! HarfBuzz baseline / caret / hit-test queries for [`nativeview_layout::TextMeasurer`].

use std::sync::atomic::Ordering;
use std::sync::Arc;

use cosmic_text::fontdb::{Family as DbFamily, Query as DbQuery, Style as DbStyle, Weight as DbWeight};
use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Style, Weight, Wrap};
use nativeview_layout::{
    CaretRect, HeuristicTextMeasurer, TextHitPosition, TextMeasurer, TextMetrics, TextStyle,
};
use nativeview_resources::{AssetBytes, AssetError, FontFaceData, FontQuery, FontSource, FontSourceChain};
use nativeview_tables::tables::FontStyle;

use crate::text::CosmicTextEngine;
use crate::text_cache::{line_height_for, sanitize_font_size, sanitize_font_weight, sanitize_wrap_width};

/// [`FontSource`] adapter exposing faces already loaded in a [`CosmicTextEngine`]'s `fontdb`.
#[derive(Debug, Clone)]
pub struct CosmicFontSource {
    engine: Arc<CosmicTextEngine>,
}

impl CosmicFontSource {
    pub const SOURCE_NAME: &'static str = "cosmic-text";

    #[inline]
    pub fn new(engine: Arc<CosmicTextEngine>) -> Self {
        Self { engine }
    }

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
        let fs = self.engine.lock_font_system();
        let db = fs.db();
        let id = db.query(&DbQuery {
            families: &[DbFamily::Name(family)],
            weight: DbWeight(sanitize_font_weight(query.weight)),
            style: if query.italic { DbStyle::Italic } else { DbStyle::Normal },
            stretch: cosmic_text::fontdb::Stretch::Normal,
        })?;
        db.with_face_data(id, |bytes, face_index| {
            Ok(FontFaceData {
                family: Arc::from(family),
                weight: query.weight,
                italic: query.italic,
                bytes: AssetBytes::Owned(bytes.to_vec()),
                face_index,
            })
        })
    }
}

impl CosmicTextEngine {
    /// Loads raw TrueType/OpenType/TTC font bytes into this engine's `fontdb`, invalidating cached
    /// text measurements when at least one face is added. Returns the number of added faces.
    pub fn load_font_bytes(&self, bytes: impl Into<Vec<u8>>) -> usize {
        let added = {
            let mut fs = self.lock_font_system();
            let before = fs.db().len();
            fs.db_mut().load_font_data(bytes.into());
            let after = fs.db().len();
            let delta = after.saturating_sub(before);
            if delta > 0 {
                // Ensure default sans-serif queries resolve when bootstrapping an empty DB.
                let has_sans = fs
                    .db()
                    .query(&DbQuery {
                        families: &[DbFamily::SansSerif],
                        ..DbQuery::default()
                    })
                    .is_some();
                if !has_sans {
                    let first_family = fs
                        .db()
                        .faces()
                        .find_map(|f| f.families.first().map(|(n, _)| n.clone()));
                    if let Some(first_family) = first_family {
                        fs.db_mut().set_sans_serif_family(first_family);
                    }
                }
                self.loaded_font_count.store(after, Ordering::Release);
                self.has_system_fonts.store(true, Ordering::Release);
            }
            delta
        };
        if added > 0 {
            self.clear_caches();
        }
        added
    }

    /// Loads a resolved [`FontFaceData`] into this engine. Returns the number of added faces.
    #[inline]
    pub fn load_font_face(&self, face: &FontFaceData) -> usize {
        self.load_font_bytes(face.bytes.as_ref().to_vec())
    }

    /// Queries [`FontSourceChain::global`] for `query` and loads the resulting face into this engine.
    pub fn load_from_font_source(&self, query: &FontQuery<'_>) -> Result<usize, AssetError> {
        let face = FontSourceChain::global()
            .load_font(query)
            .ok_or(AssetError::NotFound)??;
        Ok(self.load_font_face(&face))
    }

    /// Loads a font from `uri` via [`FontSourceChain::global`] (falling back to `AssetSourceChain`).
    pub fn load_font_uri(&self, uri: &str) -> Result<usize, AssetError> {
        let face = FontSourceChain::global()
            .load_uri(uri)
            .ok_or(AssetError::NotFound)??;
        Ok(self.load_font_face(&face))
    }

    pub(crate) fn measure_metrics_styled(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
    ) -> TextMetrics {
        if text.is_empty() || style.font_size == 0.0 {
            return TextMetrics::default();
        }
        if !self.has_system_fonts() {
            return HeuristicTextMeasurer.measure_metrics(text, style, max_width);
        }
        let fs = sanitize_font_size(style.font_size);
        let lh = style.line_height_points().unwrap_or_else(|| line_height_for(fs));
        let wrap_w = sanitize_wrap_width(max_width.filter(|_| style.wraps()));
        let mut font_system = self.lock_font_system();
        let buffer = shape_styled_buffer(&mut font_system, text, style, fs, lh, wrap_w);

        let mut max_line_w = 0.0f32;
        let mut total_h = 0.0f32;
        let mut first_baseline = 0.0f32;
        let mut last_baseline = 0.0f32;
        let mut line_count = 0u32;
        for run in buffer.layout_runs() {
            if style.max_lines > 0 && line_count >= style.max_lines {
                break;
            }
            if run.line_w.is_finite() {
                max_line_w = max_line_w.max(run.line_w);
            }
            let bottom = run.line_top + run.line_height;
            if bottom.is_finite() {
                total_h = total_h.max(bottom);
            }
            let baseline = if run.line_y.is_finite() {
                run.line_y
            } else {
                run.line_top + fs * 0.80
            };
            if line_count == 0 {
                first_baseline = baseline;
            }
            last_baseline = baseline;
            line_count = line_count.saturating_add(1);
        }
        if line_count == 0 {
            return HeuristicTextMeasurer.measure_metrics(text, style, max_width);
        }
        let ceiled_w = (max_line_w + 1.0).ceil().max(1.0);
        let width = wrap_w.map_or(ceiled_w, |mw| ceiled_w.min(mw));
        let height = total_h.max(lh).ceil();
        TextMetrics {
            width,
            height,
            first_baseline: first_baseline.clamp(0.0, height),
            last_baseline: last_baseline.clamp(first_baseline.min(height), height),
            line_count,
        }
    }

    pub(crate) fn caret_rect_styled(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        byte_offset: usize,
    ) -> CaretRect {
        if !self.has_system_fonts() {
            return HeuristicTextMeasurer.caret_rect(text, style, max_width, byte_offset);
        }
        let fs = sanitize_font_size(style.font_size);
        let lh = style.line_height_points().unwrap_or_else(|| line_height_for(fs));
        if text.is_empty() {
            return CaretRect { x: 0.0, y: 0.0, width: 1.0, height: lh };
        }
        let target = clamp_utf8(text, byte_offset);
        let wrap_w = sanitize_wrap_width(max_width.filter(|_| style.wraps()));
        let mut font_system = self.lock_font_system();
        let buffer = shape_styled_buffer(&mut font_system, text, style, fs, lh, wrap_w);

        let mut last_rect = CaretRect { x: 0.0, y: 0.0, width: 1.0, height: lh };
        for run in buffer.layout_runs() {
            let line_base = line_start_byte(text, run.line_i);
            let line_end = (line_base + run.text.len()).min(text.len());
            last_rect = CaretRect {
                x: run.line_w.max(0.0),
                y: run.line_top,
                width: 1.0,
                height: run.line_height.max(lh),
            };
            if target < line_base || target > line_end {
                continue;
            }
            for glyph in run.glyphs {
                let g_start = line_base + glyph.start;
                let g_end = line_base + glyph.end;
                if target >= g_start && target < g_end {
                    let x = if glyph.level.is_rtl() {
                        glyph.x + glyph.w.max(0.0)
                    } else {
                        glyph.x
                    };
                    return CaretRect {
                        x: x.max(0.0),
                        y: run.line_top,
                        width: 1.0,
                        height: run.line_height.max(lh),
                    };
                }
            }
            if target == line_end {
                return last_rect;
            }
        }
        last_rect
    }

    pub(crate) fn hit_test_offset_styled(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        local_x: f32,
        local_y: f32,
    ) -> TextHitPosition {
        if text.is_empty() || !local_x.is_finite() || !local_y.is_finite() {
            return TextHitPosition::default();
        }
        if !self.has_system_fonts() {
            return HeuristicTextMeasurer.hit_test_offset(text, style, max_width, local_x, local_y);
        }
        let fs = sanitize_font_size(style.font_size);
        let lh = style.line_height_points().unwrap_or_else(|| line_height_for(fs));
        let wrap_w = sanitize_wrap_width(max_width.filter(|_| style.wraps()));
        let mut font_system = self.lock_font_system();
        let buffer = shape_styled_buffer(&mut font_system, text, style, fs, lh, wrap_w);

        let mut chosen: Option<(usize, cosmic_text::LayoutRun<'_>)> = None;
        for run in buffer.layout_runs() {
            let line_base = line_start_byte(text, run.line_i);
            if local_y < run.line_top + run.line_height {
                chosen = Some((line_base, run));
                break;
            }
            chosen = Some((line_base, run));
        }
        let Some((line_base, run)) = chosen else {
            return TextHitPosition::default();
        };
        for glyph in run.glyphs {
            let x0 = glyph.x;
            let x1 = glyph.x + glyph.w.max(0.0);
            if local_x < x1 {
                let right_half = local_x >= x0 + (x1 - x0) * 0.5;
                let g_start = clamp_utf8(text, line_base + glyph.start);
                let g_end = clamp_utf8(text, line_base + glyph.end);
                let byte_offset = if right_half != glyph.level.is_rtl() { g_end } else { g_start };
                return TextHitPosition { byte_offset, trailing: right_half };
            }
        }
        TextHitPosition {
            byte_offset: clamp_utf8(text, line_base + run.text.len()),
            trailing: true,
        }
    }
}

fn shape_styled_buffer(
    font_system: &mut FontSystem,
    text: &str,
    style: &TextStyle<&str>,
    fs: f32,
    lh: f32,
    wrap_w: Option<f32>,
) -> Buffer {
    let mut buffer = Buffer::new_empty(Metrics::new(fs, lh));
    buffer.set_wrap(if wrap_w.is_some() { Wrap::WordOrGlyph } else { Wrap::None });
    buffer.set_size(wrap_w, None);
    let primary = style
        .font_family
        .split(',')
        .next()
        .map(|s| s.trim().trim_matches(|c| c == '"' || c == '\''))
        .unwrap_or("");
    let family = if primary.is_empty() || primary.eq_ignore_ascii_case("sans-serif") {
        Family::SansSerif
    } else if primary.eq_ignore_ascii_case("monospace") {
        Family::Monospace
    } else if primary.eq_ignore_ascii_case("serif") {
        Family::Serif
    } else {
        Family::Name(primary)
    };
    let font_style = match style.font_style {
        FontStyle::Normal => Style::Normal,
        FontStyle::Italic => Style::Italic,
        FontStyle::Oblique => Style::Oblique,
    };
    let attrs = Attrs::new()
        .family(family)
        .weight(Weight(sanitize_font_weight(style.font_weight)))
        .style(font_style);
    buffer.set_text(text, &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(font_system, false);
    buffer
}

#[inline]
fn line_start_byte(text: &str, line_i: usize) -> usize {
    if line_i == 0 {
        return 0;
    }
    let mut seen = 0usize;
    for (idx, b) in text.bytes().enumerate() {
        if b == b'\n' {
            seen += 1;
            if seen == line_i {
                return idx + 1;
            }
        }
    }
    text.len()
}

#[inline]
fn clamp_utf8(text: &str, offset: usize) -> usize {
    let mut i = offset.min(text.len());
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}
