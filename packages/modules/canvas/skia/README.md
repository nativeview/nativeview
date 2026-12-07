<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-canvas-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-canvas-skia.svg)](https://crates.io/crates/nativeview-canvas-skia)
[![docs.rs](https://docs.rs/nativeview-canvas-skia/badge.svg)](https://docs.rs/nativeview-canvas-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-canvas-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/canvas/skia)

Skia adapter for `nativeview-canvas` (`SkiaTableSystem`).

Direct in-process [`DirectCanvasRegistry`](https://docs.rs/nativeview-canvas-skia/latest/nativeview_canvas_skia/?search=DirectCanvasRegistry) closures and recorded [`DrawList`](https://docs.rs/nativeview-canvas-skia/latest/nativeview_canvas_skia/?search=DrawList) streams both
draw through one [`SkiaCanvasPainter`](https://docs.rs/nativeview-canvas-skia/latest/nativeview_canvas_skia/?search=SkiaCanvasPainter) (`GuardedPainter<SkiaCanvasSink>`) onto the
renderer's [`PluginCanvas`](https://docs.rs/nativeview-canvas-skia/latest/nativeview_canvas_skia/?search=PluginCanvas), which records them into a cached Skia picture.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
