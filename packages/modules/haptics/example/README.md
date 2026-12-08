# `nativeview-haptics` Standalone Showcase Examples

Interactive cross-platform showcases exercising `nativeview-haptics` across Skia desktop (`MemoryHaptics` Direct-FFI preview; OS `NativeHaptics` is supplied by host shells such as `hosts/skia-shell`), Web (`WebHaptics` PWM `navigator.vibrate` + `HapticWebSystem` iOS Safari switch overlay), Apple macOS & iOS SwiftUI (`NativeViewHapticsApple` / `AppleHapticsHost`), Android (`nativeview-haptics-android` / `AndroidHapticsHost`), and Flutter (`nativeview_haptics_dart` / `DartHapticsHost` + Flutter `HapticFeedback`).

## Desktop Skia Window (Pure-Spec Direct-FFI Preview)

```bash
cargo run --manifest-path packages/modules/haptics/example/Cargo.toml
```

### Headless Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/haptics/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/haptics/example/Cargo.toml -- --screenshot /tmp/haptics-showcase.png
```

### Native Headless, Interceptor & Skia Verification

```bash
cargo test --manifest-path packages/modules/haptics/example/Cargo.toml
```

## Web (`wasm32`) Showcase

### Live Browser Verification

On a fresh checkout, materialize generated Web PWM policy files first with `cargo xtask codegen abi`:

```bash
cargo xtask codegen abi
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/haptics/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

### Build Web Bundle

Run `cargo xtask codegen abi` first on a fresh checkout so `packages/modules/haptics/web/js/nv_haptics_web_policy.generated.js` exists:

```bash
cargo xtask codegen abi
wasm-pack build packages/modules/haptics/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/haptics/example/web/` with any static HTTP server and open `index.html`.

## Apple macOS SwiftUI Showcase (`macos/`)

Standalone SwiftPM package (`packages/modules/haptics/example/macos/`) exercising `AppleHapticsHost` (`NativeViewHapticsApple`) across all 5 `ImpactStyle` values, all 3 `NotificationHaptic` values, `selection`, declarative interactions (`tap`, `pressDown`, `toggleOn`, `toggleOff`, `longPress`, `snap`), `prepare` across all 12 `HapticStyle` values, mute/auto-prepare toggles, and a live trigger log.

Note: run `cargo xtask codegen abi` once in a fresh checkout before building Swift or Dart packages so the gitignored `*.generated.*` ABI headers and bindings exist.

```bash
# Build (warnings as errors)
swift build --package-path packages/modules/haptics/example/macos -Xswiftc -warnings-as-errors

# Run macOS SwiftUI showcase window
swift run --package-path packages/modules/haptics/example/macos

# Run dispatch & host tests
swift test --package-path packages/modules/haptics/example/macos -Xswiftc -warnings-as-errors
```

## Apple iOS Simulator Showcase (`ios/`)

Standalone iOS Simulator `.app` bundle (`packages/modules/haptics/example/ios/`) mounting the shared `ShowcaseUI` (`HapticsShowcaseView`) over `AppleHapticsHost` (`UIFeedbackGenerator` — `UIImpactFeedbackGenerator`, `UINotificationFeedbackGenerator`, `UISelectionFeedbackGenerator`).

```bash
# Build NvHapticsShowcase.app for iOS Simulator (Swift 6, warnings as errors)
./packages/modules/haptics/example/ios/build-simulator.sh

# Install and launch on a booted iOS Simulator
xcrun simctl install booted packages/modules/haptics/example/ios/build/NvHapticsShowcase.app
xcrun simctl launch booted io.github.nativeview.haptics-showcase
```

## Android Showcase (`android/`)

Standalone Android application (`packages/modules/haptics/example/android/`) wired directly to `AndroidHapticsHost` (`View.performHapticFeedback` / `Vibrator`), covering all 5 `ImpactStyle` values, all 3 `NotificationHaptic` values, `selection`, declarative interactions (`tap`, `pressDown`, `toggleOn`, `toggleOff`, `longPress`, `snap`), `prepare` across all 12 `HapticStyle` values, mute and auto-prepare toggles, and a live trigger log.

Run `cargo xtask codegen abi` first on a fresh checkout so the generated Kotlin bindings exist:

```bash
# Run Robolectric unit tests and assemble the debug APK
./scripts/test-android.sh \
  :nativeview-haptics-example-android:testDebugUnitTest \
  :nativeview-haptics-example-android:assembleDebug

# Install on a connected device or emulator
adb install -r packages/modules/haptics/example/android/build/outputs/apk/debug/nativeview-haptics-example-android-debug.apk
```

## Flutter Showcase (`flutter/`)

Standalone Flutter package (`packages/modules/haptics/example/flutter/`) wiring `DartHapticsHost` (`nativeview_haptics_dart`) to Flutter's `HapticFeedback` platform channel with controls for all 5 `ImpactStyle` values, all 3 `NotificationHaptic` values, `selection`, declarative interactions (`tap`, `pressDown`, `toggleOn`, `toggleOff`, `longPress`, `snap`), `prepare` across all 12 `HapticStyle` values, and a live trigger log.

```bash
# Fetch dependencies, analyze, and run widget + platform channel tests
(cd packages/modules/haptics/example/flutter && flutter pub get && flutter analyze && flutter test)

# Generate local platform runner scaffolding once (omitted from git), then launch
(cd packages/modules/haptics/example/flutter && flutter create --platforms=macos . && flutter run -d macos)
```

## Platform-Native Haptics Suites

`nativeview-haptics` ships platform leaves across Web (`WebHaptics` PWM `navigator.vibrate` + `HapticWebSystem` iOS Safari switch overlay), Apple (`UIFeedbackGenerator` / AppKit Force Touch), Android / Compose, Windows (`SimpleHapticsController`), C++, and Dart/Flutter:

```bash
cargo test -p nativeview-haptics --features view,runtime
cargo test -p nativeview-haptics-web
swift test --package-path packages/modules/haptics
(cd packages/modules/haptics/dart && dart test)
```
