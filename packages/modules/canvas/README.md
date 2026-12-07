<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-canvas`

[![crates.io](https://img.shields.io/crates/v/nativeview-canvas.svg)](https://crates.io/crates/nativeview-canvas)
[![docs.rs](https://docs.rs/nativeview-canvas/badge.svg)](https://docs.rs/nativeview-canvas)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-canvas) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/canvas)

Standalone vector Canvas capability (`packages/modules/canvas`).

Pure-spec root crate with zero backend dependencies: defines [`Canvas`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=Canvas) (`#[derive(NvTable)]`),
the object-safe [`CanvasPainter`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=CanvasPainter) / [`CanvasSink`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=CanvasSink) / [`GuardedPainter`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=GuardedPainter) pipeline, optional
in-process [`DirectCanvasRegistry`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=DirectCanvasRegistry) + [`write_canvas`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=write_canvas), the flat 4-byte-aligned [`DrawList`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=DrawList)
(`nativeview_store::FlatResource`, `nv.res.draw_list`), and [`DRAW_LIST_CODEC_DESC`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=DRAW_LIST_CODEC_DESC) for
cross-language host decoder codegen.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
