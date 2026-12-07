//! TrueType/OpenType system-font [`GlyphRasterizer`] for `nativeview-gpu-canvas` backed by
//! `nativeview-backend-skia`'s shared [`CosmicTextEngine`] (zero duplicate OS `FontSystem::new()`
//! scan) plus cached monospace family probing and bounds-checked `SwashContent` decoding.

use std::sync::{Arc, Mutex, OnceLock};

use cosmic_text::fontdb::{
    Database, Family as DbFamily, Query as DbQuery, Stretch as DbStretch, Style as DbStyle,
    Weight as DbWeight,
};
use cosmic_text::{Attrs, Buffer, Family, Metrics, Shaping, SwashCache, SwashContent, Weight};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_gpu_canvas::{BuiltinSdfFont, GlyphRasterizer, RasterizedGlyph};

const SANS_CANDIDATES: &[&str] = &[
    "Inter",
    "SF Pro Text",
    "SF Pro Display",
    "Helvetica Neue",
    "Segoe UI",
    "Liberation Sans",
    "DejaVu Sans",
];

const MONO_CANDIDATES: &[&str] = &[
    "SF Mono",
    "JetBrains Mono",
    "Menlo",
    "Cascadia Mono",
    "Fira Code",
    "Liberation Mono",
    "DejaVu Sans Mono",
];

/// Returns the cleanest installed UI monospace family name (or `"monospace"` fallback).
///
/// Reuses [`CosmicTextEngine::shared`]'s already-loaded `fontdb` with zero duplicate OS font scan.
#[must_use]
pub fn preferred_ui_mono_family() -> &'static str {
    static MONO: OnceLock<&'static str> = OnceLock::new();
    MONO.get_or_init(|| {
        CosmicTextEngine::shared()
            .with_font_system(|fs| probe_family_in_db(fs.db(), MONO_CANDIDATES, DbWeight::NORMAL, "monospace"))
    })
}

fn probe_family_in_db(
    db: &Database,
    candidates: &[&'static str],
    weight: DbWeight,
    fallback: &'static str,
) -> &'static str {
    for &name in candidates {
        let query = DbQuery {
            families: &[DbFamily::Name(name)],
            weight,
            stretch: DbStretch::Normal,
            style: DbStyle::Normal,
        };
        if db.query(&query).is_some() {
            return name;
        }
    }
    fallback
}

/// Decodes a `SwashImage` payload into tightly packed `width * height` R8 alpha coverage bytes.
///
/// `SwashContent::SubpixelMask` and `SwashContent::Color` are both 32-bit RGBA (4 bytes/pixel);
/// returns `None` if `width * height` overflows, is zero, or `data.len()` does not match the
/// exact expected byte length so callers never pass malformed buffers to `GlyphAtlas::pack_glyph`.
#[must_use]
pub fn decode_swash_pixels(
    content: SwashContent,
    data: &[u8],
    width: u32,
    height: u32,
) -> Option<Vec<u8>> {
    let pixel_count = (width as usize).checked_mul(height as usize)?;
    if pixel_count == 0 {
        return None;
    }
    let pixels = match content {
        SwashContent::Mask => {
            if data.len() != pixel_count {
                return None;
            }
            data.to_vec()
        }
        SwashContent::SubpixelMask => {
            if data.len() != pixel_count.checked_mul(4)? {
                return None;
            }
            data.as_chunks::<4>()
                .0
                .iter()
                .map(|rgba| {
                    ((u16::from(rgba[0]) + u16::from(rgba[1]) + u16::from(rgba[2])) / 3) as u8
                })
                .collect()
        }
        SwashContent::Color => {
            if data.len() != pixel_count.checked_mul(4)? {
                return None;
            }
            data.as_chunks::<4>().0.iter().map(|rgba| rgba[3]).collect()
        }
    };
    (pixels.len() == pixel_count).then_some(pixels)
}

/// System TrueType/OpenType [`GlyphRasterizer`] producing crisp anti-aliased R8 alpha glyphs
/// (`is_sdf = false`) for `GpuScene2D::layout_labels_with`.
///
/// Shares [`CosmicTextEngine::shared()`]'s underlying `cosmic_text::FontSystem` so constructing
/// this rasterizer performs **zero** duplicate OS font database scans.
pub struct CosmicGlyphRasterizer {
    engine: Arc<CosmicTextEngine>,
    swash_cache: Mutex<SwashCache>,
    family: &'static str,
    font_size: f32,
    line_height: f32,
}

impl CosmicGlyphRasterizer {
    /// Returns the process-wide shared rasterizer targeting 32 px design glyphs and reusing
    /// [`CosmicTextEngine::shared()`].
    #[must_use]
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<CosmicGlyphRasterizer>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| Arc::new(Self::new(32.0))))
    }

    /// Creates a new rasterizer targeting `font_size` design pixels using
    /// [`CosmicTextEngine::shared()`] (zero duplicate `FontSystem::new()` scan).
    #[must_use]
    pub fn new(font_size: f32) -> Self {
        Self::with_engine(CosmicTextEngine::shared(), font_size)
    }

    /// Creates a new rasterizer backed by an explicit [`CosmicTextEngine`] (useful for
    /// deterministic fontless fallback tests via [`CosmicTextEngine::new_without_system_fonts`]).
    #[must_use]
    pub fn with_engine(engine: Arc<CosmicTextEngine>, font_size: f32) -> Self {
        let family = if engine.has_system_fonts() {
            engine.with_font_system(|fs| {
                probe_family_in_db(fs.db(), SANS_CANDIDATES, DbWeight::MEDIUM, "sans-serif")
            })
        } else {
            "sans-serif"
        };
        let px = font_size.clamp(16.0, 64.0);
        let line_height = (px * 1.25).round();
        Self {
            engine,
            swash_cache: Mutex::new(SwashCache::new()),
            family,
            font_size: px,
            line_height,
        }
    }

    /// Returns the resolved font family name used for GPU labels.
    #[must_use]
    pub fn family(&self) -> &'static str {
        self.family
    }

    fn attrs(&self) -> Attrs<'static> {
        let fam = if self.family == "sans-serif" {
            Family::SansSerif
        } else {
            Family::Name(self.family)
        };
        Attrs::new().family(fam).weight(Weight::MEDIUM)
    }
}

