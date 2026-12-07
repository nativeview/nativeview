# `nativeview-blur` Standalone Showcase Example

Interactive showcase exercising declarative `nv.blur_surface` (`BlurSurface`, all 6 `BlurMaterial` presets, variable `intensity`, optional `tint`, and `STACKING_CONTEXT` isolation) over a vivid layered backdrop with crisp foreground card content across Desktop Skia (`BlurSkiaSystem`) and Web WASM (`BlurWebSystem`).

## Run Desktop Skia Window

```bash
cargo run --manifest-path packages/modules/blur/example/Cargo.toml --bin blur-showcase
```

## Run Headless CPU-Skia Smoke Verification

```bash
cargo run --manifest-path packages/modules/blur/example/Cargo.toml --bin blur-showcase -- --headless-smoke
```

## Run Native Unit & Headless Verification

```bash
cargo test --manifest-path packages/modules/blur/example/Cargo.toml
```

## Run Live Browser (`wasm32`) Verification

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/blur/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Build Web Bundle

```bash
wasm-pack build packages/modules/blur/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/blur/example/web/` with any static HTTP server and open `index.html`.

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
