<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-charts`

[![crates.io](https://img.shields.io/crates/v/nativeview-charts.svg)](https://crates.io/crates/nativeview-charts)
[![docs.rs](https://docs.rs/nativeview-charts/badge.svg)](https://docs.rs/nativeview-charts)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/charts) · [API Reference](https://docs.rs/nativeview-charts) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/charts)

Declarative, data-oriented chart primitives and SVG emitters for **Native View Engine**.

`nativeview-charts` provides [`ChartSpec`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartSpec) (bar, stacked bar, line, area, sparkline, 2-level
squarified treemap, 2D heatmap, pie, donut, and dual-axis composed charts), 14-slot semantic
[`ChartPalette`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartPalette) themes, linear and `log10` nice-tick axes, monotone cubic curve interpolation,
deterministic [`hit_test_chart`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=hit_test_chart) / [`hit_test_chart_detail`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=hit_test_chart_detail) across all chart kinds, a
zero-allocation [`LiveChartRing`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=LiveChartRing) streaming path, the [`Chart`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=Chart) (`nv.chart`) sparse `NodeStore`
table, and pure-Rust standalone and Web SVG emitters.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
