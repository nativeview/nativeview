//! Text shaping cache keys/entries, `TextAlign`, and CSS `font-weight` parsing.

use std::sync::Arc;

use cosmic_text::SwashContent;
use nve_abi::Xxh64Hasher;

/// Default logical font size used when an invalid (non-positive / non-finite) size is passed.
pub const DEFAULT_FONT_SIZE: f32 = 16.0;
/// Default CSS font weight (`normal` / `400`).
pub const DEFAULT_FONT_WEIGHT: u16 = 400;
/// Line-height ratio matching NVE's cross-platform layout conventions.
pub const LINE_HEIGHT_MULTIPLIER: f32 = 1.35;

/// Horizontal text alignment within a text node's layout box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl TextAlign {
    /// Parses a CSS `text-align` value (`left`, `start`, `center`, `right`, `end`).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("left") || s.eq_ignore_ascii_case("start") {
            Some(Self::Left)
        } else if s.eq_ignore_ascii_case("center") {
            Some(Self::Center)
        } else if s.eq_ignore_ascii_case("right") || s.eq_ignore_ascii_case("end") {
            Some(Self::Right)
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::Left => 0,
            Self::Center => 1,
            Self::Right => 2,
        }
    }
}

/// Parses a CSS `font-weight` value (`100..=900` or keywords `thin`, `light`, `normal`,
/// `medium`, `semibold`, `bold`, `extrabold`, `black`) into a clamped `100..=900` numeric weight.
pub fn parse_font_weight(raw: &str) -> Option<u16> {
    let trimmed = raw.trim();
    if let Ok(n) = trimmed.parse::<f32>()
        && n.is_finite()
    {
        return Some((n.round() as i32).clamp(100, 900) as u16);
    }
    if trimmed.eq_ignore_ascii_case("thin") || trimmed.eq_ignore_ascii_case("hairline") {
        Some(100)
    } else if trimmed.eq_ignore_ascii_case("extralight")
        || trimmed.eq_ignore_ascii_case("ultralight")
    {
        Some(200)
    } else if trimmed.eq_ignore_ascii_case("light") {
        Some(300)
    } else if trimmed.eq_ignore_ascii_case("normal") || trimmed.eq_ignore_ascii_case("regular") {
        Some(400)
    } else if trimmed.eq_ignore_ascii_case("medium") {
        Some(500)
    } else if trimmed.eq_ignore_ascii_case("semibold") || trimmed.eq_ignore_ascii_case("demibold") {
        Some(600)
    } else if trimmed.eq_ignore_ascii_case("bold") {
        Some(700)
    } else if trimmed.eq_ignore_ascii_case("extrabold") || trimmed.eq_ignore_ascii_case("ultrabold")
    {
        Some(800)
    } else if trimmed.eq_ignore_ascii_case("black") || trimmed.eq_ignore_ascii_case("heavy") {
        Some(900)
    } else {
        None
    }
}

#[inline]
pub(crate) fn sanitize_font_size(font_size: f32) -> f32 {
    if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        DEFAULT_FONT_SIZE
    }
}

#[inline]
pub(crate) fn sanitize_font_weight(weight: u16) -> u16 {
    if weight == 0 {
        DEFAULT_FONT_WEIGHT
    } else {
        weight.clamp(100, 900)
    }
}

#[inline]
pub(crate) fn line_height_for(font_size: f32) -> f32 {
    (font_size * LINE_HEIGHT_MULTIPLIER).max(font_size + 2.0)
}

#[inline]
pub(crate) fn sanitize_scale(scale_factor: f32) -> f32 {
    if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    }
}

#[inline]
pub(crate) fn hash_measure_key(
    text: &str,
    font_size_bits: u32,
    font_weight: u16,
    max_width_bits: u32,
) -> u64 {
    let mut h = Xxh64Hasher::new(0);
    h.update(text.as_bytes());
    h.update(&[0xFF]);
    h.update(&font_weight.to_le_bytes());
    h.update_u32(font_size_bits);
    h.update_u32(max_width_bits);
    h.digest()
}

#[inline]
pub(crate) fn hash_shaped_key(
    text: &str,
    font_size_bits: u32,
    font_weight: u16,
    text_align: TextAlign,
    wrap_width_bits: u32,
    align_width_bits: u32,
    scale_bits: u32,
) -> u64 {
    let mut h = Xxh64Hasher::new(0);
    h.update(text.as_bytes());
    h.update(&[0xFE, text_align.as_u8()]);
    h.update(&font_weight.to_le_bytes());
    for bits in [font_size_bits, wrap_width_bits, align_width_bits, scale_bits] {
        h.update_u32(bits);
    }
    h.digest()
}

#[derive(Debug, Clone)]
pub(crate) struct MeasureCacheEntry {
    pub(crate) text: String,
    pub(crate) font_size_bits: u32,
    pub(crate) font_weight: u16,
    pub(crate) max_width_bits: u32,
    pub(crate) size: (f32, f32),
}

impl MeasureCacheEntry {
    #[inline]
    pub(crate) fn matches(
        &self,
        text: &str,
        font_size_bits: u32,
        font_weight: u16,
        max_width_bits: u32,
    ) -> bool {
        self.font_size_bits == font_size_bits
            && self.font_weight == font_weight
            && self.max_width_bits == max_width_bits
            && self.text == text
    }
}

