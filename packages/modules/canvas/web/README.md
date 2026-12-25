<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-canvas-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-canvas-web.svg)](https://crates.io/crates/nativeview-canvas-web)
[![docs.rs](https://docs.rs/nativeview-canvas-web/badge.svg)](https://docs.rs/nativeview-canvas-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-canvas-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/canvas/web)

Web DOM & SSR adapter for `nativeview-canvas` (`WebTableSystem`).

Unifies direct in-process [`DirectCanvasRegistry`](https://docs.rs/nativeview-canvas-web/latest/nativeview_canvas_web/?search=DirectCanvasRegistry) painting and recorded [`DrawList`](https://docs.rs/nativeview-canvas-web/latest/nativeview_canvas_web/?search=DrawList) replay
through [`WebCanvas2dPainter`](https://docs.rs/nativeview-canvas-web/latest/nativeview_canvas_web/?search=WebCanvas2dPainter) (`GuardedPainter<WebCanvas2dSink>`), repainting in Step 6
(`sync_connected`) once elements are document-connected with true layout dimensions.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
