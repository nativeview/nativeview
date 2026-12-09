<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-gpu-canvas`

[![crates.io](https://img.shields.io/crates/v/nativeview-gpu-canvas.svg)](https://crates.io/crates/nativeview-gpu-canvas)
[![docs.rs](https://docs.rs/nativeview-gpu-canvas/badge.svg)](https://docs.rs/nativeview-gpu-canvas)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-gpu-canvas) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/gpu-canvas)

Generic retained instanced 2D GPU canvas for **Native View Engine**.

`nativeview-gpu-canvas` provides the renderer-agnostic scene graph, 64-byte `bytemuck` GPU
instance structs, portable WGSL SDF shaders, O(1) pan/zoom [`Camera2D`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=Camera2D), deterministic CSR
[`SpatialGrid2D`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=SpatialGrid2D) picking/culling, LOD helpers, and an on-demand R8/SDF [`GlyphAtlas`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=GlyphAtlas) with
greedy non-overlapping label placement — designed for 10k–100k interactive primitives at
60–120 FPS with zero Skia dependency.

Pair this crate with [`nativeview-gpu-canvas-wgpu`](https://docs.rs/nativeview-gpu-canvas-wgpu)
to render across Metal, Vulkan, D3D12, OpenGL ES, and WebGPU/WebGL2 inside
[`nativeview`](https://crates.io/crates/nativeview) apps.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/backends-pipeline-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
  <img alt="Native View Engine Backends Pipeline" src="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
</picture>

## Quick Start

Populate a retained [`GpuScene2D`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=GpuScene2D), pan/zoom the O(1) camera without rebuilding geometry, and
hit-test primitives via the deterministic [`SpatialGrid2D`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=SpatialGrid2D):

```rust
use nativeview_gpu_canvas::{
    Camera2D, CircleInstance, ColorRgba32, GpuScene2D, LabelInstance, PrimitiveId,
};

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

let hit = scene.pick_world([4.0, 4.0], 2.0).expect("circle hit");
assert_eq!(hit.id, id);
assert_eq!(scene.layout_labels(), 1);
```

## Feature Flags

| Feature | Default | Enables |
| :--- | :---: | :--- |
| `view` | Yes | Declarative [`GpuSurfaceModifier`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=GpuSurfaceModifier) (`Modifier` impl) and [`gpu_surface_view`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=gpu_surface_view) helper over `nativeview-view` |
| `cosmic-text` | Yes | [`CosmicGlyphRasterizer`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=CosmicGlyphRasterizer), [`FontSystemProvider`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=FontSystemProvider), [`install_shared_font_provider`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=install_shared_font_provider), [`decode_swash_pixels`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=decode_swash_pixels), and [`preferred_ui_mono_family`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=preferred_ui_mono_family) |
| `graph-layout` | No | `bridge::graph_layout` one-pass uploader from `nativeview-graph-layout` `OverviewLayout` and `FocusLayout` |

## Modules & Key Types

- [`scene`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=scene) — Retained [`GpuScene2D`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=GpuScene2D) and frustum [`VisibleCounts`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=VisibleCounts).
- [`camera`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=camera) — O(1) [`Camera2D`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=Camera2D) and 32-byte [`CameraUniform`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=CameraUniform).
- [`primitives`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=primitives) — 64-byte GPU structs ([`CircleInstance`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=CircleInstance), [`RoundedRectInstance`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=RoundedRectInstance), [`EdgeInstance`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=EdgeInstance)) and analytical 2D SDF math.
- [`spatial`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=spatial) — Deterministic CSR [`SpatialGrid2D`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=SpatialGrid2D) picking ([`PickHit`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=PickHit), [`PickRef`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=PickRef)) and frustum culling.
- [`lod`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=lod) — Screen-space [`LodPolicy`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=LodPolicy) and [`smoothstep`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=smoothstep).
- [`atlas`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=atlas) / [`font`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=font) / [`labels`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=labels) — On-demand R8/SDF [`GlyphAtlas`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=GlyphAtlas), [`BuiltinSdfFont`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=BuiltinSdfFont), [`GlyphRasterizer`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=GlyphRasterizer), and [`place_labels`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=place_labels).
- [`glyph_rasterizer`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=glyph_rasterizer) — Optional `cosmic-text` system-font [`CosmicGlyphRasterizer`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=CosmicGlyphRasterizer) and injectable [`FontSystemProvider`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=FontSystemProvider).
- [`surface`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=surface) / [`spec`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=spec) — Declarative [`GpuSurface`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=GpuSurface) (`nv.gpu_surface`) `NvTable`, dual-publishing [`GpuSurfaceFrameHub`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=GpuSurfaceFrameHub), [`cpu_rgba_lease`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=cpu_rgba_lease), and Direct-FFI [`GpuSurfaceSpec`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=GpuSurfaceSpec) (`NvModGpuSurfaceHostOps` / [`DirectGpuSurfaceClient`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=DirectGpuSurfaceClient)).
- [`shaders`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=shaders) — Portable WGSL shaders for circles, rounded rects, quadratic Bézier edges, and glyph labels.
- [`bridge`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=bridge) — Domain-agnostic [`Scene2DTarget`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=Scene2DTarget) upload trait (and optional `graph-layout` bridge).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
