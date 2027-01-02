# `nativeview-ink`

[![crates.io](https://img.shields.io/crates/v/nativeview-ink.svg)](https://crates.io/crates/nativeview-ink)
[![docs.rs](https://docs.rs/nativeview-ink/badge.svg)](https://docs.rs/nativeview-ink)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — plain-data freehand ink strokes, zero-lag tip smoothing, pressure and speed variable-width outlines, undo/redo, time replay, SVG export, and compact versioned binary serialization.

## Features

- **Zero-lag tip smoothing**: interior points smooth jitter while the active tip terminates at the exact latest input position.
- **Variable-width outlines with round ends**: stroke width follows contact pressure when present, or smoothed movement speed otherwise; single-point taps emit a circular dot.
- **Incremental O(1) extension**: `StrokeOutline::push_point` and `InkSession::extend` update only the tail vertices and perform zero heap allocations in steady state.
- **Multiple outputs**: `SvgPathCmd` paths (for `nativeview-svg` and vector renderers), direct `CanvasPainter` painting (`canvas` feature), standalone `<svg>` text, and versioned binary encoding (`NVIK` v1 via `nativeview-codec`).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
