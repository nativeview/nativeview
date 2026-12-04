# `nativeview-charts`

Pure-spec standalone data-visualization capability module (`packages/modules/charts`) with zero backend, Dioxus, `nativeview-ui`, or `serde_json` dependencies.

Defines:
- `Chart` (`#[derive(NvTable)]`, `nv.chart`, sparse, published)
- `ChartSpec` (`FlatResource`, `CHART_SPEC_CODEC_DESC` generating C++20, Swift 6, Java 11, Dart 3, and TypeScript decoders via `nv codegen abi`)
- `ChartPalette` (`FlatResource`, 14 semantic `Rgba` slots + `--nv-chart-*` CSS custom-property mapping)
- Deterministic pure-Rust nice-tick axis layout (`axes`), Bruls–Huizing–van Wijk nested squarified treemap layout (`treemap`), shared chart geometry (`geometry`), and dual-mode SVG emitter (`svg`: GitHub-safe standalone SVG + CSP-safe CSS-var interactive Web SVG).

## Platform Leaves

- `packages/modules/charts/web` (`nativeview-charts-web`) — `WebTableSystem` with deduplicated CSS variables, nested hover/focus crosshair rules, and 4-polarity SSR style diffing.
- `packages/modules/charts/skia` (`nativeview-charts-skia`) — `SkiaTableSystem` painting all chart kinds natively onto `PluginCanvas` + `PluginPictureCache`.
- `packages/modules/charts/apple` (`NativeViewChartsApple`, `Package.swift`) — Swift 6 native **Swift Charts** leaf (`NvChartModel`, `NvChartLayout`, `NvChartView`, VoiceOver `AXChartDescriptorRepresentable`) consuming generated `NvChartSpec` and `NvChartsTables.Chart`.
- `packages/modules/charts/android` (`io.github.nativeview.modules.charts`) — Zero-AndroidX Java 11 Android library (`ChartModel`, `ChartLayout`, `ChartCanvasView` reusable from classic `View` and Jetpack Compose `Canvas`) consuming generated `NvChartSpec` and `NvChartsTables.Chart`.
- `packages/modules/charts/cxx` (`nv_charts_cxx`) — Header-only C++20 leaf (`nv/charts/chart_model.hpp`: `ChartTable`, `ChartPalette`, zero-copy `std::string_view` visitor & model wrapper) consuming generated `nv_chart_spec.generated.hpp` and `nv_charts_tables.generated.h`.
