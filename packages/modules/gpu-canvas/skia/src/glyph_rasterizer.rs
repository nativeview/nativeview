//! Skia [`FontSystemProvider`] adapter wiring `nativeview-backend-skia`'s shared
//! [`CosmicTextEngine`] into [`nativeview_gpu_canvas::glyph_rasterizer`] so Skia desktop hosts
//! share a single OS `fontdb` scan across text layout and GPU canvas labels.

use std::sync::Arc;

use cosmic_text::FontSystem;
use nativeview_backend_skia::text::CosmicTextEngine;

pub use nativeview_gpu_canvas::glyph_rasterizer::{
    decode_swash_pixels, preferred_ui_mono_family, CosmicGlyphRasterizer, FontSystemProvider,
    StandaloneFontProvider,
};

/// [`FontSystemProvider`] adapter backed by a Skia [`CosmicTextEngine`].
#[derive(Debug, Clone)]
pub struct CosmicTextEngineProvider {
    engine: Arc<CosmicTextEngine>,
}

impl CosmicTextEngineProvider {
    /// Wraps `engine` as a [`FontSystemProvider`].
    #[must_use]
    pub fn new(engine: Arc<CosmicTextEngine>) -> Self {
        Self { engine }
    }
}

impl FontSystemProvider for CosmicTextEngineProvider {
    #[inline]
    fn has_system_fonts(&self) -> bool {
        self.engine.has_system_fonts()
    }

    fn with_font_system(&self, f: &mut dyn FnMut(&mut FontSystem)) {
        self.engine.with_font_system(f);
    }
}

/// Lazy [`FontSystemProvider`] adapter deferring [`CosmicTextEngine::shared()`] initialization
/// until the first font query so installing it never triggers an eager OS font scan.
#[derive(Debug, Default)]
struct LazySharedCosmicTextEngineProvider;

impl FontSystemProvider for LazySharedCosmicTextEngineProvider {
    #[inline]
    fn has_system_fonts(&self) -> bool {
        CosmicTextEngine::shared().has_system_fonts()
    }

    fn with_font_system(&self, f: &mut dyn FnMut(&mut FontSystem)) {
        CosmicTextEngine::shared().with_font_system(f);
    }
}

/// Installs a lazy [`CosmicTextEngine::shared()`] provider as the process-wide shared
/// [`FontSystemProvider`] in [`nativeview_gpu_canvas`] so [`CosmicGlyphRasterizer::shared`] and
/// [`preferred_ui_mono_family`] reuse Skia's OS font database without scanning twice or scanning
/// eagerly when labels are unused.
///
/// Idempotent: returns `true` on first installation, `false` if a provider was already installed.
pub fn install_shared_font_provider() -> bool {
    nativeview_gpu_canvas::install_shared_font_provider(Arc::new(
        LazySharedCosmicTextEngineProvider,
    ))
}

/// Creates a [`CosmicGlyphRasterizer`] backed by an explicit Skia [`CosmicTextEngine`] (useful
/// for deterministic fontless fallback tests via [`CosmicTextEngine::new_without_system_fonts`]).
#[must_use]
pub fn rasterizer_with_engine(
    engine: Arc<CosmicTextEngine>,
    font_size: f32,
) -> CosmicGlyphRasterizer {
    CosmicGlyphRasterizer::with_provider(Arc::new(CosmicTextEngineProvider::new(engine)), font_size)
}

#[cfg(test)]
mod tests {
    use nativeview_gpu_canvas::{BuiltinSdfFont, GlyphRasterizer};

    use super::*;

    #[test]
    fn skia_engine_provider_falls_back_cleanly_without_system_fonts() {
        let engine = Arc::new(CosmicTextEngine::new_without_system_fonts());
        let rast = rasterizer_with_engine(engine, 32.0);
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
    fn install_shared_font_provider_wires_skia_engine_and_rasterizes() {
        let _ = install_shared_font_provider();
        let rast = CosmicGlyphRasterizer::shared();
        let mono = preferred_ui_mono_family();
        assert!(!mono.is_empty());
        let g = rast.rasterize('A');
        assert!(g.advance > 0.0);
    }
}
