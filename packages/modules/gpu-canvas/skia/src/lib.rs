//! Skia external-texture bridge and shared-`FontSystem` adapter for [`nativeview_gpu_canvas`].
//!
//! - [`surface`]: [`GpuSurfaceSkiaSystem`] (`SkiaTableSystem::external_texture`) and
//!   [`register_gpu_surface_skia`], plus re-exports of the promoted renderer-agnostic
//!   [`GpuSurface`], [`GpuSurfaceFrameHub`], [`GpuSurfaceModifier`], [`gpu_surface_view`], and
//!   [`cpu_rgba_lease`] from [`nativeview_gpu_canvas`].
//! - [`glyph_rasterizer`]: [`install_shared_font_provider`] wiring
//!   [`nativeview_backend_skia::text::CosmicTextEngine::shared()`] into
//!   [`nativeview_gpu_canvas::CosmicGlyphRasterizer`], plus re-exports of
//!   [`CosmicGlyphRasterizer`], [`decode_swash_pixels`], and [`preferred_ui_mono_family`].

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod glyph_rasterizer;
pub mod surface;

pub use glyph_rasterizer::{
    decode_swash_pixels, install_shared_font_provider, preferred_ui_mono_family,
    rasterizer_with_engine, CosmicGlyphRasterizer, CosmicTextEngineProvider, FontSystemProvider,
    StandaloneFontProvider,
};
pub use surface::{
    cpu_rgba_lease, gpu_surface_texture_id, gpu_surface_view, register_gpu_surface_skia,
    GpuSurface, GpuSurfaceFrameHub, GpuSurfaceModifier, GpuSurfaceSkiaSystem, GpuSurfaceValue,
    GPU_SURFACE_TEXTURE_TAG,
};
