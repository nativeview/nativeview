<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-charts-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-charts-skia.svg)](https://crates.io/crates/nativeview-charts-skia)
[![docs.rs](https://docs.rs/nativeview-charts-skia/badge.svg)](https://docs.rs/nativeview-charts-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-charts-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/charts/skia)

Skia adapter for `nativeview-charts` (`SkiaTableSystem`).

Paints Bar/StackedBar, Line/Area/Sparkline, Squarified Treemap, and Heatmap charts natively
onto [`PluginCanvas`](https://docs.rs/nativeview-charts-skia/latest/nativeview_charts_skia/?search=PluginCanvas) using `nativeview_charts::geometry` and `PluginCanvas::{measure_text, draw_text}`.
Recorded once into `PluginPictureCache` so warm frames replay with zero heap allocations.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
