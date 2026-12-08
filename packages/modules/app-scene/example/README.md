# `nativeview-example-app-scene-demo`

Colocated, runnable, multi-platform reference app demonstrating `nativeview-app-scene` (`0x001A` / `SLOT_APP_SCENE = 9`), `nativeview-desktop-menu` v2, `ReactiveMultiSurfaceApp`, and zero-alloc `SharedAtom<MonitorMetrics>` cross-surface wake across macOS, iOS, Android, Web (MV3 Extension + PWA), Windows, Linux, and Skia.

## Surfaces

- `"controller"` (`Headless` on desktop accessory hosts): installs a multi-DPI (`16x16 @1x` + `32x32 @2x`) template tray icon, toggles `"popover"` on left-click, opens `"popover"` / `"settings"` / cycles `AppPresence` / quits from the right-click native menu, handles `TrayAvailabilityChanged` recovery, and falls back to `"popover"` as a `Primary` scene when `!has_system_tray` (Web, iOS, Android, GNOME without AppIndicator).
- `"popover"` (`AnchoredFlyout` with `PopoverVibrancy`, `hibernate_on_dismiss = true`, `FlyoutSizing::Intrinsic`): live metrics synced via `SharedAtom`, presence cycling (`Accessory` / `Adaptive` / `Standard`), `set_app_badge`, `"settings"` secondary singleton, `"sheet"` native modal/bottom sheet, `"pip"` Picture-in-Picture toggle (when `caps.supports_pip`), and live `DisplayInfo` + `AppSceneCapabilities` readout.
- `"settings"` (`Secondary` singleton): close-veto toggle (`CloseRequested` + `respond_close_request`), flyout chrome preference (`FloatingPanel` / `AttachedPopover`), and live shared-state controls.
- `"sheet"` (`Sheet`): native modal / bottom sheet presentation (`beginSheet:` / `UISheetPresentationController` / Android bottom sheet).
- `"pip"` (`PictureInPicture`): always-on-top compact live metrics surface when supported.

## Verification & Unit Tests

```bash
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/app-scene/example/Cargo.toml
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/app-scene/example/Cargo.toml --no-deps --all-targets -- -D warnings
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/app-scene/example/Cargo.toml --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Platform Builds & Run Commands

Desktop and Web builds are driven directly from `Cargo.toml` + `nativeview.toml` via `cargo nv build` / `cargo nv run`:

### macOS (AppKit `.app` bundle + Skia Shell)

```bash
# Build & verify real Mach-O NvAppSceneDemo.app (AppKit shell or Skia shell):
cargo nv build packages/modules/app-scene/example --shell macos
cargo nv build packages/modules/app-scene/example --shell skia

# Build & launch directly:
cargo nv run packages/modules/app-scene/example --shell macos
cargo nv run packages/modules/app-scene/example --shell skia
```

### iOS / iPadOS Simulator

```bash
# Build & verify NvAppSceneDemo.app (UIApplicationSupportsMultipleScenes = YES):
cargo nv build packages/modules/app-scene/example -t ios-sim

# Build, install, and launch in the iOS Simulator:
cargo nv run packages/modules/app-scene/example -t ios-sim
```

### Android (Jetpack Compose + `AndroidAppSceneHost`)

```bash
# Cross-compile arm64-v8a libraries and assemble debug APK (`[app.shell] android = "compose"`):
cargo nv build packages/modules/app-scene/example -t android

# Build, install, and launch on an online Android emulator/device:
cargo nv run packages/modules/app-scene/example -t android
```

### Web (Browser Extension MV3 + PWA)

```bash
# Build wasm32-unknown-unknown + emit pwa/ and MV3 extension/:
cargo nv build packages/modules/app-scene/example -t web

