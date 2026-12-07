<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-charts`

[![crates.io](https://img.shields.io/crates/v/nativeview-charts.svg)](https://crates.io/crates/nativeview-charts)
[![docs.rs](https://docs.rs/nativeview-charts/badge.svg)](https://docs.rs/nativeview-charts)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-charts) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/charts)

Declarative, data-oriented chart primitives and dual-mode SVG emitters for **Native View Engine**.

`nativeview-charts` provides the platform-agnostic [`Chart`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=Chart) (`nv.chart`) sparse `NodeStore`
table, [`ChartSpec`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartSpec) flat binary resource (`nv.res.chart_spec`), 14-slot [`ChartPalette`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartPalette)
(`nv.res.chart_palette`), Wilkinson/Heckbert nice-tick linear & `log10` axes, Bruls–Huizing–van
Wijk 2-level squarified treemaps, deterministic hit-testing, and pure-Rust standalone + Web SVG
emitters with zero backend or `serde_json` dependencies.

Most applications access charts via the [`nativeview`](https://crates.io/crates/nativeview)
umbrella crate (`features = ["ui"]`), or depend on `nativeview-charts` directly for server-side
SVG rendering, custom native renderers, or headless analytics.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-charts-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-charts-light.svg">
  <img alt="Declarative Charts Visualization" src="https://nativeview.org/assets/docs/module-charts-light.svg">
</picture>

## Quick Start

Build a declarative [`ChartSpec`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartSpec) and render a pure, GitHub-safe standalone SVG document with
[`render_standalone_svg`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=render_standalone_svg):

```rust
use nativeview_charts::{
    render_standalone_svg, AxisFormat, ChartColorSlot, ChartPalette, ChartReferenceLine,
    ChartSeries, ChartSpec,
};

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
```

## Modules & Key Types

- [`Chart`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=Chart) / [`ChartValue`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartValue) / [`ChartEvent`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartEvent) / [`ChartSelection`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartSelection) — Sparse `nv.chart` node table and interactive selection events.
- [`model`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=model) — Declarative [`ChartSpec`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartSpec), [`ChartSeries`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartSeries), [`ChartPoint`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartPoint), [`ChartReferenceLine`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartReferenceLine), [`ChartTreemapGroup`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartTreemapGroup), [`ChartHeatmapCell`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartHeatmapCell).
- [`palette`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=palette) — 14-slot [`ChartPalette`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartPalette) (`DEFAULT_DARK`, `DEFAULT_LIGHT`) and [`ChartColorSlot`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=ChartColorSlot).
- [`axes`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=axes) — Nice-tick linear/`log10` [`compute_nice_axis`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=compute_nice_axis), [`AxisFormat`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=AxisFormat), and [`PlotRect`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=PlotRect).
- [`treemap`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=treemap) — 2-level nested squarified [`layout_treemap`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=layout_treemap) and [`TreemapWeighting`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=TreemapWeighting).
- [`geometry`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=geometry) — Shared deterministic bar/line/heatmap/treemap layout and [`hit_test_chart`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=hit_test_chart).
- [`svg`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=svg) — Standalone [`render_standalone_svg`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=render_standalone_svg) and CSP-safe interactive [`write_web_svg_inner`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=write_web_svg_inner).
- [`parity`](https://docs.rs/nativeview-charts/latest/nativeview_charts/?search=parity) — Canonical `160x96` cross-host visual parity fixtures and pixel verifiers.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
