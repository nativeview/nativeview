<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-backend-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-backend-tui.svg)](https://crates.io/crates/nativeview-backend-tui)
[![docs.rs](https://docs.rs/nativeview-backend-tui/badge.svg)](https://docs.rs/nativeview-backend-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-backend-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/backends/tui)

Terminal cell-grid rendering backend (`TuiBackend`) over [`LaidOutScene`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=LaidOutScene) and
[`CompositorScene`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=CompositorScene).

`nativeview-backend-tui` implements [`StoreBackend`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=StoreBackend) directly
over `nativeview-layout` and `nativeview-compositor`, paints into a fixed-size `Copy`
double-buffered [`CellBuffer`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=CellBuffer) via [`CellReplaySink`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=CellReplaySink) and [`CellTextMeasurer`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=CellTextMeasurer) sharing one
zero-allocation line breaker ([`for_each_cell_line`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=for_each_cell_line)), and emits minimal ANSI escape sequences
into a reused `Vec<u8>` via [`AnsiFlusher`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=AnsiFlusher).

## Core Types

- [`TuiBackend`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=TuiBackend): `StoreBackend` over `LaidOutScene` + `CompositorScene` with cell-grid
  painting, focus traversal (`traverse_focus`), scroll updates (`scroll_by`), hit testing
  (`hit_test_cell`), ANSI flushing (`flush`), and plain-text grid snapshots (`snapshot_text`).
- [`CellMetrics`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=CellMetrics), [`CellRect`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=CellRect): logical-point to terminal-cell mapping (default `8×16` points
  per cell) with cumulative edge snapping and non-zero border clamping.
- [`CellTextMeasurer`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=CellTextMeasurer), [`for_each_cell_line`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=for_each_cell_line): cell-grid text measurement sharing one
  line-breaking pass with [`CellReplaySink`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=CellReplaySink).
- [`CellReplaySink`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=CellReplaySink), [`BorderGlyphs`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=BorderGlyphs): cell-grid `ReplaySink` handling filled rectangles,
  box-drawing borders, opacity blending, clip stacks, focus outlines, scrollbars, and text.
- [`Cell`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=Cell), [`CellAttrs`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=CellAttrs), [`CellFlags`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=CellFlags), [`CellGrid`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=CellGrid), [`CellBuffer`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=CellBuffer): fixed-size `Copy` cell
  grid with an inline grapheme fast path (`<= 12` UTF-8 bytes) and per-frame grapheme arena.
- [`AnsiFlusher`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=AnsiFlusher), [`HardwareCursor`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=HardwareCursor), [`CursorShape`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=CursorShape), [`ColorDepth`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=ColorDepth), [`TermColor`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=TermColor): diffing
  ANSI writer with DEC mode 2026 sync framing, color downgrade, and OSC 8 hyperlinks.
- [`PixelPresenter`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=PixelPresenter), [`PixelBuffer`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=PixelBuffer), [`RasterProtocol`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=RasterProtocol), [`RasterFallback`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=RasterFallback), [`RasterCaps`](https://docs.rs/nativeview-backend-tui/latest/nativeview_backend_tui/?search=RasterCaps):
  multi-protocol RGBA8 presenter for Kitty `U=1` (`t=s` shm / `t=d,o=z` chunks), iTerm2
  `OSC 1337`, optional Sixel (`feature = "sixel"`), and Unicode block/braille fallbacks.

## Quick Start

```rust
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, TextContent, Visual};

let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
{
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(160.0))
        .height(Length::points(64.0));
    tx.edit::<Visual>(NodeId::ROOT)
        .background(Rgba::rgb(20, 24, 32))
        .border_width(1.0)
        .border_color(Rgba::rgb(120, 140, 180))
        .border_radius(6.0);
    let mut label = tx.spawn();
    label
        .edit::<Layout>()
        .width(Length::points(112.0))
        .height(Length::points(16.0));
    label.edit::<TextContent>().text("Hello TUI");
    let label_id = label.id();
    tx.set_children(NodeId::ROOT, &[label_id]);
    tx.commit_into(&mut changes);
}

let mut backend = TuiBackend::new(20, 4);
backend.commit(&store, &changes).expect("commit");
let text = backend.snapshot_text();
assert!(text.contains("Hello TUI"));
```

## Feature Flags

- `sixel`: enables Sixel raster encoding via `icy_sixel`.

## Standalone Shell (`hosts/tui-shell`)

```sh
cargo run -p nativeview-tui-shell -- --demo
cargo run -p nativeview-tui-shell -- --demo --width 78 --height 22 --screenshot -
cargo run -p nativeview-tui-shell -- --dylib path/to/app.dylib --ws ws://127.0.0.1:8089
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
