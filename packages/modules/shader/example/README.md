# Shader Showcase Example

Standalone interactive showcase for `nativeview-shader` built with `nativeview-view`, exercising all 5 built-in presets (`MeshGradient`, `AuroraGlow`, `RippleWave`, `NoiseGrain`, `ChromaticGlass`) plus a custom multi-target `ShaderSource` (`SkSL`, `GLSL ES 3.00`, `WGSL`, `MSL`), typed `ShaderUniforms` palettes, `iTime` stepping/animation, and `CornerCurve::Continuous` rounded clipping.

## Desktop (Skia)

```bash
cd packages/modules/shader/example
cargo run --bin shader-showcase
```

Headless CPU verification across all 6 modes (5 presets + custom SkSL):

```bash
cargo run --bin shader-showcase -- --headless-smoke
```

Write a headless PNG screenshot:

```bash
cargo run --bin shader-showcase -- --screenshot /tmp/shader-showcase.png
```

## Web (`wasm32`, WebGL2 / Canvas2D)

### Live Headless Chrome WebGL2 Verification

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/shader/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

### Build Check

```bash
cd packages/modules/shader/example
cargo check --target wasm32-unknown-unknown --lib --features web
```

Serve `web/index.html` after building the `wasm-bindgen` package into `web/pkg/`.

## Apple macOS SwiftUI Showcase (`macos/`)

Standalone SwiftPM package (`packages/modules/shader/example/macos/`) driving `NvShaderSwiftUIPaintComponent` (`NativeViewShaderSwiftUI`) and `NvShaderMetalRenderer` (`NativeViewShaderApple`) inside `NvSceneCanvasView` with controls for all 5 built-in presets (`MeshGradient`, `AuroraGlow`, `RippleWave`, `NoiseGrain`, `ChromaticGlass`), a custom Metal Shading Language fragment shader (`CustomPlasma`), color palettes (`Oceanic`, `Sunset`, `Emerald`), `iTime` stepping and reset, animate/pause controls, rounded clipping, and a live Metal capability and uniform readout.

Run `cargo xtask codegen abi` once in a fresh checkout before building Swift or Dart packages so the gitignored `*.generated.*` ABI headers and table mirrors exist.

```bash
# Build (Swift 6, warnings as errors)
swift build --package-path packages/modules/shader/example/macos -Xswiftc -warnings-as-errors

# Run macOS SwiftUI showcase window
swift run --package-path packages/modules/shader/example/macos

# Run Metal GPU & SwiftUI showcase tests
swift test --package-path packages/modules/shader/example/macos -Xswiftc -warnings-as-errors
```

## Flutter Showcase (`flutter/`)

Standalone Flutter package (`packages/modules/shader/example/flutter/`) rendering `NvShaderTablePainter` via `NvScenePainter` across all 5 built-in presets, curated palettes (`Oceanic`, `Sunset`, `Emerald`), `iTime` stepping and reset, animate/pause controls, rounded corner clipping, and a live `NvShaderUniformsView` readout.

```bash
# Fetch dependencies, analyze, and run widget + rasterization tests
(cd packages/modules/shader/example/flutter && flutter pub get && flutter analyze && flutter test)

# Generate a platform runner (macOS shown; substitute ios/android/linux/windows/web as needed) and launch
(cd packages/modules/shader/example/flutter && flutter create --platforms=macos . && flutter run -d macos)
```

## Android Showcase (`android/`)

Standalone Android Views application (`packages/modules/shader/example/android/`) mounting `NvShaderAndroidComponent` inside `NvSceneRenderer` with controls for all 5 built-in presets (`MeshGradient`, `AuroraGlow`, `RippleWave`, `NoiseGrain`, `ChromaticGlass`), palettes (`Oceanic`, `Sunset`, `Emerald`), `iTime` stepping (`+0.25s`, reset), animate/pause toggles, and rounded clipping (`Continuous` / `Circular`). On API 33+ hardware canvases it compiles AGSL via `android.graphics.RuntimeShader` and falls back to the CPU preset bitmap cache otherwise.

```bash
# Run Robolectric @GraphicsMode(NATIVE) activity & pixel verification tests
./scripts/test-android.sh :nativeview-shader-example-android:testDebugUnitTest --no-daemon
```

## Qt 6 Widgets Showcase (`qt/`)

Standalone CMake C++20 showcase (`packages/modules/shader/example/qt/`) driving `nv::shader_qt::QtShaderPaintComponent` inside a custom `QWidget::paintEvent` using shared scene and uniform builders in [`scenes.hpp`](./scenes.hpp). Supports all 5 built-in presets (`MeshGradient`, `AuroraGlow`, `RippleWave`, `NoiseGrain`, `ChromaticGlass`), 3 palettes (`Oceanic`, `Sunset`, `Emerald`), `iTime` stepping (`+0.25s`, `Reset`), `Animate` toggle, `Clip to Bounds` with `Circular` / `Continuous` corner curves, and a live surface cache readout with memory-pressure trimming.

Run `cargo xtask codegen abi` once in a fresh checkout before configuring CMake so the gitignored `*.generated.*` headers exist.

```bash
# Configure, build (-Wall -Wextra -Werror), and run offscreen self-test
cmake -S packages/modules/shader/example/qt -B /tmp/nv-qt-shader-build -G Ninja
cmake --build /tmp/nv-qt-shader-build
ctest --test-dir /tmp/nv-qt-shader-build --output-on-failure

# Launch interactive Qt 6 Widgets window
/tmp/nv-qt-shader-build/shader_qt_showcase
```

## GTK4 Showcase (`gtk/`)

Standalone CMake C++20 showcase (`packages/modules/shader/example/gtk/`) driving `nv::shader_gtk::GtkShaderPaintComponent` inside a `GtkDrawingArea` using shared [`scenes.hpp`](./scenes.hpp). Supports all 5 built-in presets, 3 palettes, `iTime` stepping/reset, `Animate` toggle, `Clip to Bounds` + `Circular` / `Continuous` corner curves, and live cache count / memory-pressure trimming.

```bash
# Configure, build (-Wall -Wextra -Werror), and run Cairo offscreen self-test
cmake -S packages/modules/shader/example/gtk -B /tmp/nv-gtk-shader-build -G Ninja
cmake --build /tmp/nv-gtk-shader-build
ctest --test-dir /tmp/nv-gtk-shader-build --output-on-failure

# Launch interactive GTK4 window
/tmp/nv-gtk-shader-build/shader_gtk_showcase
```

## Tests

```bash
cd packages/modules/shader/example
cargo test
```
