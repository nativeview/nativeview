# `nativeview-gpu-canvas-skia`

Thin Skia (`nativeview-backend-skia`) leaf adapter for `nativeview-gpu-canvas`, providing:

- **`GpuSurface` (`nv.gpu_surface`)**, **`GpuSurfaceFrameHub`**, **`GpuSurfaceSkiaSystem`**, **`GpuSurfaceModifier`**, **`gpu_surface_view`**, and **`cpu_rgba_lease`**: zero-copy external-texture presentation bridging `wgpu` (e.g. macOS Metal `IOSurface` via `nativeview-gpu-canvas-wgpu`'s `iosurface` feature, or CPU buffer fallback) directly into Skia's `SkiaTableSystem::external_texture` compositor.
- **`CosmicGlyphRasterizer`**, **`decode_swash_pixels`**, and **`preferred_ui_mono_family`**: TrueType/OpenType glyph rasterizer implementing `nativeview_gpu_canvas::GlyphRasterizer` while reusing `nativeview_backend_skia::text::CosmicTextEngine::shared()` with zero duplicate OS `FontSystem::new()` scan.

## Quick Start

```rust
use std::sync::Arc;
use nativeview_backend_skia::SkiaTableRegistry;
use nativeview_gpu_canvas_skia::{
    register_gpu_surface_skia, CosmicGlyphRasterizer, GpuSurfaceFrameHub,
};

let hub = GpuSurfaceFrameHub::shared();
let mut registry = SkiaTableRegistry::new();
let _source_handle = register_gpu_surface_skia(&mut registry, Arc::clone(&hub));
let _rasterizer = CosmicGlyphRasterizer::shared();
```
