//! TrueType/OpenType system-font [`GlyphRasterizer`] for `nativeview-gpu-canvas` backed by an
//! injectable [`FontSystemProvider`] (defaulting to a lazy standalone `cosmic_text::FontSystem`
//! with zero Skia dependency, or sharing Skia's `CosmicTextEngine::shared()` when installed via
//! [`install_shared_font_provider`]), plus cached monospace family probing and bounds-checked
//! `SwashContent` decoding.

use std::sync::{Arc, Mutex, OnceLock};

use cosmic_text::fontdb::{
    Database, Family as DbFamily, Query as DbQuery, Stretch as DbStretch, Style as DbStyle,
    Weight as DbWeight,
};
use cosmic_text::{
    Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Weight,
};

use crate::font::{BuiltinSdfFont, GlyphRasterizer, RasterizedGlyph};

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

/// Object-safe shared `cosmic_text::FontSystem` provider allowing renderer hosts (such as
/// `nativeview-gpu-canvas-skia` wrapping `CosmicTextEngine::shared()`) to share one OS font scan
/// across text layout and GPU canvas labels.
pub trait FontSystemProvider: Send + Sync + 'static {
    /// Returns `true` when at least one system or dynamically loaded font face is available.
    fn has_system_fonts(&self) -> bool;

    /// Invokes `f` with exclusive access to the underlying `cosmic_text::FontSystem`.
    fn with_font_system(&self, f: &mut dyn FnMut(&mut FontSystem));
}

fn with_provider_font_system<R>(
    provider: &dyn FontSystemProvider,
    f: impl FnOnce(&mut FontSystem) -> R,
) -> Option<R> {
    let mut cb = Some(f);
    let mut out = None;
    provider.with_font_system(&mut |fs| {
        if let Some(func) = cb.take() {
            out = Some(func(fs));
        }
    });
    out
}

/// Standalone [`FontSystemProvider`] owning a `Mutex<cosmic_text::FontSystem>` with zero Skia
/// dependency.
pub struct StandaloneFontProvider {
    font_system: Mutex<FontSystem>,
    has_system_fonts: bool,
}

impl Default for StandaloneFontProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl StandaloneFontProvider {
    /// Scans installed OS system fonts once and creates a standalone provider.
    #[must_use]
    pub fn new() -> Self {
        let fs = FontSystem::new();
        let has_system_fonts = !fs.db().is_empty();
        Self {
            font_system: Mutex::new(fs),
            has_system_fonts,
        }
    }

    /// Creates a provider backed by an empty font database for deterministic bitmap/SDF fallback
    /// tests without relying on OS fonts.
    #[must_use]
    pub fn without_system_fonts() -> Self {
        let fs = FontSystem::new_with_locale_and_db(String::from("en-US"), Database::new());
        Self {
            font_system: Mutex::new(fs),
            has_system_fonts: false,
        }
    }
}

impl FontSystemProvider for StandaloneFontProvider {
    #[inline]
    fn has_system_fonts(&self) -> bool {
        self.has_system_fonts
    }

    fn with_font_system(&self, f: &mut dyn FnMut(&mut FontSystem)) {
        let mut guard = self
            .font_system
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&mut guard);
    }
}

static SHARED_FONT_PROVIDER: OnceLock<Arc<dyn FontSystemProvider>> = OnceLock::new();

/// Installs a process-wide shared [`FontSystemProvider`] (e.g. Skia's `CosmicTextEngine::shared()`)
/// so [`CosmicGlyphRasterizer::shared`], [`CosmicGlyphRasterizer::new`], and
/// [`preferred_ui_mono_family`] reuse its already-loaded `fontdb` with zero duplicate OS scan.
///
/// Returns `true` if `provider` was installed, or `false` if a shared provider was already
/// initialized earlier in this process.
pub fn install_shared_font_provider(provider: Arc<dyn FontSystemProvider>) -> bool {
    SHARED_FONT_PROVIDER.set(provider).is_ok()
}

/// Returns the active process-wide [`FontSystemProvider`], lazily initializing a standalone
/// [`StandaloneFontProvider`] if no host backend installed one earlier.
#[must_use]
pub fn shared_font_provider() -> Arc<dyn FontSystemProvider> {
    Arc::clone(SHARED_FONT_PROVIDER.get_or_init(|| Arc::new(StandaloneFontProvider::new())))
}

