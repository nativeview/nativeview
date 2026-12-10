<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-gpu-canvas`

[![crates.io](https://img.shields.io/crates/v/nativeview-gpu-canvas.svg)](https://crates.io/crates/nativeview-gpu-canvas)
[![docs.rs](https://docs.rs/nativeview-gpu-canvas/badge.svg)](https://docs.rs/nativeview-gpu-canvas)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/gpu-canvas) · [API Reference](https://docs.rs/nativeview-gpu-canvas) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/gpu-canvas)

Retained instanced 2D GPU canvas for **Native View Engine**: anti-aliased SDF primitives
([`CircleInstance`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=CircleInstance), [`RoundedRectInstance`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=RoundedRectInstance), [`EdgeInstance`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=EdgeInstance)), O(1) pan/zoom [`Camera2D`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=Camera2D),
deterministic CSR [`SpatialGrid2D`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=SpatialGrid2D) picking and frustum culling, [`LodPolicy`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=LodPolicy), on-demand
R8/SDF [`GlyphAtlas`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=GlyphAtlas) with non-overlapping label placement, and declarative [`GpuSurface`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=GpuSurface)
external-texture publishing via [`GpuSurfaceFrameHub`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=GpuSurfaceFrameHub).

Full guides live in `packages/modules/gpu-canvas/docs/` (getting started, `wgpu` surfaces and
lifecycle, and headless testing / platform leaves). Pair this crate with
[`nativeview-gpu-canvas-wgpu`](https://docs.rs/nativeview-gpu-canvas-wgpu) for hardware
rendering and `nativeview-gpu-canvas-skia` or `nativeview-gpu-canvas-web` for host compositing.

## Quick Start

```rust
use nativeview_gpu_canvas::{
    Camera2D, CircleInstance, ColorRgba32, GpuScene2D, LabelInstance, PrimitiveId,
};

fn main() -> Result<(), String> {
    let mut scene = GpuScene2D::new(Camera2D::new([800.0, 600.0]));
    let id = PrimitiveId(1);
    scene.push_circle(CircleInstance::new(
        id,
        [0.0, 0.0],
        24.0,
        ColorRgba32::from_hex(0x4F8EF7, 1.0),
        ColorRgba32::WHITE,
        2.0,
    ));
    scene.push_label(LabelInstance::new(id, [0.0, 0.0], "Root", 14.0, ColorRgba32::WHITE));

    let geo_before = scene.geometry_generation();
    scene.pan_by_screen([40.0, -20.0]);
    assert_eq!(scene.geometry_generation(), geo_before); // O(1) camera-only update

    let hit = scene
        .pick_world([4.0, 4.0], 2.0)
        .ok_or_else(|| "expected circle hit".to_owned())?;
    assert_eq!(hit.id, id);
    assert_eq!(scene.layout_labels(), 1);
    Ok(())
}
```

## Platform Summary

- **Pure Rust core** (`nativeview-gpu-canvas`): runs on every target including `wasm32` and headless CI.
- **Hardware renderer** (`nativeview-gpu-canvas-wgpu`): up to 4 instanced SDF draw calls per frame across Metal, Vulkan, D3D12, GLES, and WebGPU/WebGL2, with optional zero-copy pools (`IOSurface`, Linux Vulkan DMA-BUF, Windows DX12 shared NT handles).
- **Host leaves**: Skia (`CVMetalTextureCache` / CPU), Apple AppKit/UIKit (`CALayer.contents`), Windows D3D11/D2D1, Linux GTK4 (`GdkDmabufTextureBuilder` on GTK 4.14+ / CPU), Qt6 (CPU), Android Views & Jetpack Compose (`AHardwareBuffer` API 29+ / `Bitmap`), and Web (`Canvas2D` CPU).

## Feature Flags

| Feature | Default | Enables |
| :--- | :---: | :--- |
| `view` | Yes | Declarative [`GpuSurfaceModifier`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=GpuSurfaceModifier) and [`gpu_surface_view`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=gpu_surface_view) over `nativeview-view` |
| `cosmic-text` | Yes | [`CosmicGlyphRasterizer`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=CosmicGlyphRasterizer), [`FontSystemProvider`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=FontSystemProvider), [`install_shared_font_provider`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=install_shared_font_provider), [`decode_swash_pixels`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=decode_swash_pixels), and [`preferred_ui_mono_family`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=preferred_ui_mono_family) |
| `graph-layout` | No | `bridge::graph_layout` uploaders from `nativeview-graph-layout` |

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
