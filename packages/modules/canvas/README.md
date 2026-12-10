<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-canvas`

[![crates.io](https://img.shields.io/crates/v/nativeview-canvas.svg)](https://crates.io/crates/nativeview-canvas)
[![docs.rs](https://docs.rs/nativeview-canvas/badge.svg)](https://docs.rs/nativeview-canvas)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/canvas) · [API Reference](https://docs.rs/nativeview-canvas) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/canvas)

Cross-platform 2D vector canvas module for **Native View Engine** (`packages/modules/canvas`).

Pure-spec root crate with zero backend dependencies: defines the [`Canvas`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=Canvas) node table
(`nv.canvas`), the object-safe [`CanvasPainter`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=CanvasPainter) / [`CanvasSink`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=CanvasSink) / [`GuardedPainter`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=GuardedPainter)
pipeline, in-process [`DirectCanvasRegistry`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=DirectCanvasRegistry) + [`write_canvas`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=write_canvas), the immutable 4-byte-aligned
[`DrawList`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=DrawList) (`nv.res.draw_list`), [`paint_sparkline`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=paint_sparkline), and [`DRAW_LIST_CODEC_DESC`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=DRAW_LIST_CODEC_DESC) for
cross-language host decoder codegen.

## Quick Start

Record a flat [`DrawList`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=DrawList) with [`DrawListRecorder`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=DrawListRecorder) and attach it to a [`Canvas`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=Canvas) node:

```rust
use nativeview_abi::ColorRgba;
use nativeview_canvas::{Canvas, DrawList, DrawListRecorder};
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore};

fn main() {
    let mut rec = DrawListRecorder::new();
    rec.clear(ColorRgba::rgb(15, 23, 42))
        .fill_rounded_rect(8.0, 8.0, 144.0, 64.0, 10.0, ColorRgba::rgb(30, 41, 59))
        .stroke_polyline(&[(20.0, 56.0), (80.0, 28.0), (140.0, 20.0)], 2.5, ColorRgba::WHITE);
    let draw_list = rec.finish();

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<Canvas>(node)
        .draw_list_ephemeral(&draw_list)
        .generation(1);
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<Canvas>(node).expect("canvas row");
    let stored = store.resource::<DrawList>(row.draw_list()).expect("draw list");
    assert_eq!(stored.len(), 3);
    assert!(DrawList::validate(stored.words()));
}
```

## Platforms

- **In-process direct + recorded**: Desktop Skia (`nativeview-canvas-skia`) and Web WASM/SSR
  (`nativeview-canvas-web`).
- **Recorded `DrawList` native hosts**: macOS/iOS CoreGraphics (`apple/`) & SwiftUI (`swiftui/`),
  Android Views (`android/`) & Jetpack Compose (`compose/`), Windows Direct2D (`windows/`),
  Linux GTK4/Cairo (`gtk/`), Qt 6 (`qt/`), and Flutter/Dart (`flutter/`, `dart/`).
- **Headless / CI**: Custom [`CanvasSink`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=CanvasSink) mocks, [`DrawList::try_from_words`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=DrawList%3A%3Atry_from_words), and the 96×96
  [`parity`](https://docs.rs/nativeview-canvas/latest/nativeview_canvas/?search=parity) reference fixture.

## Documentation & Example

- Full module guides: [Canvas Docs](https://nativeview.org/docs/modules/canvas) (colocated in
  `packages/modules/canvas/docs/`)
- Runnable showcase app: `packages/modules/canvas/example/`

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