impl GlyphRasterizer for CosmicGlyphRasterizer {
    #[inline]
    fn native_line_height(&self) -> f32 {
        if self.engine.has_system_fonts() {
            self.line_height
        } else {
            BuiltinSdfFont.native_line_height()
        }
    }

    fn rasterize(&self, ch: char) -> RasterizedGlyph {
        if !self.engine.has_system_fonts() {
            return BuiltinSdfFont.rasterize(ch);
        }
        let attrs = self.attrs();
        let font_size = self.font_size;
        let line_height = self.line_height;

        self.engine.with_font_system(|font_system| {
            let Ok(mut swash_cache) = self.swash_cache.lock() else {
                return BuiltinSdfFont.rasterize(ch);
            };
            let mut text_buf = [0u8; 4];
            let s = ch.encode_utf8(&mut text_buf);
            let mut buffer = Buffer::new_empty(Metrics::new(font_size, line_height));
            buffer.set_size(None, None);
            buffer.set_text(s, &attrs, Shaping::Advanced, None);
            buffer.shape_until_scroll(font_system, false);

            let Some(run) = buffer.layout_runs().next() else {
                return empty_glyph(font_size * 0.30);
            };
            let Some(glyph) = run.glyphs.first() else {
                return empty_glyph(font_size * 0.30);
            };
            let advance = glyph.w.max(1.0);
            let physical = glyph.physical((0.0, 0.0), 1.0);
            let Some(img) = swash_cache.get_image_uncached(font_system, physical.cache_key) else {
                return empty_glyph(advance);
            };
            let w = img.placement.width;
            let h = img.placement.height;
            let Some(pixels) = decode_swash_pixels(img.content, &img.data, w, h) else {
                return empty_glyph(advance);
            };
            let bearing_x = physical.x as f32 + img.placement.left as f32;
            let bearing_y = run.line_y - img.placement.top as f32;

            RasterizedGlyph {
                width: w,
                height: h,
                bearing_x,
                bearing_y,
                advance,
                is_sdf: false,
                sdf_spread: 0.0,
                pixels,
            }
        })
    }
}

fn empty_glyph(advance: f32) -> RasterizedGlyph {
    RasterizedGlyph {
        width: 0,
        height: 0,
        bearing_x: 0.0,
        bearing_y: 0.0,
        advance,
        is_sdf: false,
        sdf_spread: 0.0,
        pixels: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_swash_pixels_handles_mask_subpixel_color_and_bounds_guards() {
        // 1. 1-byte Mask
        let mask = decode_swash_pixels(SwashContent::Mask, &[10, 20, 30, 40], 2, 2)
            .expect("valid 2x2 mask");
        assert_eq!(mask, vec![10, 20, 30, 40]);
        assert!(decode_swash_pixels(SwashContent::Mask, &[10, 20], 2, 2).is_none());

        // 2. 4-byte RGBA SubpixelMask (averages RGB channels, ignores A)
        let subpixel_rgba = [
            30, 60, 90, 255, // avg = 60
            255, 255, 255, 0, // avg = 255
        ];
        let sub = decode_swash_pixels(SwashContent::SubpixelMask, &subpixel_rgba, 2, 1)
            .expect("valid 2x1 4-byte SubpixelMask");
        assert_eq!(sub, vec![60, 255]);
        // 3-byte RGB payload (legacy bug) must be rejected cleanly.
        assert!(
            decode_swash_pixels(SwashContent::SubpixelMask, &[30, 60, 90, 10, 20, 30], 2, 1)
                .is_none()
        );

        // 3. 4-byte RGBA Color (extracts alpha channel)
        let color_rgba = [255, 0, 0, 128, 0, 255, 0, 200];
        let col = decode_swash_pixels(SwashContent::Color, &color_rgba, 1, 2)
            .expect("valid 1x2 Color");
        assert_eq!(col, vec![128, 200]);

        // 4. Zero dimensions & overflow guards
        assert!(decode_swash_pixels(SwashContent::Mask, &[], 0, 4).is_none());
        assert!(decode_swash_pixels(SwashContent::Mask, &[], 4, 0).is_none());
        assert!(decode_swash_pixels(SwashContent::SubpixelMask, &[], u32::MAX, u32::MAX).is_none());
    }

    #[test]
    fn cosmic_glyph_rasterizer_falls_back_cleanly_without_system_fonts() {
        let engine = Arc::new(CosmicTextEngine::new_without_system_fonts());
        let rast = CosmicGlyphRasterizer::with_engine(engine, 32.0);
        assert_eq!(rast.family(), "sans-serif");
        assert_eq!(rast.native_line_height(), BuiltinSdfFont.native_line_height());
        let g = rast.rasterize('A');
        assert!(g.is_sdf);
        assert!(g.width > 0 && g.height > 0);
    }

    #[test]
    fn shared_rasterizer_and_mono_probe_reuse_shared_engine() {
        let rast = CosmicGlyphRasterizer::shared();
        let mono = preferred_ui_mono_family();
        assert!(!mono.is_empty());
        let g = rast.rasterize('A');
        assert!(g.advance > 0.0);
    }
}
