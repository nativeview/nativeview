# `nativeview-example-charts-showcase`

Standalone interactive charts showcase colocated inside `packages/modules/charts/example/`, built on `nativeview-view` (`view!`), `nativeview-ui`, and `nativeview-charts` (`Chart`, `ChartSpec`, `ChartKind`, `ChartPalette`, `AxisScale`, `AxisFormat`, `ChartSeries`, `ChartReferenceLine`, `ChartTreemapGroup`, and `ChartHeatmapCell`).

## What It Exercises

- **All 7 `ChartKind` visualizations**:
  - `Bar` — grouped two-series bar chart with reference threshold line, gridlines, and legend.
  - `StackedBar` — three-series stacked bar chart with threshold marker and axis titles.
  - `Line` — multi-series polyline chart (solid + dashed) spanning two orders of magnitude to highlight `Linear` vs `Log10` scaling.
  - `Area` — filled multi-series area chart with translucent fill and target reference line.
  - `Sparkline` — compact inline trendline series without axes or chrome.
  - `Treemap` — two-level nested squarified treemap with grouped tiles, detail captions, and diagonal hatching.
  - `Heatmap` — 2D intensity matrix with row/column labels and per-cell annotations.
- **Interactive controls**: chart kind switcher, `Scale: Linear / Log10` Y-axis scale toggle, 3 palette presets (`Dark`, `Light`, `Ocean`) that update `Chart::palette` without rebuilding `Chart::spec`, and deterministic live dataset updates (`Update Data`) with header telemetry badges showing active chart kind, axis scale, datum count, and palette.
- **Desktop Skia, Web SVG, macOS SwiftUI, Flutter, Qt 6 Widgets, and GTK4 targets**:
  - Desktop Skia binary (`charts-showcase`): launches an interactive Skia desktop window via `nativeview-backend-skia-desktop` + `ChartSkiaSystem`, or verifies cropped `<Chart>` interior pixels headlessly via `--headless-smoke` (with optional `--screenshot <path>`).
  - Web WASM (`--features web`): mounts `WebBackend` + `ChartWebSystem` into [`web/index.html`](./web/index.html).
  - macOS SwiftUI (`macos/`): standalone SwiftPM package rendering live `nv.chart` scenes via `NvChartPaintComponent` (`NativeViewChartsSwiftUI`) inside `NvSceneCanvasView` and `NvChartView` (`NativeViewChartsApple`).
  - Flutter (`flutter/`): standalone web-safe Flutter package rendering live `nv.chart` scenes via `NvChartTablePainter` (`nativeview_charts_flutter`) inside `NvScenePainter`.
  - Qt 6 Widgets (`qt/`): standalone CMake C++20 app painting flat `nv.res.chart_spec` payloads via `nv::charts_qt::paint_chart` (`QPainter`) and shared [`scenes.hpp`](./scenes.hpp).
  - GTK4 (`gtk/`): standalone CMake C++20 app painting flat `nv.res.chart_spec` payloads via `nv::charts_gtk::render_chart_to_cairo` (Cairo + Pango) and shared [`scenes.hpp`](./scenes.hpp).

## Build, Run & Verify

```bash
# Rust tests (cropped Skia interior pixel verification across all 7 chart kinds, Log10 scale, palettes, and data updates)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/charts/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/charts/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Headless Skia smoke test (verifies bare-backend non-vacuity, all 7 kinds, Log10 toggle, palette switch, and data update)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/charts/example/Cargo.toml -- --headless-smoke

# Interactive Skia desktop window
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/charts/example/Cargo.toml

# Web / wasm32-unknown-unknown compile & clippy check (WebBackend + ChartWebSystem)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/charts/example/Cargo.toml --target wasm32-unknown-unknown --features web --no-deps --all-targets -- -D warnings

# Build browser WASM bundle for web/index.html
(cd packages/modules/charts/example && wasm-pack build --target web --out-dir web/pkg -- --features web)

# Live headless-Chrome wasm-bindgen-test browser mount & inline <svg> DOM verification
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/charts/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Apple macOS SwiftUI Showcase (`macos/`)

Standalone SwiftPM package (`packages/modules/charts/example/macos/`) mounting `NvChartPaintComponent` (`NativeViewChartsSwiftUI`) inside `NvSceneCanvasView` alongside a `Swift Charts` (`NvChartView`, `NativeViewChartsApple`) renderer toggle, with controls for all 7 chart kinds (`Line`, `Area`, `Bar`, `StackedBar`, `Sparkline`, `Treemap`, `Heatmap`), 3 palettes (`Dark`, `Light`, `Ocean`), `Linear` / `Log10` Y-axis scaling, and deterministic `Update Data` / `Reset`.

Run `cargo xtask codegen abi` once in a fresh checkout before building Swift or Dart packages so the gitignored `*.generated.*` ABI headers and table mirrors exist.

```bash
# Build (Swift 6, warnings as errors)
swift build --package-path packages/modules/charts/example/macos -Xswiftc -warnings-as-errors

