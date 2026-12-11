# `nativeview-backend-tui`

Terminal cell-grid rendering backend for Native View Engine.

`nativeview-backend-tui` implements `StoreBackend` directly over `nativeview-layout::LaidOutScene`
and `nativeview-compositor::CompositorScene`, paints into a double-buffered terminal cell grid via
`CellReplaySink` and `CellTextMeasurer`, and emits minimal ANSI escape sequences into a reused
`Vec<u8>`.

## Core Types

- `TuiBackend<L>`: `StoreBackend` over `LaidOutScene<L>` + `CompositorScene` with cell-grid
  painting, focus traversal (`traverse_focus`), scroll updates (`scroll_by`), hit testing
  (`hit_test_cell`), ANSI flushing (`flush`), and plain-text grid snapshots (`snapshot_text`).
- `CellMetrics`, `CellRect`: U1 logical-point to terminal-cell mapping (default `8×16` points per
  cell) with cumulative edge snapping and non-zero border clamping (`>= 1` cell).
- `CellTextMeasurer`, `for_each_cell_line`: cell-grid `TextMeasurer` sharing one line-breaking
  function with `CellReplaySink` using `unicode-width` and `unicode-segmentation`.
- `CellReplaySink`, `BorderGlyphs`: cell-grid `ReplaySink` handling filled rectangles, sharp and
  rounded box-drawing borders (`┌┐└┘`, `╭╮╰╯`, `┏┓┗┛`), opacity blending, clip stacks, focus
  outlines, scrollbar thumbs, backdrops, `DrawText`, and `DrawParagraph`.
- `Cell`, `CellAttrs`, `CellFlags`, `CellGrid`, `CellBuffer`: fixed-size `Copy` cell buffer with
  an inline grapheme fast path (`<= 12` UTF-8 bytes) and a per-frame cleared grapheme arena.
- `AnsiFlusher`, `HardwareCursor`, `CursorShape`, `ColorDepth`, `TermColor`: diffing ANSI writer
  with DEC mode 2026 synchronized output, wide-character cursor tracking, RGB -> 256/16 color
  downgrade, and OSC 8 URI state transitions.
- `PixelPresenter`, `PixelBuffer`, `RasterProtocol`, `RasterFallback`, `RasterCaps`: multi-protocol
  RGBA8 surface presenter supporting Kitty `U=1` Unicode placeholders (`t=s` POSIX shared memory
  locally, `t=d,o=z` zlib-compressed chunks over SSH), iTerm2 `OSC 1337`, optional Sixel (behind
  Cargo feature `sixel` using `icy_sixel`), and pure-Unicode half-block (`▀`), quadrant, sextant,
  and braille (`⠀`–`⣿`) fallbacks with content-hash caching and stdout backpressure frame dropping.

## Example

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

## Standalone Shell (`hosts/tui-shell`)

Run the built-in interactive demo app in a terminal or capture a headless UTF-8 cell-grid snapshot:

```sh
cargo run -p nativeview-tui-shell -- --demo
cargo run -p nativeview-tui-shell -- --demo --width 78 --height 22 --screenshot -
cargo run -p nativeview-tui-shell -- --dylib path/to/app.dylib --ws ws://127.0.0.1:8089
```
