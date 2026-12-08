# `nativeview-tv` Standalone Showcase Examples

Interactive 10-foot showcases exercising `nativeview-tv` (`SpatialFocusEngine`, per-group LRU focus memory, modal focus trap, `TvOverscanInsets`, `map_web_tv_key`, `GamepadRepeater`, and Android TV `NvTvInputBridge` / `NvTvEventRingWire`) across Desktop Skia, Web/WASM (`WebTvController`), and Android TV (`LEANBACK_LAUNCHER`):

## Desktop Skia (Rust)

```bash
cargo run --manifest-path packages/modules/tv/example/Cargo.toml
cargo run --manifest-path packages/modules/tv/example/Cargo.toml -- --headless-smoke
cargo test --manifest-path packages/modules/tv/example/Cargo.toml
```

## Web / WASM (`nativeview-tv-web`)

Run live headless-Chrome browser verification:

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/tv/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

Build the standalone Web bundle:

```bash
wasm-pack build packages/modules/tv/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/tv/example/web/` with any static HTTP server and open `index.html`.

## Android TV (`android/`)

Standalone zero-AndroidX Android TV (`LEANBACK_LAUNCHER`) application in `packages/modules/tv/example/android/` depending on `nativeview-tv-android` (`NvTvInputBridge`, `NvTvKeyMapper`, `NvTvEventRingWire`, `NvTvOverscanInsets`). Routes real hardware D-Pad, Select/Gamepad-A, Back/Gamepad-B, Media Play/Pause, Menu, and Channel +/- `KeyEvent`s across 3 shelves, a modal focus trap, and title-safe overscan guides.

```bash
# Run Robolectric unit tests and assemble the debug APK via the unified Android harness
./scripts/test-android.sh :nativeview-tv-example-android:testDebugUnitTest :nativeview-tv-example-android:assembleDebug

# Or run directly inside the standalone project
./gradlew -p packages/modules/tv/example/android testDebugUnitTest assembleDebug --no-daemon

# Install on an Android TV emulator or connected device
adb install -r packages/modules/tv/example/android/build/outputs/apk/debug/nativeview-tv-example-android-debug.apk
```
