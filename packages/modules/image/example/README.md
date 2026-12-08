# `nativeview-example-image-showcase`

Standalone interactive image showcase colocated inside `packages/modules/image/example/`, built on `nativeview-view` (`view!`), `nativeview-ui` (`Image`), and `nativeview-image` (`ImageFit`, `ImageSampling`, `ImageSrc`, `encode_rgba_png`).

## What It Exercises

- **4 deterministic offline PNG presets** (generated via `nativeview_image::encode_rgba_png` as `data:image/png;base64,...` URIs under `SYNC_INLINE_DECODE_MAX_BYTES`):
  - `Landscape 2:1` (`64x32`) — four-quadrant color bands with outer coral/violet edge stripes and center crosshair.
  - `Portrait 1:2` (`32x64`) — tall jewel-tone vertical bars with top/bottom accent caps.
  - `8x8 Sprite` (`8x8`) — high-contrast pixel-art gem highlighting `ImageSampling::Nearest` vs `Linear` / `High`.
  - `Alpha Badge` (`32x32`) — RGBA diamond with transparent corners exercising alpha compositing and `Image::tint`.
- **All 5 `ImageFit` modes** (`Cover`, `Contain`, `Fill`, `None`, `ScaleDown`) on both the primary viewport and a 5-card live comparison strip.
- **All 4 `ImageSampling` modes** (`Auto`, `Nearest`, `Linear`, `High`), emitting `image-rendering: pixelated` strictly for `Nearest` on Web and resolving Skia filter/mipmap/cubic options on Desktop.
- **Tint presets** (`Original`, `Cyan`, `Amber`, `Rose`), **stage shapes** (`240x150`, `180x180`, `130x190`, `48x48` where `ScaleDown` diverges from `None`), dynamic `alt` text, and a rounded-corner clip toggle (`0px` vs `18px`).
- **Desktop Skia and Web `<img>` targets**:
  - Desktop Skia binary (`image-showcase`): opens an interactive desktop window with `ImageSkiaSystem`, or runs deterministic CPU-Skia pixel verification via `--headless-smoke` (with optional `--screenshot <path>`).
  - Web WASM (`--features web`): mounts `WebBackend` + `ImageWebSystem` into [`web/index.html`](./web/index.html) via `start_image_showcase("app")`.

## Build, Run & Verify

```bash
# Rust tests (PNG round-trip, placement math, and cropped Skia pixel verification across presets, fits, sampling, tints, and rounded clipping)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/image/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/image/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Headless Skia smoke test (with optional --screenshot <path>)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/image/example/Cargo.toml -- --headless-smoke

# Interactive Skia desktop window
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/image/example/Cargo.toml

# Web / wasm32-unknown-unknown clippy check (WebBackend + ImageWebSystem)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/image/example/Cargo.toml --target wasm32-unknown-unknown --features web --no-deps --all-targets -- -D warnings

# Build browser WASM bundle for web/index.html
(cd packages/modules/image/example && wasm-pack build --target web --out-dir web/pkg -- --features web)

# Live headless-Chrome wasm-bindgen-test verification (<img src/alt>, object-fit, image-rendering: pixelated, border-radius)
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/image/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Standalone Qt 6 Widgets & GTK4 Showcases (`qt/`, `gtk/`)

Both C++20 showcases share [`scenes.hpp`](./scenes.hpp) (procedural PNG generation for all 4 presets, 5 `ImageFit` modes, 4 `ImageSampling` modes, 4 tints, 4 stage shapes, rounded clipping, and shared pixel verification) and exercise `nv::image_qt` (`NvQtImageCache`, `paint_image`, `tinted_image`, `make_image_paint_component`) and `nv::image_gtk` (`GtkTextureLruCache`, `tint_texture`, `make_image_component`, `GtkPicture`).

```bash
# Qt 6 Widgets configure, build, and headless pixel self-test
cmake -S packages/modules/image/example/qt -B /tmp/nv-image-qt-build -DCMAKE_BUILD_TYPE=Release
cmake --build /tmp/nv-image-qt-build --parallel
ctest --test-dir /tmp/nv-image-qt-build --output-on-failure

# GTK4 configure, build, and headless pixel self-test (normal and display-less)
cmake -S packages/modules/image/example/gtk -B /tmp/nv-image-gtk-build -DCMAKE_BUILD_TYPE=Release
cmake --build /tmp/nv-image-gtk-build --parallel
ctest --test-dir /tmp/nv-image-gtk-build --output-on-failure
GDK_BACKEND=none /tmp/nv-image-gtk-build/image_gtk_showcase --self-test
```

## Standalone Web-Safe Flutter Showcase (`flutter/`)

Uses `nativeview_image_flutter` (`NvImageTablePainter`, `NvSceneImageCache`, `NvImagePlacement`, `ImageTable`) with zero `dart:io` or `dart:ffi` imports in `lib/`.

```bash
cd packages/modules/image/example/flutter
flutter pub get
flutter analyze
flutter test
```

## Standalone macOS SwiftUI Showcase (`macos/`)

Swift 6 strict-concurrency package built on `NativeViewImageSwiftUI` (`NvImagePaintComponent`, `NvImageCache`), `NativeViewImageApple` (`NvImageSource`, `NvImageTables`), and `NativeViewSwiftUI` (`NvSceneCanvasView`).

```bash
cd packages/modules/image/example/macos
swift build
swift test
swift run ImageShowcaseApp
```

## Standalone Android Views Showcase (`android/`)

Zero-AndroidX Android Views showcase hosting `NvImageAndroidComponent` + `NvBitmapCache` inside `NvSceneRenderer`, verified on JVM with Robolectric `@GraphicsMode(NATIVE)`.

```bash
./scripts/test-android.sh --max-workers=2 --no-daemon :nativeview-image-example-android:testDebugUnitTest
./gradlew -p packages/modules/image/example/android assembleDebug
```
