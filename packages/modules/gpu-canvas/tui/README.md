<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-gpu-canvas-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-gpu-canvas-tui.svg)](https://crates.io/crates/nativeview-gpu-canvas-tui)
[![docs.rs](https://docs.rs/nativeview-gpu-canvas-tui/badge.svg)](https://docs.rs/nativeview-gpu-canvas-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-gpu-canvas-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/gpu-canvas/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-gpu-canvas-tui/latest/nativeview_gpu_canvas_tui/?search=TuiTableSystem) leaf adapter for `nativeview-gpu-canvas` (`nv.gpu_surface`).

Presents live frames published to [`GpuSurfaceFrameHub`](https://docs.rs/nativeview-gpu-canvas-tui/latest/nativeview_gpu_canvas_tui/?search=GpuSurfaceFrameHub) through
[`TuiPainter::paint_raster_keyed`](https://docs.rs/nativeview-gpu-canvas-tui/latest/nativeview_gpu_canvas_tui/?search=TuiPainter%3A%3Apaint_raster_keyed) with zero steady-state allocations, provides a pure-CPU
`tiny-skia` [`GpuScene2D`](https://docs.rs/nativeview-gpu-canvas/latest/nativeview_gpu_canvas/?search=GpuScene2D) rasterizer (`cpu`), an optional
`wgpu` offscreen GPU readback renderer (`--features wgpu`), and a placeholder frame when
no surface frame is ready yet.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_gpu_canvas_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
