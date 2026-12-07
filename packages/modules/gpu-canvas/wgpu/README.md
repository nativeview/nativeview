<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-gpu-canvas-wgpu`

[![crates.io](https://img.shields.io/crates/v/nativeview-gpu-canvas-wgpu.svg)](https://crates.io/crates/nativeview-gpu-canvas-wgpu)
[![docs.rs](https://docs.rs/nativeview-gpu-canvas-wgpu/badge.svg)](https://docs.rs/nativeview-gpu-canvas-wgpu)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-gpu-canvas-wgpu) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/gpu-canvas/wgpu)

`wgpu`-powered instanced 2D SDF renderer ([`GpuCanvasRenderer`](https://docs.rs/nativeview-gpu-canvas-wgpu/latest/nativeview_gpu_canvas_wgpu/?search=GpuCanvasRenderer)) for **Native View Engine**.

`nativeview-gpu-canvas-wgpu` is the hardware GPU backend leaf for
[`nativeview-gpu-canvas`](https://docs.rs/nativeview-gpu-canvas), rendering anti-aliased
quadratic Bezier edges, rounded rectangles, circles, and SDF/bitmap glyph labels in at most
**4 instanced draw calls per frame** across Metal, Vulkan, D3D12, OpenGL ES, and WebGPU/WebGL2.

Retained grow-only GPU vertex buffers upload only when `scene.geometry_generation()` or
`scene.glyphs_generation()` changes, making pure pan/zoom camera frames an O(1) 32-byte uniform
write with zero geometry uploads.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/backends-pipeline-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
  <img alt="Native View Engine Backends Pipeline" src="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
</picture>

## Quick Start

Configure [`RendererConfig`](https://docs.rs/nativeview-gpu-canvas-wgpu/latest/nativeview_gpu_canvas_wgpu/?search=RendererConfig) for your swapchain/surface texture format, synchronize a
[`GpuScene2D`](https://docs.rs/nativeview-gpu-canvas-wgpu/latest/nativeview_gpu_canvas_wgpu/?search=GpuScene2D), and record draw calls into any `wgpu::RenderPass`:

```rust
use nativeview_gpu_canvas_wgpu::{RenderStats, RendererConfig};

let config = RendererConfig::new(wgpu::TextureFormat::Bgra8UnormSrgb);
assert_eq!(config.target_format, wgpu::TextureFormat::Bgra8UnormSrgb);
assert_eq!(config.sample_count, 1);
assert_eq!(RenderStats::default().circle_count, 0);
```

```rust
let stats = renderer.sync(device, queue, scene);
renderer.render(pass);
```

## Key Types

- [`GpuCanvasRenderer`](https://docs.rs/nativeview-gpu-canvas-wgpu/latest/nativeview_gpu_canvas_wgpu/?search=GpuCanvasRenderer) — Retained 4-pipeline instanced SDF renderer (`edges` → `rects` → `circles` → `labels`).
- [`RendererConfig`](https://docs.rs/nativeview-gpu-canvas-wgpu/latest/nativeview_gpu_canvas_wgpu/?search=RendererConfig) — Surface texture format and MSAA sample count configuration.
- [`RenderStats`](https://docs.rs/nativeview-gpu-canvas-wgpu/latest/nativeview_gpu_canvas_wgpu/?search=RenderStats) — Per-frame instance counts and upload flags returned by [`GpuCanvasRenderer::sync`](https://docs.rs/nativeview-gpu-canvas-wgpu/latest/nativeview_gpu_canvas_wgpu/?search=GpuCanvasRenderer%3A%3Async).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