# Build and serve the PWA locally on http://localhost:8091/:
cargo nv run packages/modules/app-scene/example -t web --http-port 8091
```

### Windows (Win32 Native Shell or Skia Shell)

```powershell
cargo nv build packages/modules/app-scene/example -t windows --shell windows
cargo nv run packages/modules/app-scene/example -t windows --shell skia
```

### Linux (GTK4 / Qt6 / Skia Shell)

```bash
cargo nv build packages/modules/app-scene/example -t linux --shell gtk
cargo nv run packages/modules/app-scene/example -t linux --shell skia
```

## Standalone Desktop CMake Showcases (C++20 / C11)

Run `cargo xtask codegen abi` first on a fresh checkout so generated ABI and policy headers exist for both targets.

### Qt 6 Widgets (`qt/`)

Standalone CMake C++20 Qt 6 Widgets showcase (`packages/modules/app-scene/example/qt/`) wired directly to `nv::app_scene::QtAppSceneHost`, sharing surface descriptors, generated `APP_SCENE_POLICY` validation probes, and wire event decoders with `gtk/` via `presets.hpp`:

```bash
cmake -S packages/modules/app-scene/example/qt -B packages/modules/app-scene/example/qt/build
cmake --build packages/modules/app-scene/example/qt/build
QT_QPA_PLATFORM=offscreen ctest --test-dir packages/modules/app-scene/example/qt/build --output-on-failure
packages/modules/app-scene/example/qt/build/app_scene_qt_showcase
```

On macOS with Homebrew Qt 6, pass `-DCMAKE_PREFIX_PATH=/opt/homebrew/opt/qt` (or `/opt/homebrew/opt/qtbase`) if Qt 6 is not already on `CMAKE_PREFIX_PATH`.

### GTK4 (`gtk/`)

Standalone CMake C++20 GTK4 showcase (`packages/modules/app-scene/example/gtk/`) wired directly to `nv::app_scene::GtkAppSceneHost`:

```bash
cmake -S packages/modules/app-scene/example/gtk -B packages/modules/app-scene/example/gtk/build
cmake --build packages/modules/app-scene/example/gtk/build
ctest --test-dir packages/modules/app-scene/example/gtk/build --output-on-failure
packages/modules/app-scene/example/gtk/build/app_scene_gtk_showcase
```

## Standalone macOS SwiftUI Showcase (`macos/`)

Standalone Swift 6 SwiftUI showcase (`packages/modules/app-scene/example/macos/`) wired directly to `NvAppSceneAppleHost` (`NativeViewAppSceneApple` + `AppSceneHybridAbi`), exercising live `NSScreen` displays, `AppPresence` (`NSApplication.activationPolicy`), Dock tile badges, multi-surface lifecycle controls (secondary, floating panel, anchored flyout, modal sheet), close-veto handling, and generated `APP_SCENE_POLICY` validation probes.

Run `cargo xtask codegen abi` first on a fresh checkout so generated ABI and policy headers exist:

```bash
swift test --package-path packages/modules/app-scene/example/macos -Xswiftc -warnings-as-errors
swift build --package-path packages/modules/app-scene/example/macos -Xswiftc -warnings-as-errors
swift run --package-path packages/modules/app-scene/example/macos AppSceneShowcaseApp
```

## Standalone Android Showcase (`android/`)

Standalone Android SDK showcase (`packages/modules/app-scene/example/android/`, Gradle subproject `:nativeview-app-scene-example-android`) wired directly to `AndroidAppSceneHost`, covering live capabilities, `DisplayManager` display snapshots, launcher app badges, `AppPresence` handling, Primary/Secondary/Sheet/Picture-in-Picture surface lifecycle controls, close-veto handling (`CloseRequested` + `respondCloseRequest`), and generated `NvAppSceneSurfacePolicy` validation probes.

Run `cargo xtask codegen abi` first on a fresh checkout so generated Kotlin ABI and policy bindings exist:

```bash
./scripts/test-android.sh :nativeview-app-scene-example-android:testDebugUnitTest --no-daemon
```
