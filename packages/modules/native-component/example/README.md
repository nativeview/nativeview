# `nativeview-example-native-component`

Standalone Desktop Skia and Web/WASM dogfood showcase for [`nativeview-native-component`](../README.md) importing a React Native Fabric component spec with `nv codegen import-rn`.

## What It Demonstrates

- **React Native Fabric spec import (`specs/RatingCardNativeComponent.ts`)**:
  - Uses standard `codegenNativeComponent<NativeProps>('RatingCard')` extending `ViewProps` with required string (`title`), defaulted integer/boolean/double/string-enum props (`rating`, `maxRating`, `interactive`, `variant`, `highlightOpacity`), optional `ColorValue` (`accentColor`), and `DirectEventHandler` callbacks (`onRate` with structured payload, `onReset` unit event).
  - `build.rs` runs `nativeview_codegen::import_rn_file` into `$OUT_DIR` so generated Rust bindings stay untracked.
  - The same spec works directly with the CLI: `nv codegen import-rn specs/RatingCardNativeComponent.ts --out /tmp/rating-card` (or `cargo xtask codegen import-rn ...`).
- **Typed `view!` mounting & host factory registration**:
  - Mounts `rating_card::RatingCard` inside `view!` with reactive props, slotted child content, and typed `on_rate: Callback<RatingCardRateEvent>` / `on_reset: Callback<()>` handlers.
  - Registers a Skia painter (`NativeComponentSkiaSystem`) in `src/desktop.rs` and a `<nv-rating-card>` Web Custom Element (`NativeComponentWebSystem`) in `src/web_mount.rs` decoding the `NvBinValue` props map and emitting `onRate` / `onReset` events back to Rust.
  - Mounts an unregistered `LegacyUnregisteredBanner` node alongside `RatingCard` to show the shared magenta placeholder (`placeholder_label`).
- **Per-host factory tests**:
  - The same `RatingCard` component name, `NvBinValue` prop keys, and `onRate`/`onReset` event payloads are exercised in host factory suites across Apple AppKit (`../apple/Tests/behavior.mm`), GTK4 (`../gtk/tests/behavior.cpp`), Qt 6 (`../qt/tests/behavior.cpp`), portable C++ (`../cxx/tests/behavior.cpp`), Android Views (`../android/src/test/kotlin/`), Jetpack Compose (`../compose/src/test/kotlin/`), Dart (`../dart/test/registry_test.dart`), and Flutter (`../flutter/test/overlay_test.dart`).

## Running Locally

```bash
# Generate bindings directly with the CLI into a temporary folder
cargo xtask codegen import-rn packages/modules/native-component/example/specs/RatingCardNativeComponent.ts --out /tmp/rating-card-import

# Launch interactive Desktop Skia window
CARGO_TARGET_DIR=$PWD/target cargo run --manifest-path packages/modules/native-component/example/Cargo.toml

# Run headless CPU-Skia smoke verification or capture a PNG screenshot
CARGO_TARGET_DIR=$PWD/target cargo run --manifest-path packages/modules/native-component/example/Cargo.toml -- --headless-smoke
CARGO_TARGET_DIR=$PWD/target cargo run --manifest-path packages/modules/native-component/example/Cargo.toml -- --screenshot /tmp/native-component-showcase.png

# Run native headless, SSR, and CPU-Skia tests
CARGO_TARGET_DIR=$PWD/target cargo test --manifest-path packages/modules/native-component/example/Cargo.toml

# Run live headless-Chrome Web/WASM tests
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  CARGO_TARGET_DIR=$PWD/target cargo test --manifest-path packages/modules/native-component/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser

# Run the standalone Flutter showcase analyzer and widget tests
(cd packages/modules/native-component/example/flutter && flutter pub get && flutter analyze && flutter test)

# Run the standalone zero-AndroidX Android Views showcase Robolectric tests and debug APK build
./scripts/test-android.sh --max-workers=2 --no-daemon \
  :nativeview-native-component-example-android:testDebugUnitTest \
  :nativeview-native-component-example-android:assembleDebug

# Run the standalone macOS AppKit, Qt 6 Widgets, and GTK 4 CMake showcases
(cd packages/modules/native-component/example/macos && cmake -S . -B build && cmake --build build -j4 && ctest --test-dir build --output-on-failure)
(cd packages/modules/native-component/example/qt && cmake -S . -B build && cmake --build build -j4 && ctest --test-dir build --output-on-failure)
(cd packages/modules/native-component/example/gtk && cmake -S . -B build && cmake --build build -j4 && ctest --test-dir build --output-on-failure)
```
