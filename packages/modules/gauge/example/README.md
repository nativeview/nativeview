# `nativeview-example-gauge-showcase`

Standalone interactive gauge showcase colocated inside `packages/modules/gauge/example/`, built on `nativeview-view` (`view!`), `nativeview-ui`, and `nativeview-gauge` (`Gauge`, `GaugeStyle`, `GaugeValue`, and `Gauge::normalize`).

## What It Exercises

- **Side-by-side Linear and Circular gauges**:
  - Circular ring gauge (`GaugeStyle::Circular` / `GaugeStyle::CircularCapacity`) displaying progress arc and centered `value_text`.
  - Horizontal bar gauge (`GaugeStyle::Linear` / `GaugeStyle::LinearCapacity`) realizing as a rounded bar on Skia and native `<meter>` on Web.
- **Interactive controls**:
  - Value stepping (`0%`, `25%`, `50%`, `75%`, `100%`).
  - Range preset toggle between `0..100` (percentage) and `-20..120` (custom thermal bounds in `°C`) with live formatted `value_text` and accessible `label`.
  - Tint presets (`Ocean`, `Emerald`, `Amber`, and `Inherited` with `tint: None` inheriting ancestor `Typography::color`).
  - Capacity variant toggle (`Standard` vs `Capacity`).
- **Desktop Skia, Web DOM, macOS SwiftUI, Flutter, Qt 6 Widgets, and GTK4 targets**:
  - Desktop Skia binary (`gauge-showcase`): launches an interactive Skia desktop window via `nativeview-backend-skia-desktop` + `GaugeSkiaSystem`, or verifies cropped linear and circular gauge pixels headlessly via `--headless-smoke` (with optional `--screenshot <path>`).
  - Web WASM (`--features web`): mounts `WebBackend` + `GaugeWebSystem` into [`web/index.html`](./web/index.html).
  - macOS SwiftUI (`macos/`): standalone SwiftPM package rendering live `nv.gauge` controls via `NvGaugePaintComponent` (`NativeViewGaugeSwiftUI`) inside `NvSceneCanvasView` and `NvGaugeView` (`NativeViewGaugeApple`).
  - Flutter (`flutter/`): standalone web-safe Flutter package rendering live `nv.gauge` controls via `NvGaugeTablePainter` (`nativeview_gauge_flutter`) inside `NvScenePainter`.
  - Qt 6 Widgets (`qt/`): standalone CMake C++20 app painting side-by-side linear and circular gauges via `nv::gauge_qt::paint_gauge` (`QPainter`) and shared [`scenes.hpp`](./scenes.hpp).
  - GTK4 (`gtk/`): standalone CMake C++20 app painting side-by-side linear and circular gauges via `nv::gauge_gtk::render_gauge_to_cairo` (Cairo + Pango) and shared [`scenes.hpp`](./scenes.hpp).

## Build, Run & Verify

```bash
# Rust tests (cropped Skia linear & circular pixel fill verification across 0%/50%/100%, tints, and inherited color)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/gauge/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/gauge/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Headless Skia smoke test (verifies bare-backend non-vacuity, 0%/50%/100% fill-region pixels, Amber tint & inherited gold channels, thermal -20..120 range switch, and Capacity style toggle)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/gauge/example/Cargo.toml -- --headless-smoke

# Interactive Skia desktop window
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/gauge/example/Cargo.toml

# Web / wasm32-unknown-unknown compile & clippy check (WebBackend + GaugeWebSystem)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/gauge/example/Cargo.toml --target wasm32-unknown-unknown --features web --no-deps --all-targets -- -D warnings

# Build browser WASM bundle for web/index.html
(cd packages/modules/gauge/example && wasm-pack build --target web --out-dir web/pkg -- --features web)

# Live headless-Chrome wasm-bindgen-test browser mount & <meter>/SVG ring DOM verification
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/gauge/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Apple macOS SwiftUI Showcase (`macos/`)

Standalone SwiftPM package (`packages/modules/gauge/example/macos/`) mounting `NvGaugePaintComponent` (`NativeViewGaugeSwiftUI`) inside `NvSceneCanvasView` alongside a `SwiftUI Gauge` (`NvGaugeView`, `NativeViewGaugeApple`) renderer toggle, with controls for all 4 gauge styles (`Circular`, `CircularCapacity`, `Linear`, `LinearCapacity`), value stepping (`0%`–`100%`), custom range (`0..100` % and `-20..120` °C), and explicit (`Ocean`, `Emerald`, `Amber`) vs `Inherited` tint.

Run `cargo xtask codegen abi` once in a fresh checkout before building Swift or Dart packages so the gitignored `*.generated.*` ABI headers and table mirrors exist.

```bash
# Build (Swift 6, warnings as errors)
swift build --package-path packages/modules/gauge/example/macos -Xswiftc -warnings-as-errors

