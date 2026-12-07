//! Dynamic R8/SDF texture atlas ([`GlyphAtlas`]) with on-demand shelf packing and dirty tracking.

use std::collections::HashMap;

use crate::font::{BuiltinSdfFont, GlyphRasterizer, RasterizedGlyph};

/// Atlas UV rectangle and design-space metrics for one cached glyph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphMetrics {
    /// Top-left normalized texture UV coordinate `[u0, v0]`.
    pub uv_min: [f32; 2],
    /// Bottom-right normalized texture UV coordinate `[u1, v1]`.
    pub uv_max: [f32; 2],
    /// Glyph bitmap dimensions in design units (normalized to `native_line_height`).
    pub size: [f32; 2],
    /// Top-left offset from pen origin in design units.
    pub bearing: [f32; 2],
    /// Horizontal pen advance in design units.
    pub advance: f32,
    /// `true` when the atlas region stores an R8 signed distance field, `false` for alpha coverage.
    pub is_sdf: bool,
    /// SDF distance spread in texels (ignored when `is_sdf == false`).
    pub sdf_spread: f32,
}

/// CPU-backed dynamic R8/SDF glyph texture atlas with deterministic shelf packing.
///
/// Packs each requested `char` lazily once via its [`GlyphRasterizer`] (defaulting to
/// [`BuiltinSdfFont`]) and increments [`Self::generation`] only when pixels change so GPU renderers
/// avoid redundant texture uploads.
#[derive(Clone, Debug)]
pub struct GlyphAtlas {
    width: u32,
    height: u32,
    max_dim: u32,
    pixels: Vec<u8>,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    native_line_height: f32,
    glyphs: HashMap<char, GlyphMetrics>,
    generation: u64,
}

impl Default for GlyphAtlas {
    fn default() -> Self {
        Self::new(512, 512)
    }
}

