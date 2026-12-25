<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-gpu-canvas-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-gpu-canvas-web.svg)](https://crates.io/crates/nativeview-gpu-canvas-web)
[![docs.rs](https://docs.rs/nativeview-gpu-canvas-web/badge.svg)](https://docs.rs/nativeview-gpu-canvas-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-gpu-canvas-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/gpu-canvas/web)

Web DOM and SSR [`WebTableSystem`](https://docs.rs/nativeview-gpu-canvas-web/latest/nativeview_gpu_canvas_web/?search=WebTableSystem) leaf adapter for `nv.gpu_surface` ([`GpuSurfaceWebSystem`](https://docs.rs/nativeview-gpu-canvas-web/latest/nativeview_gpu_canvas_web/?search=GpuSurfaceWebSystem)).

Binds [`GpuSurface`](https://docs.rs/nativeview-gpu-canvas-web/latest/nativeview_gpu_canvas_web/?search=GpuSurface) nodes to HTML5 `<canvas>` elements with `object-fit:contain;`
(`ImageFit::Contain`), emitting deterministic SSR attributes and uploading the latest
CPU-mappable RGBA8/BGRA8 frame from [`GpuSurfaceFrameHub`](https://docs.rs/nativeview-gpu-canvas-web/latest/nativeview_gpu_canvas_web/?search=GpuSurfaceFrameHub) via Canvas 2D `putImageData` on
`wasm32`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