# Run macOS SwiftUI showcase window
swift run --package-path packages/modules/charts/example/macos

# Run encoding, offscreen pixel verification, and state tests
swift test --package-path packages/modules/charts/example/macos -Xswiftc -warnings-as-errors
```

## Flutter Showcase (`flutter/`)

Standalone web-safe Flutter package (`packages/modules/charts/example/flutter/`, zero `dart:ffi` / `dart:io` imports) painting live `nv.chart` scenes through `NvChartTablePainter` (`nativeview_charts_flutter`) and `NvScenePainter` (`package:nativeview_flutter/web.dart`), with controls for all 7 chart kinds, 3 palettes (`Dark`, `Light`, `Ocean`), `Linear` / `Log10` Y-axis scaling, and deterministic `Update Data` / `Reset`.

```bash
# Fetch dependencies, analyze, and run widget + rasterization tests
(cd packages/modules/charts/example/flutter && flutter pub get && flutter analyze && flutter test)

# Generate a platform runner (macOS shown; substitute web/ios/android/linux/windows as needed) and launch
(cd packages/modules/charts/example/flutter && flutter create --platforms=macos . && flutter run -d macos)
```

## Qt 6 Widgets Showcase (`qt/`)

Standalone CMake C++20 showcase (`packages/modules/charts/example/qt/`) painting flat `nv.res.chart_spec` payloads built by [`scenes.hpp`](./scenes.hpp) via `nv::charts_qt::paint_chart` inside a custom `QWidget::paintEvent`. Supports all 7 `ChartKind`s (`Line`, `Area`, `Bar`, `StackedBar`, `Sparkline`, `Treemap`, `Heatmap`), `Linear` / `Log10` Y-axis scaling (disabled on non-Cartesian kinds), 3 palette presets (`Dark`, `Light`, `Ocean`), and deterministic live data updates.

Run `cargo xtask codegen abi` once in a fresh checkout before configuring CMake so the gitignored `*.generated.*` headers exist.

```bash
# Configure, build (-Wall -Wextra -Werror), and run offscreen self-test
cmake -S packages/modules/charts/example/qt -B /tmp/nv-charts-showcase-qt -G Ninja
cmake --build /tmp/nv-charts-showcase-qt
ctest --test-dir /tmp/nv-charts-showcase-qt --output-on-failure

# Launch interactive Qt 6 Widgets window
/tmp/nv-charts-showcase-qt/charts_qt_showcase
```

## GTK4 Showcase (`gtk/`)

Standalone CMake C++20 showcase (`packages/modules/charts/example/gtk/`) painting flat `nv.res.chart_spec` payloads built by [`scenes.hpp`](./scenes.hpp) via `nv::charts_gtk::render_chart_to_cairo` inside a `GtkDrawingArea`. Supports all 7 `ChartKind`s, `Linear` / `Log10` Y-axis scaling (disabled on non-Cartesian kinds), 3 palette presets (`Dark`, `Light`, `Ocean`), and deterministic live data updates.

```bash
# Configure, build (-Wall -Wextra -Werror), and run Cairo offscreen self-test
cmake -S packages/modules/charts/example/gtk -B /tmp/nv-charts-showcase-gtk -G Ninja
cmake --build /tmp/nv-charts-showcase-gtk
ctest --test-dir /tmp/nv-charts-showcase-gtk --output-on-failure

# Launch interactive GTK4 window
/tmp/nv-charts-showcase-gtk/charts_gtk_showcase
```