impl GlyphAtlas {
    /// Creates an empty R8 atlas of `width × height` pixels (minimum 64×64, grows up to 2048×2048).
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        let w = width.max(64);
        let h = height.max(64);
        Self {
            width: w,
            height: h,
            max_dim: 2048,
            pixels: vec![0u8; (w as usize) * (h as usize)],
            cursor_x: 1,
            cursor_y: 1,
            row_height: 0,
            native_line_height: BuiltinSdfFont.native_line_height(),
            glyphs: HashMap::new(),
            generation: 1,
        }
    }

    /// Current atlas texture width in pixels.
    #[inline]
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Current atlas texture height in pixels.
    #[inline]
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Row-major single-channel R8 pixel buffer (`width * height` bytes).
    #[inline]
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Monotonic generation incremented whenever atlas pixels or dimensions change.
    #[inline]
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Number of unique characters currently packed in the atlas.
    #[inline]
    #[must_use]
    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }

    /// Nominal line height in the active rasterizer's native design units.
    #[inline]
    #[must_use]
    pub fn native_line_height(&self) -> f32 {
        self.native_line_height
    }

    /// Looks up a previously packed glyph without mutating the atlas.
    #[inline]
    #[must_use]
    pub fn get(&self, ch: char) -> Option<GlyphMetrics> {
        self.glyphs.get(&ch).copied()
    }

    /// Ensures `ch` is packed into the atlas using [`BuiltinSdfFont`].
    pub fn ensure_builtin(&mut self, ch: char) -> GlyphMetrics {
        self.ensure_with(ch, &BuiltinSdfFont)
    }

    /// Ensures `ch` is packed into the atlas using a custom [`GlyphRasterizer`].
    pub fn ensure_with(&mut self, ch: char, rasterizer: &dyn GlyphRasterizer) -> GlyphMetrics {
        if let Some(&m) = self.glyphs.get(&ch) {
            return m;
        }
        self.native_line_height = rasterizer.native_line_height().max(1.0);
        let g = rasterizer.rasterize(ch);
        let metrics = self.pack_glyph(g);
        self.glyphs.insert(ch, metrics);
        metrics
    }

    /// Pre-warms every character in `text` using [`BuiltinSdfFont`] and returns `(width_px, height_px)`.
    pub fn measure_text_builtin(&mut self, text: &str, font_size_px: f32) -> [f32; 2] {
        self.measure_text_with(text, font_size_px, &BuiltinSdfFont)
    }

    /// Measures `text` at `font_size_px`, packing missing glyphs via `rasterizer`.
    pub fn measure_text_with(
        &mut self,
        text: &str,
        font_size_px: f32,
        rasterizer: &dyn GlyphRasterizer,
    ) -> [f32; 2] {
        let scale = font_size_px / rasterizer.native_line_height().max(1.0);
        let mut width = 0.0f32;
        for ch in text.chars() {
            let m = self.ensure_with(ch, rasterizer);
            width += m.advance * scale;
        }
        [width, font_size_px]
    }

    fn pack_glyph(&mut self, g: RasterizedGlyph) -> GlyphMetrics {
        if g.width == 0 || g.height == 0 || g.pixels.is_empty() {
            return GlyphMetrics {
                uv_min: [0.0, 0.0],
                uv_max: [0.0, 0.0],
                size: [0.0, 0.0],
                bearing: [g.bearing_x, g.bearing_y],
                advance: g.advance,
                is_sdf: g.is_sdf,
                sdf_spread: g.sdf_spread,
            };
        }

        let pad = 1u32;
        if self.cursor_x + g.width + pad > self.width {
            self.cursor_x = 1;
            self.cursor_y = self.cursor_y.saturating_add(self.row_height + pad);
            self.row_height = 0;
        }
        if self.cursor_y + g.height + pad > self.height {
            if !self.grow() {
                // Atlas hit max_dim: return zero-area quad safely without panicking.
                return GlyphMetrics {
                    uv_min: [0.0, 0.0],
                    uv_max: [0.0, 0.0],
                    size: [0.0, 0.0],
                    bearing: [g.bearing_x, g.bearing_y],
                    advance: g.advance,
                    is_sdf: g.is_sdf,
                    sdf_spread: g.sdf_spread,
                };
            }
            if self.cursor_x + g.width + pad > self.width {
                self.cursor_x = 1;
                self.cursor_y = self.cursor_y.saturating_add(self.row_height + pad);
                self.row_height = 0;
            }
        }

        let dst_x = self.cursor_x;
        let dst_y = self.cursor_y;
        let w = g.width as usize;
        let h = g.height as usize;
        let atlas_w = self.width as usize;
        for row in 0..h {
            let src_start = row * w;
            let dst_start = (dst_y as usize + row) * atlas_w + (dst_x as usize);
            self.pixels[dst_start..dst_start + w]
                .copy_from_slice(&g.pixels[src_start..src_start + w]);
        }

        self.cursor_x = dst_x + g.width + pad;
        self.row_height = self.row_height.max(g.height);
        self.generation = self.generation.wrapping_add(1);

        let inv_w = 1.0 / (self.width as f32);
        let inv_h = 1.0 / (self.height as f32);

        GlyphMetrics {
            uv_min: [(dst_x as f32) * inv_w, (dst_y as f32) * inv_h],
            uv_max: [
                ((dst_x + g.width) as f32) * inv_w,
                ((dst_y + g.height) as f32) * inv_h,
            ],
            size: [g.width as f32, g.height as f32],
            bearing: [g.bearing_x, g.bearing_y],
            advance: g.advance,
            is_sdf: g.is_sdf,
            sdf_spread: g.sdf_spread,
        }
    }

    fn grow(&mut self) -> bool {
        let next_w = (self.width * 2).min(self.max_dim);
        let next_h = (self.height * 2).min(self.max_dim);
        if next_w == self.width && next_h == self.height {
            return false;
        }
        let mut next = vec![0u8; (next_w as usize) * (next_h as usize)];
        let old_w = self.width as usize;
        let old_h = self.height as usize;
        let new_w = next_w as usize;
        for row in 0..old_h {
            next[row * new_w..row * new_w + old_w]
                .copy_from_slice(&self.pixels[row * old_w..row * old_w + old_w]);
        }
        let sx = (self.width as f32) / (next_w as f32);
        let sy = (self.height as f32) / (next_h as f32);
        for m in self.glyphs.values_mut() {
            m.uv_min[0] *= sx;
            m.uv_min[1] *= sy;
            m.uv_max[0] *= sx;
            m.uv_max[1] *= sy;
        }
        self.width = next_w;
        self.height = next_h;
        self.pixels = next;
        self.generation = self.generation.wrapping_add(1);
        true
    }
}
