# `nativeview-blur` Standalone Showcase Examples

Interactive showcases exercising `nv.blur_surface` (`BlurSurface`, all 6 `BlurMaterial` presets, variable `intensity`, optional `tint`, `Circular` vs `Continuous` corner curves, and `STACKING_CONTEXT` isolation) over a layered backdrop with foreground card content across Desktop Skia (`BlurSkiaSystem`), Web WASM (`BlurWebSystem`), Apple macOS and iOS Simulator SwiftUI (`NativeViewBlurSwiftUI`), and Flutter (`nativeview_blur_flutter`).

## Desktop Skia Window

```bash
cargo run --manifest-path packages/modules/blur/example/Cargo.toml --bin blur-showcase
```

### Headless CPU-Skia Smoke Verification

```bash
cargo run --manifest-path packages/modules/blur/example/Cargo.toml --bin blur-showcase -- --headless-smoke
```

### Native Unit & Headless Verification

```bash
cargo test --manifest-path packages/modules/blur/example/Cargo.toml
```

## Web (`wasm32`) Showcase

### Live Browser Verification

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/blur/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

### Build Web Bundle

```bash
wasm-pack build packages/modules/blur/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/blur/example/web/` with any static HTTP server and open `index.html`.

## Apple macOS SwiftUI Showcase (`macos/`)

Standalone SwiftPM package (`packages/modules/blur/example/macos/`) mounting `NvBlurOverlayComponent` (`NativeViewBlurSwiftUI`) and AppKit `NSVisualEffectView` inside `NvSceneCanvasView` with controls for all 6 `NvBlurMaterial` variants, intensity slider, tint presets, and `Circular` vs `Continuous` corner curves.

Note: run `cargo xtask codegen abi` once in a fresh checkout before building Swift or Dart packages so the gitignored `*.generated.*` ABI headers and table mirrors exist.

```bash
# Build (warnings as errors)
swift build --package-path packages/modules/blur/example/macos -Xswiftc -warnings-as-errors

# Run macOS SwiftUI showcase window
swift run --package-path packages/modules/blur/example/macos

# Run SwiftUI overlay & material tests
swift test --package-path packages/modules/blur/example/macos -Xswiftc -warnings-as-errors
```

## Apple iOS Simulator SwiftUI Showcase (`ios/`)

Standalone zero-Xcode-project iOS Simulator `.app` bundle (`packages/modules/blur/example/ios/build-simulator.sh`) reusing `ShowcaseUI` (`BlurShowcaseView`), `NativeViewBlurSwiftUI` (`NvBlurOverlayComponent`), and `NativeViewBlurApple` (`UIBlurEffect` / `UIVisualEffectView`).

```bash
# Build and ad-hoc sign packages/modules/blur/example/ios/build/NvBlurShowcase.app
./packages/modules/blur/example/ios/build-simulator.sh

# Install and launch on a booted iOS Simulator
xcrun simctl install booted packages/modules/blur/example/ios/build/NvBlurShowcase.app
xcrun simctl launch booted io.github.nativeview.blur-showcase
```

## Flutter Showcase (`flutter/`)

Standalone Flutter package (`packages/modules/blur/example/flutter/`) rendering live `NvBlurTableLayerPainter` (`BackdropFilterLayer` via `NvScenePainter`) alongside 6 `BackdropFilter` material tiles, an interactive intensity slider, translucent tint chips, and `Circular` vs `Continuous` corner curves.

```bash
# Fetch dependencies, analyze, and run widget + rasterization tests
(cd packages/modules/blur/example/flutter && flutter pub get && flutter analyze && flutter test)

# Generate a platform runner (macOS shown; substitute ios/android/linux/windows/web as needed) and launch
(cd packages/modules/blur/example/flutter && flutter create --platforms=macos . && flutter run -d macos)
```

## Platform-Native Blur Suites (Skia / Apple / SwiftUI / Dart / Flutter)

`nativeview-blur` ships platform leaves across Skia (`BlurSkiaSystem`), Web (`BlurWebSystem`), Apple AppKit/UIKit (`NSVisualEffectView` / `UIBlurEffect`), SwiftUI (`NvBlurOverlayComponent`), Dart, and Flutter (`BackdropFilterLayer`):

```bash
# Skia backdrop blur leaf
cargo test -p nativeview-blur-skia

# Apple & SwiftUI package suites (macOS)
swift test --package-path packages/modules/blur

# AppKit live blur suite (configure & build hosts/macos-shell first)
cmake -S hosts/macos-shell -B hosts/macos-shell/build -DNV_MODULES=blur
cmake --build hosts/macos-shell/build --target macos_blur_test
ctest --test-dir hosts/macos-shell/build -R macos_blur_test --output-on-failure

# Dart & Flutter BackdropFilter suites
(cd packages/modules/blur/dart && dart test)
(cd packages/modules/blur/flutter && flutter test)
```
