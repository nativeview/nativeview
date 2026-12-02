# `nve-example-app-scene-demo`

Colocated, runnable, multi-platform reference app demonstrating `nve-app-scene` (`0x001A` / `SLOT_APP_SCENE = 9`), `nve-desktop-menu` v2, `DioxusMultiSurfaceApp`, and zero-alloc `SharedAtom<MonitorMetrics>` cross-surface wake across macOS, iOS, Android, Web (MV3 Extension + PWA), Windows, Linux, and Skia.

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
```

## Platform Builds & Run Commands

### macOS (AppKit `.app` bundle + Skia Shell)

```bash
# Build & verify macos/build/NveAppSceneDemo.app (pass --run to launch):
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 ./packages/modules/app-scene/example/macos/build-macos.sh --debug
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 ./packages/modules/app-scene/example/macos/build-macos.sh --debug --run

# Run directly in nve-skia-shell with adaptive presence:
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 ./packages/modules/app-scene/example/macos/run-skia.sh --debug
```

### iOS / iPadOS Simulator

```bash
# Build & verify ios/build/NveAppSceneDemo.app (UIApplicationSupportsMultipleScenes = YES):
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 ./packages/modules/app-scene/example/ios/build-simulator.sh --debug
```

### Android (Jetpack Compose + `AndroidAppSceneHost`)

```bash
# Cross-compile arm64-v8a libraries and assemble debug APK:
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 ./packages/modules/app-scene/example/android/build-apk.sh --debug
```

### Web (Browser Extension MV3 + PWA)

```bash
# Build wasm32-unknown-unknown + emit web/dist/extension/ and web/dist/pwa/:
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 ./packages/modules/app-scene/example/web/build-web.sh --debug

# Serve the PWA locally:
python3 -m http.server 8091 -d packages/modules/app-scene/example/web/dist/pwa
```

### Windows (Win32 Native Shell or Skia Shell)

```powershell
# Build & stage windows/build/app/ (add -Run to launch; -Shell windows|skia):
.\packages\modules\app-scene\example\windows\build-windows.ps1 -DebugBuild -Shell windows
.\packages\modules\app-scene\example\windows\build-windows.ps1 -DebugBuild -Shell skia -Run
```

### Linux (GTK4 / Qt6 / Skia Shell)

```bash
# Build & run with selected shell (--shell gtk|qt|skia, --build-only to skip launch):
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 ./packages/modules/app-scene/example/linux/run-linux.sh --debug --shell gtk --build-only
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 ./packages/modules/app-scene/example/linux/run-linux.sh --debug --shell skia
```
