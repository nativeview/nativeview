# `nve-charts`

Pure-spec standalone data-visualization capability module (`packages/modules/charts`) with zero backend, Dioxus, `nve-ui`, or `serde_json` dependencies.

Defines:
- `Chart` (`#[derive(NveTable)]`, `nve.chart`, sparse, published)
- `ChartSpec` (`FlatResource`, `CHART_SPEC_CODEC_DESC` generating C++20, Swift 6, Java 11, Dart 3, and TypeScript decoders via `nve codegen abi`)
- `ChartPalette` (`FlatResource`, 14 semantic `Rgba` slots + `--nve-chart-*` CSS custom-property mapping)
- Deterministic pure-Rust nice-tick axis layout (`axes`), Bruls–Huizing–van Wijk nested squarified treemap layout (`treemap`), shared chart geometry (`geometry`), and dual-mode SVG emitter (`svg`: GitHub-safe standalone SVG + CSP-safe CSS-var interactive Web SVG).

## Platform Leaves

- `packages/modules/charts/web` (`nve-charts-web`) — `WebTableSystem` with deduplicated CSS variables, nested hover/focus crosshair rules, and 4-polarity SSR style diffing.
- `packages/modules/charts/skia` (`nve-charts-skia`) — `SkiaTableSystem` painting all chart kinds natively onto `PluginCanvas` + `PluginPictureCache`.
- `packages/modules/charts/apple` (`NveChartsApple`, `Package.swift`) — Swift 6 native **Swift Charts** leaf (`NveChartModel`, `NveChartLayout`, `NveChartView`, VoiceOver `AXChartDescriptorRepresentable`) consuming generated `NveChartSpec` and `NveChartsTables.Chart`.
- `packages/modules/charts/android` (`dev.nve.modules.charts`) — Zero-AndroidX Java 11 Android library (`ChartModel`, `ChartLayout`, `ChartCanvasView` reusable from classic `View` and Jetpack Compose `Canvas`) consuming generated `NveChartSpec` and `NveChartsTables.Chart`.
- `packages/modules/charts/cxx` (`nve_charts_cxx`) — Header-only C++20 leaf (`nve/charts/chart_model.hpp`: `ChartTable`, `ChartPalette`, zero-copy `std::string_view` visitor & model wrapper) consuming generated `nve_chart_spec.generated.hpp` and `nve_charts_tables.generated.h`.