#[derive(Debug, Clone)]
pub(crate) struct CachedGlyphImage {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) content: SwashContent,
    pub(crate) data: Arc<[u8]>,
}

#[derive(Debug, Clone)]
pub(crate) struct PositionedGlyph {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) content: SwashContent,
    pub(crate) data: Arc<[u8]>,
}

#[derive(Debug)]
pub(crate) struct ShapedText {
    pub(crate) glyphs: Vec<PositionedGlyph>,
}

#[derive(Debug)]
pub(crate) struct ShapedCacheEntry {
    pub(crate) text: String,
    pub(crate) font_size_bits: u32,
    pub(crate) font_weight: u16,
    pub(crate) text_align: TextAlign,
    pub(crate) wrap_width_bits: u32,
    pub(crate) align_width_bits: u32,
    pub(crate) scale_bits: u32,
    pub(crate) shaped: Arc<ShapedText>,
}

impl ShapedCacheEntry {
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub(crate) fn matches(
        &self,
        text: &str,
        font_size_bits: u32,
        font_weight: u16,
        text_align: TextAlign,
        wrap_width_bits: u32,
        align_width_bits: u32,
        scale_bits: u32,
    ) -> bool {
        self.font_size_bits == font_size_bits
            && self.font_weight == font_weight
            && self.text_align == text_align
            && self.wrap_width_bits == wrap_width_bits
            && self.align_width_bits == align_width_bits
            && self.scale_bits == scale_bits
            && self.text == text
    }
}

/// Single HarfBuzz-shaped glyph in text-box-local logical coordinates for Skia `TextBlob` assembly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkiaShapedGlyph {
    pub font_id: cosmic_text::fontdb::ID,
    pub glyph_id: u16,
    pub font_size: f32,
    pub x: f32,
    pub y: f32,
}

/// Reusable scratch buffer of shaped logical glyphs emitted by [`crate::text::CosmicTextEngine::shape_for_skia_runs`].
#[derive(Debug, Default)]
pub struct SkiaShapedRuns {
    pub glyphs: Vec<SkiaShapedGlyph>,
    pub max_line_width: f32,
    pub total_height: f32,
}

impl SkiaShapedRuns {
    pub fn clear(&mut self) {
        self.glyphs.clear();
        self.max_line_width = 0.0;
        self.total_height = 0.0;
    }
}

impl crate::text::CosmicTextEngine {
    /// Invokes `f(bytes, face_index)` with the raw font file bytes backing `face_id`.
    pub fn with_face_bytes<R>(
        &self,
        face_id: cosmic_text::fontdb::ID,
        f: impl FnOnce(&[u8], u32) -> R,
    ) -> Option<R> {
        let font_system = self.lock_font_system();
        font_system.db().with_face_data(face_id, f)
    }

    /// Shapes `text` into text-box-local logical glyph positions `(0..w, 0..h)` matching the
    /// exact line-breaking, alignment, and HarfBuzz `x_offset`/`y_offset` math used by the
    /// software rasterizer. Returns `false` when zero system fonts are available.
    #[allow(clippy::too_many_arguments)]
    pub fn shape_for_skia_runs(
        &self,
        text: &str,
        font_size: f32,
        font_weight: u16,
        text_align: TextAlign,
        wrap_width: Option<f32>,
        align_width: f32,
        out: &mut SkiaShapedRuns,
    ) -> bool {
        out.clear();
        if text.is_empty() || !self.has_system_fonts() {
            return self.has_system_fonts();
        }
        let fs = sanitize_font_size(font_size);
        let weight = sanitize_font_weight(font_weight);
        let lh = line_height_for(fs);
        let aw_quantized = if text_align == TextAlign::Left {
            0.0f32
        } else {
            (align_width * 4.0).round() * 0.25
        };

        let mut font_system = self.lock_font_system();
        let mut buffer = cosmic_text::Buffer::new_empty(cosmic_text::Metrics::new(fs, lh));
        buffer.set_wrap(cosmic_text::Wrap::WordOrGlyph);
        buffer.set_size(wrap_width, None);
        let attrs = Self::attrs_for_weight(weight);
        buffer.set_text(text, &attrs, cosmic_text::Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut font_system, false);

        for run in buffer.layout_runs() {
            out.max_line_width = out.max_line_width.max(run.line_w);
            out.total_height = out.total_height.max(run.line_top + run.line_height);
            let align_x_logical = match text_align {
                TextAlign::Left => 0.0,
                TextAlign::Center => ((aw_quantized - run.line_w) * 0.5).max(0.0),
                TextAlign::Right => (aw_quantized - run.line_w).max(0.0),
            };
            for glyph in run.glyphs {
                // `cosmic-text` stores glyph offsets in em units with Y-up sign convention
                // (see `LayoutGlyph::physical` in `cosmic-text`).
                let gx = align_x_logical + glyph.x + glyph.font_size * glyph.x_offset;
                let gy = run.line_y + glyph.y - glyph.font_size * glyph.y_offset;
                out.glyphs.push(SkiaShapedGlyph {
                    font_id: glyph.font_id,
                    glyph_id: glyph.glyph_id,
                    font_size: glyph.font_size,
                    x: gx,
                    y: gy,
                });
            }
        }
        true
    }
}
