<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-gauge-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-gauge-tui.svg)](https://crates.io/crates/nativeview-gauge-tui)
[![docs.rs](https://docs.rs/nativeview-gauge-tui/badge.svg)](https://docs.rs/nativeview-gauge-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-gauge-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/gauge/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-gauge-tui/latest/nativeview_gauge_tui/?search=TuiTableSystem) leaf adapter for `nativeview-gauge` (`nv.gauge`).

Rasterizes circular and linear gauges through `tiny-skia` into
[`TuiPainter::paint_raster_keyed`](https://docs.rs/nativeview-gauge-tui/latest/nativeview_gauge_tui/?search=TuiPainter%3A%3Apaint_raster_keyed), overlays terminal text for `label` and `value_text`,
falls back cleanly in narrow terminal cells, and caches rendered surfaces in a bounded `SlabLru`
([`GaugeTuiCache`](https://docs.rs/nativeview-gauge-tui/latest/nativeview_gauge_tui/?search=GaugeTuiCache)) for zero-allocation steady-state repaints.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_gauge_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