/// Returns the cleanest installed UI monospace family name (or `"monospace"` fallback).
///
/// Reuses [`shared_font_provider`]'s loaded `fontdb` with zero duplicate OS font scan.
#[must_use]
pub fn preferred_ui_mono_family() -> &'static str {
    static MONO: OnceLock<&'static str> = OnceLock::new();
    MONO.get_or_init(|| {
        let provider = shared_font_provider();
        if !provider.has_system_fonts() {
            return "monospace";
        }
        with_provider_font_system(provider.as_ref(), |fs| {
            probe_family_in_db(fs.db(), MONO_CANDIDATES, DbWeight::NORMAL, "monospace")
        })
        .unwrap_or("monospace")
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
/// Shares [`shared_font_provider`]'s underlying `cosmic_text::FontSystem` so Skia hosts avoid
/// duplicate OS font scans while non-Skia hosts work standalone with zero Skia dependency.
pub struct CosmicGlyphRasterizer {
    provider: Arc<dyn FontSystemProvider>,
    swash_cache: Mutex<SwashCache>,
    family: &'static str,
    font_size: f32,
    line_height: f32,
}

impl CosmicGlyphRasterizer {
    /// Returns the process-wide shared rasterizer targeting 32 px design glyphs and reusing
    /// [`shared_font_provider`].
    #[must_use]
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<CosmicGlyphRasterizer>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| Arc::new(Self::new(32.0))))
    }

    /// Creates a new rasterizer targeting `font_size` design pixels using [`shared_font_provider`].
    #[must_use]
    pub fn new(font_size: f32) -> Self {
        Self::with_provider(shared_font_provider(), font_size)
    }

    /// Creates a new rasterizer backed by an explicit [`FontSystemProvider`] (useful for
    /// deterministic fontless fallback tests via [`StandaloneFontProvider::without_system_fonts`]
    /// or custom host font engines).
    #[must_use]
    pub fn with_provider(provider: Arc<dyn FontSystemProvider>, font_size: f32) -> Self {
        let family = if provider.has_system_fonts() {
            with_provider_font_system(provider.as_ref(), |fs| {
                probe_family_in_db(fs.db(), SANS_CANDIDATES, DbWeight::MEDIUM, "sans-serif")
            })
            .unwrap_or("sans-serif")
        } else {
            "sans-serif"
        };
        let px = font_size.clamp(16.0, 64.0);
        let line_height = (px * 1.25).round();
        Self {
            provider,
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
        if self.provider.has_system_fonts() {
            self.line_height
        } else {
            BuiltinSdfFont.native_line_height()
        }
    }

    fn rasterize(&self, ch: char) -> RasterizedGlyph {
        if !self.provider.has_system_fonts() {
            return BuiltinSdfFont.rasterize(ch);
        }
        let attrs = self.attrs();
        let font_size = self.font_size;
        let line_height = self.line_height;

        with_provider_font_system(self.provider.as_ref(), |font_system| {
            let mut swash_cache = self
                .swash_cache
                .lock()
                .unwrap_or_else(|p| p.into_inner());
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
        .unwrap_or_else(|| BuiltinSdfFont.rasterize(ch))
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
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn decode_swash_pixels_handles_mask_subpixel_color_and_bounds_guards() {
        let mask = decode_swash_pixels(SwashContent::Mask, &[10, 20, 30, 40], 2, 2)
            .expect("valid 2x2 mask");
        assert_eq!(mask, vec![10, 20, 30, 40]);
        assert!(decode_swash_pixels(SwashContent::Mask, &[10, 20], 2, 2).is_none());

        let subpixel_rgba = [30, 60, 90, 255, 255, 255, 255, 0];
        let sub = decode_swash_pixels(SwashContent::SubpixelMask, &subpixel_rgba, 2, 1)
            .expect("valid 2x1 4-byte SubpixelMask");
        assert_eq!(sub, vec![60, 255]);
        assert!(
            decode_swash_pixels(SwashContent::SubpixelMask, &[30, 60, 90, 10, 20, 30], 2, 1)
                .is_none()
        );

        let color_rgba = [255, 0, 0, 128, 0, 255, 0, 200];
        let col = decode_swash_pixels(SwashContent::Color, &color_rgba, 1, 2)
            .expect("valid 1x2 Color");
        assert_eq!(col, vec![128, 200]);

        assert!(decode_swash_pixels(SwashContent::Mask, &[], 0, 4).is_none());
        assert!(decode_swash_pixels(SwashContent::Mask, &[], 4, 0).is_none());
        assert!(
            decode_swash_pixels(SwashContent::SubpixelMask, &[], u32::MAX, u32::MAX).is_none()
        );
    }

    #[test]
    fn cosmic_glyph_rasterizer_falls_back_cleanly_without_system_fonts() {
        let provider = Arc::new(StandaloneFontProvider::without_system_fonts());
        let rast = CosmicGlyphRasterizer::with_provider(provider, 32.0);
        assert_eq!(rast.family(), "sans-serif");
        assert_eq!(
            rast.native_line_height(),
            BuiltinSdfFont.native_line_height()
        );
        let g = rast.rasterize('A');
        assert!(g.is_sdf);
        assert!(g.width > 0 && g.height > 0);
    }

    #[test]
    fn injected_font_provider_receives_font_system_calls() {
        struct CountingProvider {
            inner: StandaloneFontProvider,
            calls: AtomicUsize,
        }

        impl FontSystemProvider for CountingProvider {
            fn has_system_fonts(&self) -> bool {
                self.inner.has_system_fonts()
            }

            fn with_font_system(&self, f: &mut dyn FnMut(&mut FontSystem)) {
                self.calls.fetch_add(1, Ordering::Relaxed);
                self.inner.with_font_system(f);
            }
        }

        let counting = Arc::new(CountingProvider {
            inner: StandaloneFontProvider::new(),
            calls: AtomicUsize::new(0),
        });
        let rast = CosmicGlyphRasterizer::with_provider(Arc::clone(&counting) as Arc<dyn FontSystemProvider>, 32.0);
        let g = rast.rasterize('A');
        assert!(g.advance > 0.0);
        if counting.has_system_fonts() {
            assert!(counting.calls.load(Ordering::Relaxed) >= 2);
        }
    }

    #[test]
    fn standalone_shared_rasterizer_and_mono_probe_work_without_skia() {
        let rast = CosmicGlyphRasterizer::shared();
        let mono = preferred_ui_mono_family();
        assert!(!mono.is_empty());
        let g = rast.rasterize('A');
        assert!(g.advance > 0.0);
    }
}
