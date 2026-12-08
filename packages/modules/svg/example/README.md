# `nativeview-example-svg-showcase`

Standalone interactive vector SVG showcase colocated inside `packages/modules/svg/example/`, built on `nativeview-view` (`view!`), `nativeview-ui`, and `nativeview-svg` (`Svg`, `SvgPicture`, `VectorShape`, `FillRule`, `Paint::CurrentColor`, `StrokeCap`/`StrokeJoin`, `parse_svg_path_data`, and RTL `mirror_directional`).

## What It Exercises

- **4 interactive vector scenes**:
  - `Icons & Tint` — layered UI icons combining `Paint::CurrentColor` (full + translucent alpha), SVG elliptical arcs, and fixed-color accents proving `Svg::tint` recolors only `currentColor` paints while `Inherited` (`tint = None`) inherits `Typography::color`.
  - `Bezier & FillRules` — side-by-side `FillRule::EvenOdd` (hollow punched ring) vs `FillRule::NonZero` (solid fill), `CubicTo` / `QuadTo` Bezier ribbons, and all `StrokeCap` (`Round` / `Butt` / `Square`) and `StrokeJoin` (`Round` / `Miter` / `Bevel`) variants.
  - `Transforms & Clip` — 2D-rotated geometric compass diamonds, vector lattice, and an `EvenOdd` aperture lens mask scaling smoothly across `viewBox` zoom presets.
  - `RTL Mirroring` — left-weighted asymmetric directional chevron & progress bars with `Svg::mirror_directional = true` verifying live horizontal mirroring when toggling `Direction::Ltr` ↔ `Direction::Rtl`.
- **Interactive controls**: scene switcher, 4 tint modes (`Ocean`, `Sunset`, `Forest`, `Inherited`), `Direction: LTR / RTL` toggle, and `Zoom` (`75%` / `100%` / `125%`).
- **Desktop Skia, Web Inline SVG, macOS SwiftUI, Flutter, Android, Qt 6 Widgets, and GTK4 targets**:
  - Desktop Skia binary (`svg-showcase`): runs an interactive Skia desktop window via `nativeview-backend-skia-desktop` + `SvgSkiaSystem`, or verifies cropped `<Svg>` interior pixels headlessly via `--headless-smoke` (with optional `--screenshot <path>`).
  - Web WASM (`--features web`): mounts `WebBackend` + `SvgWebSystem` into [`web/index.html`](./web/index.html).
  - macOS SwiftUI (`macos/`): standalone SwiftPM package rendering live `nv.svg` scenes via `NvSvgPaintComponent` (`NativeViewSvgSwiftUI`) and CoreGraphics (`NativeViewSvgAppleCore`) inside `NvSceneCanvasView`.
  - Flutter (`flutter/`): standalone Flutter package rendering live `nv.svg` scenes via `NvSvgTablePainter` (`nativeview_svg_flutter`) inside `NvScenePainter`.
  - Android (`android/`): standalone Android Views app mounting `NvSvgAndroidComponent` inside `NvSceneRenderer`.
  - Qt 6 Widgets (`qt/`): standalone CMake C++20 app painting flat `nv.res.svg_picture` payloads directly via `nv::svg_qt::paint_svg` (`QPainter`) and shared [`scenes.hpp`](./scenes.hpp).
  - GTK4 (`gtk/`): standalone CMake C++20 app painting flat `nv.res.svg_picture` payloads directly via `nv::svg_gtk::render_svg_to_cairo` (Cairo) and shared [`scenes.hpp`](./scenes.hpp).

## Build, Run & Verify

```bash
# Rust tests (cropped Skia `<Svg>` interior pixel verification across all 4 scenes, tints, RTL flip, and zoom)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/svg/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/svg/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Headless Skia smoke test (verifies bare-backend non-vacuity, all 4 scenes, tint, and LTR->RTL flip)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/svg/example/Cargo.toml -- --headless-smoke

# Interactive Skia desktop window
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/svg/example/Cargo.toml

# Web / wasm32-unknown-unknown compile & clippy check (WebBackend + SvgWebSystem)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/svg/example/Cargo.toml --target wasm32-unknown-unknown --features web --no-deps --all-targets -- -D warnings

# Build browser WASM bundle for web/index.html
(cd packages/modules/svg/example && wasm-pack build --target web --out-dir web/pkg -- --features web)

# Live headless-Chrome wasm-bindgen-test browser mount & inline <svg> DOM verification
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/svg/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Apple macOS SwiftUI Showcase (`macos/`)

Standalone SwiftPM package (`packages/modules/svg/example/macos/`) mounting `NvSvgPaintComponent` (`NativeViewSvgSwiftUI`) inside `NvSceneCanvasView` with controls for all 4 scenes (`Icons & Tint`, `Bezier & FillRules`, `Transforms & Clip`, `RTL Mirroring`), 4 `currentColor` tint presets (`Ocean`, `Sunset`, `Forest`, `Inherited`), `RTL Direction` and `Mirror Directional` toggles, `ViewBox Zoom`, and `Container Fit` modes.

Run `cargo xtask codegen abi` once in a fresh checkout before building Swift or Dart packages so the gitignored `*.generated.*` ABI headers and table mirrors exist.

```bash
# Build (Swift 6, warnings as errors)
swift build --package-path packages/modules/svg/example/macos -Xswiftc -warnings-as-errors

