# `nativeview-backend-tui`

Terminal cell-grid rendering backend for Native View Engine.

`nativeview-backend-tui` renders a `NodeStore` scene into a double-buffered terminal cell grid
using `nativeview-layout` and `nativeview-compositor`, then emits minimal ANSI escape sequences
into a caller-supplied `Vec<u8>`.

## Core Types

- `CellMetrics`, `CellRect`: U1 logical-point to terminal-cell mapping (default `8×16` points per
  cell) with cumulative edge snapping and non-zero border clamping.
- `Cell`, `CellAttrs`, `CellFlags`, `CellGrid`, `CellBuffer`: fixed-size `Copy` cell buffer with
  an inline grapheme fast path (`<= 12` UTF-8 bytes) and a per-frame cleared grapheme arena for
  longer clusters.
- `ColorDepth`, `TermColor`, `rgb_to_xterm256`, `rgb_to_ansi16`, `blend_over`: color depth
  detection, alpha compositing, and RGB quantization to 256-color and 16-color palettes.
- `AnsiFlusher`, `HardwareCursor`, `CursorShape`: diffing ANSI writer with DEC mode 2026
  synchronized output, wide-character cursor tracking, SGR state delta emission, and OSC 8 URI
  state transitions.

## Example

```rust
use nativeview_backend_tui::{
    AnsiFlusher, CellAttrs, CellBuffer, ColorDepth, TermColor,
};

let mut buf = CellBuffer::new(20, 4);
buf.curr_mut().set_grapheme(
    1,
    1,
    "A",
    1,
    TermColor::Rgb(240, 240, 240),
    TermColor::Rgb(24, 24, 32),
    CellAttrs::BOLD,
    0,
);

let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
let mut out = Vec::with_capacity(512);
flusher.flush(&buf, None, &mut out);
assert!(!out.is_empty());
```
