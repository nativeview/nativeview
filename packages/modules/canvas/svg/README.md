<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-canvas-svg`

[![crates.io](https://img.shields.io/crates/v/nativeview-canvas-svg.svg)](https://crates.io/crates/nativeview-canvas-svg)
[![docs.rs](https://docs.rs/nativeview-canvas-svg/badge.svg)](https://docs.rs/nativeview-canvas-svg)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-canvas-svg) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/canvas/svg)

Vector-export [`SvgTableSystem`](https://docs.rs/nativeview-canvas-svg/latest/nativeview_canvas_svg/?search=SvgTableSystem) leaf adapter for `nativeview-canvas` (`nv.canvas`).

Replays direct in-process [`DirectCanvasRegistry`](https://docs.rs/nativeview-canvas-svg/latest/nativeview_canvas_svg/?search=DirectCanvasRegistry) callbacks and recorded [`DrawList`](https://docs.rs/nativeview-canvas-svg/latest/nativeview_canvas_svg/?search=DrawList) streams
through [`GuardedPainter<SvgCanvasSink<'_>>`] onto [`SvgPainter`](https://docs.rs/nativeview-canvas-svg/latest/nativeview_canvas_svg/?search=SvgPainter), emitting native vector
rectangles, circles, lines, polylines, and clip groups.

## Example

```rust
use nativeview_backend_svg::SvgBackend;

let mut backend = SvgBackend::new();
nativeview_canvas_svg::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