# Run macOS SwiftUI showcase window
swift run --package-path packages/modules/svg/example/macos

# Run encoding, CoreGraphics tint/RTL pixel verification, and snapshot tests
swift test --package-path packages/modules/svg/example/macos -Xswiftc -warnings-as-errors
```

## Flutter Showcase (`flutter/`)

Standalone Flutter package (`packages/modules/svg/example/flutter/`) painting live `nv.svg` scenes through `NvSvgTablePainter` (`nativeview_svg_flutter`) and `NvScenePainter`, with controls for all 4 scenes, 4 `currentColor` tint presets, `RTL Direction` and `Mirror Directional` toggles, `ViewBox Zoom`, and `Container Fit` modes.

```bash
# Fetch dependencies, analyze, and run widget + rasterization tests
(cd packages/modules/svg/example/flutter && flutter pub get && flutter analyze && flutter test)

# Generate a platform runner (macOS shown; substitute ios/android/linux/windows/web as needed) and launch
(cd packages/modules/svg/example/flutter && flutter create --platforms=macos . && flutter run -d macos)
```

## Android Showcase (`android/`)

Standalone Android Views application (`packages/modules/svg/example/android/`) mounting `NvSvgAndroidComponent` inside `NvSceneRenderer` (`NvAndroidPaintView`) with canonical `nv.res.svg_picture` payloads for all 4 scenes (`Icons & Tint`, `Bezier & FillRules`, `Transforms & Clip`, `RTL Mirroring`), 4 `currentColor` tint presets (`Ocean`, `Sunset`, `Forest`, `Inherited` via ancestor `Typography.color`), `Direction: LTR / RTL` and `Mirror Directional` toggles, `ViewBox Zoom`, and `Container Fit` modes.

```bash
# Run Robolectric @GraphicsMode(NATIVE) activity & pixel verification tests
./scripts/test-android.sh :nativeview-svg-example-android:testDebugUnitTest --no-daemon
```

## Qt 6 Widgets Showcase (`qt/`)

Standalone CMake C++20 showcase (`packages/modules/svg/example/qt/`) painting flat `nv.res.svg_picture` payloads encoded by [`scenes.hpp`](./scenes.hpp) via `nv::svg_qt::paint_svg` inside a custom `QWidget::paintEvent`. Supports all 4 scenes (`Icons & Tint`, `Bezier & FillRules`, `Transforms & Clip`, `RTL Mirroring`), 4 tints (`Ocean`, `Sunset`, `Forest`, `Inherited`), `RTL Mirror`, `ViewBox Zoom` (`75%` / `100%` / `125%`), and `Fit` (`Wide` / `Square` / `Letterbox`).

Run `cargo xtask codegen abi` once in a fresh checkout before configuring CMake so the gitignored `*.generated.*` headers exist.

```bash
# Configure, build (-Wall -Wextra -Werror), and run offscreen self-test
cmake -S packages/modules/svg/example/qt -B /tmp/nv-qt-svg-build -G Ninja
cmake --build /tmp/nv-qt-svg-build
ctest --test-dir /tmp/nv-qt-svg-build --output-on-failure

# Launch interactive Qt 6 Widgets window
/tmp/nv-qt-svg-build/svg_qt_showcase
```

## GTK4 Showcase (`gtk/`)

Standalone CMake C++20 showcase (`packages/modules/svg/example/gtk/`) painting flat `nv.res.svg_picture` payloads encoded by [`scenes.hpp`](./scenes.hpp) via `nv::svg_gtk::render_svg_to_cairo` inside a `GtkDrawingArea`. Supports all 4 scenes, 4 tints, `RTL Mirror`, `ViewBox Zoom`, and `Fit` modes.

```bash
# Configure, build (-Wall -Wextra -Werror), and run Cairo offscreen self-test
cmake -S packages/modules/svg/example/gtk -B /tmp/nv-gtk-svg-build -G Ninja
cmake --build /tmp/nv-gtk-svg-build
ctest --test-dir /tmp/nv-gtk-svg-build --output-on-failure

# Launch interactive GTK4 window
/tmp/nv-gtk-svg-build/svg_gtk_showcase
```
