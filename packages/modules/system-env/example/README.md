# `nativeview-system-env` Standalone Showcase Examples

Cross-platform showcases exercising `nativeview-system-env` across Skia desktop (`MemorySystemEnv` Direct-FFI preview), Web/WASM (`WebSystemEnv` reading `matchMedia`, `devicePixelRatio`, `navigator.language`, and `Intl`), Apple macOS & iOS SwiftUI (`NativeViewSystemEnvApple` / `AppleSystemEnvHost`), Android (`nativeview-system-env-android` / `AndroidSystemEnvHost`), Flutter (`nativeview_system_env_dart` / `DartSystemEnvHost` + `SystemEnvSnapshotProvider`), Qt 6 Widgets (`QtSystemEnvHost`), and GTK4 (`GtkSystemEnvHost`):

- Live `RawThemeSnapshot` readout: color scheme, contrast level, reduced motion, reduced transparency, packed RGBA accent color, font scale, and display scale factor (DPR),
- Live `LocaleSnapshot` readout: normalized BCP-47 tag, language, region, LTR/RTL text direction, 12h/24h clock preference, and timezone,
- Interactive simulation/override presets (Light/Dark, High Contrast, Reduced Motion, RTL `ar-EG` / `he-IL`, `ja-JP`, `en-US`, font scale and DPR controls) plus live OS refresh,
- Live retained `theme_changed` and `locale_changed` change-event subscriptions and history log.

## Desktop Skia Window

```bash
cargo run --manifest-path packages/modules/system-env/example/Cargo.toml
```

### Headless Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/system-env/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/system-env/example/Cargo.toml -- --screenshot /tmp/system-env-showcase.png
```

### Native Headless & CPU-Skia Verification

```bash
cargo test --manifest-path packages/modules/system-env/example/Cargo.toml
```

## Web (`wasm32`) Showcase

### Live Browser Verification

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/system-env/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

### Build Web Bundle

```bash
wasm-pack build packages/modules/system-env/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/system-env/example/web/` with any static HTTP server and open `index.html`.

## Apple macOS SwiftUI Showcase (`macos/`)

Standalone SwiftPM package (`packages/modules/system-env/example/macos/`) exercising `AppleSystemEnvHost` (`NativeViewSystemEnvApple`) for live OS `RawThemeSnapshot` and `LocaleSnapshot` queries, retained `theme_changed` / `locale_changed` event observation, interactive theme/locale presets, and font/display scale sliders.

Note: run `cargo xtask codegen abi` once in a fresh checkout before building Swift or Dart packages so the gitignored `*.generated.*` ABI headers and bindings exist.

```bash
# Build (warnings as errors)
swift build --package-path packages/modules/system-env/example/macos -Xswiftc -warnings-as-errors

# Run macOS SwiftUI showcase window
swift run --package-path packages/modules/system-env/example/macos

# Run host and preset tests
swift test --package-path packages/modules/system-env/example/macos -Xswiftc -warnings-as-errors
```

## Apple iOS Simulator Showcase (`ios/`)

Standalone iOS Simulator `.app` bundle (`packages/modules/system-env/example/ios/`) mounting the shared `ShowcaseUI` (`SystemEnvShowcaseView`) over `AppleSystemEnvHost` (`UITraitCollection`, Dynamic Type font scale, reduced motion/transparency, accent color, and `Locale` / `TimeZone` snapshots + retained wire change events).

```bash
# Build NvSystemEnvShowcase.app for iOS Simulator (Swift 6, warnings as errors)
./packages/modules/system-env/example/ios/build-simulator.sh

# Install and launch on a booted iOS Simulator
xcrun simctl install booted packages/modules/system-env/example/ios/build/NvSystemEnvShowcase.app
xcrun simctl launch booted io.github.nativeview.system-env-showcase
```

## Android Showcase (`android/`)

Standalone Android application (`packages/modules/system-env/example/android/`) depending on `nativeview-system-env-android` (`AndroidSystemEnvHost`) and `nativeview-host-java`. Handles live `Configuration` changes (`uiMode`, `locale`, `layoutDirection`, `fontScale`, `density`), interactive theme/locale/scale presets, and generated wire event round-trip verification (`SystemEnvThemeChangedEvent` / `SystemEnvLocaleChangedEvent`).

```bash
# Run Robolectric unit tests and assemble the debug APK
./gradlew -p packages/modules/system-env/example/android testDebugUnitTest assembleDebug --no-daemon

# Install on a running Android emulator or connected device
adb install -r packages/modules/system-env/example/android/build/outputs/apk/debug/nativeview-system-env-showcase-android-debug.apk
```

## Flutter Showcase (`flutter/`)

Standalone Flutter package (`packages/modules/system-env/example/flutter/`) wiring `DartSystemEnvHost` and `SystemEnvSnapshotProvider` (`nativeview_system_env_dart`) to Flutter's `MediaQuery` and `PlatformDispatcher`, exercising `parsePlatformLocale`, `clampFontScaleX1000`, `clampScaleFactorX100`, `packAccentRgba`, interactive presets, and retained change-event logging.

```bash
# Fetch dependencies, analyze, and run widget tests
(cd packages/modules/system-env/example/flutter && flutter pub get && flutter analyze && flutter test)

# Generate local platform runner scaffolding (gitignored) and launch the Flutter showcase app
(cd packages/modules/system-env/example/flutter && flutter create --platforms=macos . && flutter run -d macos)
```

## Qt 6 Widgets (`qt/`)

Standalone CMake C++20 Qt 6 Widgets showcase (`packages/modules/system-env/example/qt/`) wired directly to `nv::system_env_qt::QtSystemEnvHost` (`QStyleHints`, `QPalette::Accent`, `QLocale`, `QScreen`, and retained `theme_changed` / `locale_changed` wire events), sharing snapshot formatting and validation helpers with `gtk/` via `presets.hpp`:

```bash
cmake -S packages/modules/system-env/example/qt -B packages/modules/system-env/example/qt/build
cmake --build packages/modules/system-env/example/qt/build
QT_QPA_PLATFORM=offscreen ctest --test-dir packages/modules/system-env/example/qt/build --output-on-failure
packages/modules/system-env/example/qt/build/system_env_qt_showcase
```

On macOS with Homebrew Qt 6, pass `-DCMAKE_PREFIX_PATH=/opt/homebrew/opt/qt` (or `/opt/homebrew/opt/qtbase`) if Qt 6 is not already on `CMAKE_PREFIX_PATH`.

## GTK4 (`gtk/`)

Standalone CMake C++20 GTK4 showcase (`packages/modules/system-env/example/gtk/`) wired directly to `nv::system_env_gtk::GtkSystemEnvHost` (`org.freedesktop.portal.Settings` on Linux, `GtkSettings`, and POSIX/GLib locale/timezone):

```bash
cmake -S packages/modules/system-env/example/gtk -B packages/modules/system-env/example/gtk/build
cmake --build packages/modules/system-env/example/gtk/build
ctest --test-dir packages/modules/system-env/example/gtk/build --output-on-failure
packages/modules/system-env/example/gtk/build/system_env_gtk_showcase
```

## Platform-Native SystemEnv Suites

```bash
cargo test -p nativeview-system-env
cargo test -p nativeview-system-env-web
swift test --package-path packages/modules/system-env
(cd packages/modules/system-env/dart && dart test)
```
