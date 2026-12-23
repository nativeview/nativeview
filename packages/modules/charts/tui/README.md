<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-charts-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-charts-tui.svg)](https://crates.io/crates/nativeview-charts-tui)
[![docs.rs](https://docs.rs/nativeview-charts-tui/badge.svg)](https://docs.rs/nativeview-charts-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-charts-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/charts/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-charts-tui/latest/nativeview_charts_tui/?search=TuiTableSystem) leaf adapter for `nativeview-charts` (`nv.chart`).

Rasterizes Bar, StackedBar, Line, Area, Sparkline, Treemap, and Heatmap charts through
`tiny-skia` into [`TuiPainter::paint_raster_keyed`](https://docs.rs/nativeview-charts-tui/latest/nativeview_charts_tui/?search=TuiPainter%3A%3Apaint_raster_keyed), overlays terminal text labels for
legends, axes, axis titles, and selections, and caches rendered surfaces in a bounded `SlabLru`
([`ChartsTuiCache`](https://docs.rs/nativeview-charts-tui/latest/nativeview_charts_tui/?search=ChartsTuiCache)) so steady-state repaints perform zero heap allocations.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_charts_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
