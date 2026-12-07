//! Skia external-texture bridge and shared-`FontSystem` TrueType glyph rasterizer for
//! [`nativeview_gpu_canvas`].
//!
//! - [`surface`]: Declarative [`GpuSurface`] (`nv.gpu_surface`) `NvTable`, lock-free
//!   [`GpuSurfaceFrameHub`], [`GpuSurfaceSkiaSystem`] (`SkiaTableSystem::external_texture`),
//!   [`GpuSurfaceModifier`], [`gpu_surface_view`], and [`cpu_rgba_lease`] fallback.
//! - [`glyph_rasterizer`]: [`CosmicGlyphRasterizer`] implementing
//!   [`nativeview_gpu_canvas::GlyphRasterizer`] on top of
//!   [`nativeview_backend_skia::text::CosmicTextEngine::shared()`] (zero duplicate OS font scan),
//!   plus [`decode_swash_pixels`] and [`preferred_ui_mono_family`].

#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod glyph_rasterizer;
pub mod surface;

pub use glyph_rasterizer::{
    decode_swash_pixels, preferred_ui_mono_family, CosmicGlyphRasterizer,
};
pub use surface::{
    cpu_rgba_lease, gpu_surface_texture_id, gpu_surface_view, register_gpu_surface_skia,
    GpuSurface, GpuSurfaceFrameHub, GpuSurfaceModifier, GpuSurfaceSkiaSystem,
    GPU_SURFACE_TEXTURE_TAG,
};
