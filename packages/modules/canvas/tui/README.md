# `nativeview-canvas-tui`

Terminal (`TuiBackend`) leaf adapter for `nativeview-canvas` (`nv.canvas`).

Replays both in-process `DirectCanvasRegistry` closures and recorded `DrawList` streams through
`GuardedPainter<TinySkiaCanvasSink>` onto a reusable `tiny-skia` `Pixmap`, then presents the
resulting RGBA8 surface through `TuiPainter::paint_raster_keyed` (Kitty `U=1` Unicode
placeholders, iTerm2 `OSC 1337`, Sixel, or Unicode half-block/quadrant/sextant/braille fallback).

## Usage

```rust
use nativeview_abi::ColorRgba;
use nativeview_backend_tui::TuiBackend;
use nativeview_canvas::{Canvas, DrawListRecorder};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

let mut backend = TuiBackend::new(24, 8);
nativeview_canvas_tui::register_on(&mut backend);

let mut rec = DrawListRecorder::new();
rec.clear(ColorRgba::rgb(15, 23, 42))
    .fill_rounded_rect(8.0, 8.0, 120.0, 48.0, 8.0, ColorRgba::rgb(37, 99, 235))
    .stroke_polyline(&[(16.0, 44.0), (68.0, 20.0), (120.0, 32.0)], 2.0, ColorRgba::WHITE);
let draw_list = rec.finish();

let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);
tx.edit::<Layout>(node)
    .width(Length::points(18.0 * 8.0))
    .height(Length::points(6.0 * 16.0));
tx.edit::<Canvas>(node)
    .draw_list_ephemeral(&draw_list)
    .generation(1);
tx.commit_into(&mut changes);
```

## Components

- `CanvasTuiSystem`: `TuiTableSystem` painting `nv.canvas` nodes via `tiny-skia` and
  `PixelPresenter`.
- `TinySkiaCanvasSink`: `CanvasSink` implementation over `tiny_skia::PixmapMut` supporting all
  canvas primitives and nested rectangular clips.
- `register_on` / `register_on_with_direct` / `register_on_registry`: registration helpers.
