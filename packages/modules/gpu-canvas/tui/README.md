# `nativeview-gpu-canvas-tui`

Terminal (`TuiTableSystem`) leaf for `nativeview-gpu-canvas` (`nv.gpu_surface`).

## Overview

`GpuCanvasTuiSystem` connects `GpuSurface` nodes and `GpuSurfaceFrameHub` to
`nativeview-backend-tui`:

- Acquires the latest `ExternalFrameLease` from `GpuSurfaceFrameHub`, unpacks CPU-mapped `Rgba8`
  or `Bgra8` planes into a reusable scratch buffer (zero steady-state heap allocations), computes
  aspect-preserving `Contain` placement, and presents frames through
  `TuiPainter::paint_raster_keyed` (enabling in-place Kitty slot reuse and stdout backpressure
  frame dropping).
- Provides `rasterize_scene_cpu` / `publish_scene_cpu` to render `GpuScene2D` (quadratic Bézier
  edges, rounded rects, circles) with `tiny-skia` when GPU rendering is unavailable.
- Provides an optional `wgpu` feature (`wgpu_readback::OffscreenWgpuCanvas`) that renders
  `GpuScene2D` via `nativeview-gpu-canvas-wgpu` into an offscreen RGBA8 texture and reads pixels
  back to CPU, falling back cleanly to `rasterize_scene_cpu` when no GPU adapter exists.
- Renders a framed status placeholder when `surface_id == 0` or before the first frame arrives.
- Registers `GpuCanvasTuiMeasureHook` to resolve live terminal cell metrics dynamically from
  `LeafMeasureContext::text_measurer`.

## Usage

```rust,no_run
use std::sync::Arc;
use nativeview_backend_tui::TuiBackend;
use nativeview_gpu_canvas::GpuSurfaceFrameHub;

let mut backend = TuiBackend::new(80, 24);
let hub = Arc::new(GpuSurfaceFrameHub::new());
nativeview_gpu_canvas_tui::register_on_with_hub(&mut backend, hub);
```
