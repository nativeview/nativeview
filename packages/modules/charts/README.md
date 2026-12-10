<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-charts`

[![crates.io](https://img.shields.io/crates/v/nativeview-charts.svg)](https://crates.io/crates/nativeview-charts)
[![docs.rs](https://docs.rs/nativeview-charts/badge.svg)](https://docs.rs/nativeview-charts)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/charts) · [API Reference](https://docs.rs/nativeview-charts) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/charts)

Declarative, data-oriented chart primitives and SVG emitters for **Native View Engine**.

`nativeview-charts` provides [`ChartSpec`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartSpec) (bar, stacked bar, line, area, sparkline, 2-level
squarified treemap, and 2D heatmap), 14-slot semantic [`ChartPalette`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartPalette) themes, linear and
`log10` nice-tick axes, deterministic [`hit_test_chart`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=hit_test_chart) selection, the [`Chart`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=Chart) (`nv.chart`)
sparse `NodeStore` table, and pure-Rust standalone and Web SVG emitters. Most apps consume
charts through the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate or depend
on `nativeview-charts` directly for server-side SVG export and headless testing.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-charts-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-charts-light.svg">
  <img alt="Declarative Charts Visualization" src="https://nativeview.org/assets/docs/module-charts-light.svg">
</picture>

## Quick Start

```rust
use nativeview_charts::{
    render_standalone_svg, AxisFormat, ChartColorSlot, ChartPalette, ChartReferenceLine,
    ChartSeries, ChartSpec,
};

fn main() {
    let spec = ChartSpec::bar()
        .show_grid(true)
        .show_axes(true)
        .show_legend(true)
        .y_format(AxisFormat::Number)
        .x_labels(["Q1", "Q2", "Q3", "Q4"])
        .series(ChartSeries::from_ys("Revenue", ChartColorSlot::Series0, [42.0, 58.0, 71.0, 84.0]))
        .series(ChartSeries::from_ys("Target", ChartColorSlot::Series1, [40.0, 55.0, 65.0, 80.0]))
        .reference_line(ChartReferenceLine::y_threshold(75.0, "Goal"));

    let svg = render_standalone_svg(&spec, &ChartPalette::DEFAULT_DARK, 640.0, 320.0);
    assert!(svg.starts_with("<svg "));
    assert!(svg.ends_with("</svg>"));
    assert!(svg.contains("Revenue"));
}
```

## Platforms & Guides

All seven [`ChartKind`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartKind) variants render across Web (inline `<svg>` + CSS custom properties),
Desktop Skia, Apple (SwiftUI `NvChartView` + CoreGraphics), Android (`ChartCanvasView` +
Jetpack Compose), Windows (Direct2D), Linux (GTK4 Cairo / Qt 6 `QPainter`), Flutter (`Canvas`),
and headless pure-Rust SVG. Interactive tile/cell selection is wired on Web, SwiftUI
`NvChartView`, and Android `ChartCanvasView`; other leaves are paint-only and can call
[`hit_test_chart`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=hit_test_chart) on pointer events.

See the [Charts guides](https://nativeview.org/docs/modules/charts) for `view!` app wiring,
axis formatting, custom palettes, and cross-host visual parity testing.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
