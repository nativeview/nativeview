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