# Run macOS SwiftUI showcase window
swift run --package-path packages/modules/gauge/example/macos

# Run domain normalization, offscreen pixel verification, and state tests
swift test --package-path packages/modules/gauge/example/macos -Xswiftc -warnings-as-errors
```

## Flutter Showcase (`flutter/`)

Standalone web-safe Flutter package (`packages/modules/gauge/example/flutter/`, zero `dart:ffi` / `dart:io` imports) painting live `nv.gauge` controls through `NvGaugeTablePainter` (`nativeview_gauge_flutter`) and `NvScenePainter` (`package:nativeview_flutter/web.dart`), with controls for all 4 gauge styles (`Circular`, `CircularCapacity`, `Linear`, `LinearCapacity`), value stepping (`0%`–`100%`), custom range (`0..100` % and `-20..120` °C), and explicit vs `Inherited` tint.

```bash
# Fetch dependencies, analyze, and run widget + rasterization tests
(cd packages/modules/gauge/example/flutter && flutter pub get && flutter analyze && flutter test)

# Generate a platform runner (macOS shown; substitute web/ios/android/linux/windows as needed) and launch
(cd packages/modules/gauge/example/flutter && flutter create --platforms=macos . && flutter run -d macos)
```

## Qt 6 Widgets Showcase (`qt/`)

Standalone CMake C++20 showcase (`packages/modules/gauge/example/qt/`) rendering side-by-side circular and linear gauges via `nv::gauge_qt::paint_gauge` inside a custom `QWidget::paintEvent`. Supports `0%`–`100%` value stepping, `0..100 (%)` vs `-20..120 (°C)` bounds, `Linear`/`LinearCapacity` and `Circular`/`CircularCapacity` styles, and explicit (`Ocean`, `Emerald`, `Amber`) vs `Inherited` foreground tint.

Run `cargo xtask codegen abi` once in a fresh checkout before configuring CMake so the gitignored `*.generated.*` headers exist.

```bash
# Configure, build (-Wall -Wextra -Werror), and run offscreen self-test
cmake -S packages/modules/gauge/example/qt -B /tmp/nv-gauge-showcase-qt -G Ninja
cmake --build /tmp/nv-gauge-showcase-qt
ctest --test-dir /tmp/nv-gauge-showcase-qt --output-on-failure

# Launch interactive Qt 6 Widgets window
/tmp/nv-gauge-showcase-qt/gauge_qt_showcase
```

## GTK4 Showcase (`gtk/`)

Standalone CMake C++20 showcase (`packages/modules/gauge/example/gtk/`) rendering side-by-side circular and linear gauges via `nv::gauge_gtk::render_gauge_to_cairo` inside a `GtkDrawingArea`. Supports `0%`–`100%` value stepping, `0..100 (%)` vs `-20..120 (°C)` bounds, `Linear`/`LinearCapacity` and `Circular`/`CircularCapacity` styles, and explicit vs `Inherited` foreground tint.

```bash
# Configure, build (-Wall -Wextra -Werror), and run Cairo offscreen self-test
cmake -S packages/modules/gauge/example/gtk -B /tmp/nv-gauge-showcase-gtk -G Ninja
cmake --build /tmp/nv-gauge-showcase-gtk
ctest --test-dir /tmp/nv-gauge-showcase-gtk --output-on-failure

# Launch interactive GTK4 window
/tmp/nv-gauge-showcase-gtk/gauge_gtk_showcase
```
