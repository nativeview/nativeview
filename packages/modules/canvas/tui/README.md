<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-canvas-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-canvas-tui.svg)](https://crates.io/crates/nativeview-canvas-tui)
[![docs.rs](https://docs.rs/nativeview-canvas-tui/badge.svg)](https://docs.rs/nativeview-canvas-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-canvas-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/canvas/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-canvas-tui/latest/nativeview_canvas_tui/?search=TuiTableSystem) leaf adapter for `nativeview-canvas` (`nv.canvas`).

Renders direct in-process [`DirectCanvasRegistry`](https://docs.rs/nativeview-canvas-tui/latest/nativeview_canvas_tui/?search=DirectCanvasRegistry) callbacks and recorded [`DrawList`](https://docs.rs/nativeview-canvas-tui/latest/nativeview_canvas_tui/?search=DrawList) streams
through [`GuardedPainter<TinySkiaCanvasSink>`] onto a reusable `tiny-skia` [`Pixmap`](https://docs.rs/nativeview-canvas-tui/latest/nativeview_canvas_tui/?search=Pixmap), and
submits pixels via [`TuiPainter::paint_raster_keyed`](https://docs.rs/nativeview-canvas-tui/latest/nativeview_canvas_tui/?search=TuiPainter%3A%3Apaint_raster_keyed) (Kitty `U=1`, iTerm2, Sixel, or
pure-Unicode blocks).

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_canvas_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
