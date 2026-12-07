<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-gpu-canvas-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-gpu-canvas-skia.svg)](https://crates.io/crates/nativeview-gpu-canvas-skia)
[![docs.rs](https://docs.rs/nativeview-gpu-canvas-skia/badge.svg)](https://docs.rs/nativeview-gpu-canvas-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-gpu-canvas-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/gpu-canvas/skia)

Skia external-texture bridge and shared-`FontSystem` TrueType glyph rasterizer for
[`nativeview_gpu_canvas`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/).

- [`surface`](https://docs.rs/nativeview-gpu-canvas-skia/latest/nativeview_gpu_canvas_skia/?search=surface): Declarative [`GpuSurface`](https://docs.rs/nativeview-gpu-canvas-skia/latest/nativeview_gpu_canvas_skia/?search=GpuSurface) (`nv.gpu_surface`) `NvTable`, lock-free
  [`GpuSurfaceFrameHub`](https://docs.rs/nativeview-gpu-canvas-skia/latest/nativeview_gpu_canvas_skia/?search=GpuSurfaceFrameHub), [`GpuSurfaceSkiaSystem`](https://docs.rs/nativeview-gpu-canvas-skia/latest/nativeview_gpu_canvas_skia/?search=GpuSurfaceSkiaSystem) (`SkiaTableSystem::external_texture`),
  [`GpuSurfaceModifier`](https://docs.rs/nativeview-gpu-canvas-skia/latest/nativeview_gpu_canvas_skia/?search=GpuSurfaceModifier), [`gpu_surface_view`](https://docs.rs/nativeview-gpu-canvas-skia/latest/nativeview_gpu_canvas_skia/?search=gpu_surface_view), and [`cpu_rgba_lease`](https://docs.rs/nativeview-gpu-canvas-skia/latest/nativeview_gpu_canvas_skia/?search=cpu_rgba_lease) fallback.
- [`glyph_rasterizer`](https://docs.rs/nativeview-gpu-canvas-skia/latest/nativeview_gpu_canvas_skia/?search=glyph_rasterizer): [`CosmicGlyphRasterizer`](https://docs.rs/nativeview-gpu-canvas-skia/latest/nativeview_gpu_canvas_skia/?search=CosmicGlyphRasterizer) implementing
  [`nativeview_gpu_canvas::GlyphRasterizer`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=GlyphRasterizer) on top of
  [`nativeview_backend_skia::text::CosmicTextEngine::shared()`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=text%3A%3ACosmicTextEngine%3A%3Ashared) (zero duplicate OS font scan),
  plus [`decode_swash_pixels`](https://docs.rs/nativeview-gpu-canvas-skia/latest/nativeview_gpu_canvas_skia/?search=decode_swash_pixels) and [`preferred_ui_mono_family`](https://docs.rs/nativeview-gpu-canvas-skia/latest/nativeview_gpu_canvas_skia/?search=preferred_ui_mono_family).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
