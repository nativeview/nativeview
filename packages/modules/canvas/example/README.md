# `nativeview-example-canvas-showcase`

Standalone interactive vector canvas showcase colocated inside `packages/modules/canvas/example/`, built on `nativeview-view` (`view!`), `nativeview-ui`, and `nativeview-canvas` (`DrawListRecorder`, `Canvas`, `CanvasPainter`, `paint_sparkline`, and `parity::paint_canonical_parity_96x96`).

## What It Exercises

- **All canonical `nv.canvas` vector primitives**: `clear`, `fill_rect`, `fill_rounded_rect`, `fill_circle`, `stroke_line`, `stroke_polyline` (both multi-segment curves and 1-point round dots), `clip_rect` / `restore_clip`, and `paint_sparkline`.
- **4 interactive scenes**:
  - `Primitives` — full vector primitive gallery with translucent compositing and optional spotlight clip mask.
  - `Telemetry` — live `paint_sparkline` waveform driven by the animated phase counter and zoom factor.
  - `Clip Stack` — nested concentric `clip_rect` / `restore_clip` apertures verifying strict clip unwind and post-restore painting.
  - `Parity 96x96` — single-source 12-op cross-host parity scene (`nativeview_canvas::parity::paint_canonical_parity_96x96`).
- **Interactive controls**: scene switcher, 3 palettes (`Ocean`, `Sunset`, `Forest`), `Clip Mask` toggle, `Zoom` (`75%` / `100%` / `125%`), and `Step Frame (+1)` bumping ephemeral `DrawList` updates and `Canvas::generation`.
- **Desktop Skia, Web Canvas2D, macOS SwiftUI, and Flutter targets**:
  - Desktop Skia binary (`canvas-showcase`): runs an interactive Skia desktop window via `nativeview-backend-skia-desktop` + `CanvasSkiaSystem`, or verifies every scene headlessly via `--headless-smoke` (with optional `--screenshot <path>`).
  - Web WASM (`--features web`): mounts `WebBackend` + `CanvasWebSystem` into [`web/index.html`](./web/index.html).
  - macOS SwiftUI (`macos/`): standalone SwiftPM package rendering live `nv.canvas` scenes via `NvCanvasPaintComponent` (`NativeViewCanvasSwiftUI`) and CoreGraphics (`NativeViewCanvasAppleCore`) inside `NvSceneCanvasView`.
  - Flutter (`flutter/`): standalone Flutter package rendering live `nv.canvas` scenes via `NvCanvasTablePainter` (`nativeview_canvas_flutter`) inside `NvScenePainter`.

## Build, Run & Verify

```bash
# Rust tests (Skia raster pixel verification across all 4 scenes + ephemeral generation bumps)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/canvas/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/canvas/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Headless Skia smoke test (renders every interactive scene & verifies non-blank pixel diffs)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/canvas/example/Cargo.toml -- --headless-smoke

# Interactive Skia desktop window
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/canvas/example/Cargo.toml

# Web / wasm32-unknown-unknown compile check (WebBackend + CanvasWebSystem)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo check --manifest-path packages/modules/canvas/example/Cargo.toml --target wasm32-unknown-unknown --features web

# Build browser WASM bundle for web/index.html
(cd packages/modules/canvas/example && wasm-pack build --target web --out-dir web/pkg -- --features web)

# Live headless-Chrome wasm-bindgen-test browser mount & Canvas2D verification
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/canvas/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Apple macOS SwiftUI Showcase (`macos/`)

Standalone SwiftPM package (`packages/modules/canvas/example/macos/`) mounting `NvCanvasPaintComponent` (`NativeViewCanvasSwiftUI`) inside `NvSceneCanvasView` with controls for all 4 scenes (`Primitives`, `Telemetry`, `Clip Stack`, `Parity 96x96`), 3 palettes, `Zoom`, `Wash Opacity`, `Clip Mask`, `Step Frame`, and live animation.

Run `cargo xtask codegen abi` once in a fresh checkout before building Swift or Dart packages so the gitignored `*.generated.*` ABI headers and table mirrors exist.

```bash
# Build (Swift 6, warnings as errors)
swift build --package-path packages/modules/canvas/example/macos -Xswiftc -warnings-as-errors

# Run macOS SwiftUI showcase window
swift run --package-path packages/modules/canvas/example/macos

# Run encoding, CoreGraphics pixel verification, and state tests
swift test --package-path packages/modules/canvas/example/macos -Xswiftc -warnings-as-errors
```

## Flutter Showcase (`flutter/`)

Standalone Flutter package (`packages/modules/canvas/example/flutter/`) painting live `nv.canvas` scenes through `NvCanvasTablePainter` (`nativeview_canvas_flutter`) and `NvScenePainter`, with controls for all 4 scenes, 3 palettes, `Zoom`, `Wash Opacity`, `Clip Mask`, `Step Frame`, and live animation.

```bash
# Fetch dependencies, analyze, and run widget + rasterization tests
(cd packages/modules/canvas/example/flutter && flutter pub get && flutter analyze && flutter test)

# Generate a platform runner (macOS shown; substitute ios/android/linux/windows/web as needed) and launch
(cd packages/modules/canvas/example/flutter && flutter create --platforms=macos . && flutter run -d macos)
```

## Android Showcase (`android/`)

Standalone Android Views application (`packages/modules/canvas/example/android/`) mounting `NvCanvasAndroidComponent` inside `NvSceneRenderer` (`NvAndroidPaintView`) with flat `nv.res.draw_list` streaming for all 4 scenes (`Primitives`, `Telemetry`, `Clip Stack`, `Parity 96x96`), 3 palettes (`Ocean`, `Sunset`, `Forest`), zoom presets (`75%` / `100%` / `125%`), `Clip Mask`, and generation-bumped frame stepping.

```bash
# Run Robolectric @GraphicsMode(NATIVE) activity & pixel verification tests
./scripts/test-android.sh :nativeview-canvas-example-android:testDebugUnitTest --no-daemon
```
