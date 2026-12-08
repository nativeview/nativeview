# `nativeview-example-camera-demo`

Colocated multi-platform Camera reference app demonstrating `nativeview-camera` (Direct-FFI camera control plane + `CameraPreviewTable` `"nv.camera.preview"` render plane) across macOS AppKit, macOS SwiftUI, macOS Skia Metal, iOS Simulator, physical iOS devices, Android (Jetpack Compose & standalone Android Views), Flutter, Web (`getUserMedia`), Windows, and Linux.

## What It Exercises

- **Live Camera Viewport** (`"nv.camera.preview"`): rounded viewport with translucent HUD badges (`LIVE` / `REC` / `PAUSED` / `IDLE`, active session ID, device name, zoom factor) and live recording telemetry (`EVENT_RECORDING_PROGRESS`).
- **Live OS Telemetry**: subscribes to `EVENT_SESSION_STATE_CHANGED`, `EVENT_INTERRUPTED`, `EVENT_THERMAL_STATE_CHANGED`, `EVENT_ERROR` (decoding `CameraErrorCode::DiskFull = 1001`, etc.), and `EVENT_DEVICE_LIST_CHANGED`, with clean `use_drop` cancellation & session release.
- **Capabilities, Permissions & Device Switching**: live `capabilities()`, `check_permission(true)`, `request_permission(true)`, `list_devices()`, hardware/lens/zoom/ISO/RAW/3A/WB readout, and **Switch Camera** cycling.
- **Still Photo & Video Recording**: cycles `JPEG` / `HEIF` / `RAW DNG` / `ProRAW` / `RAW+JPEG`, flash (`Auto`/`On`/`Off`), `Preserve EXIF`, saves to OS temp dir on native (`None` on Web), and records `.mp4` / `.webm` clips with `Record` / `Pause` / `Resume` / `Stop` + `HDR` & `Audio` toggles.
- **Optics & Preview Presentation**: zoom presets (`1.0x`–`3.0x`), smooth zoom ramp (`ramp_zoom` / `cancel_zoom_ramp`), torch, EV bias, manual exposure presets (`ISO 200 · 1/120s`, `ISO 800 · 1/60s`), white balance (`Auto` / `Daylight 5600K` / `Tungsten 3200K` / `Locked`), `3A Lock`, `Focus Center (0.5, 0.5)`, and preview `Fit` / `Mirror` / `Orientation Lock`.

## Unit Tests & Lint Verification

```bash
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/camera/example/Cargo.toml
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/camera/example/Cargo.toml --no-deps --all-targets -- -D warnings
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo check --manifest-path packages/modules/camera/example/Cargo.toml --target wasm32-unknown-unknown --features web
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/camera/example/Cargo.toml --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Platform Builds & Run Instructions

Desktop and Web builds auto-detect `nativeview-camera` via `[package.metadata.nativeview] host_module = "camera"` and read usage descriptions, entitlements, and default shell settings from `nativeview.toml`:

### 1. macOS AppKit `.app` (Live `AVCaptureVideoPreviewLayer` Webcam)

Builds `libnativeview_camera_demo.dylib` + cached `nv_macos_shell` (`-DNV_MODULES=camera`), embeds `NSCameraUsageDescription` / `NSMicrophoneUsageDescription`, and ad-hoc signs with camera & microphone entitlements:

```bash
cargo nv build packages/modules/camera/example --shell macos
cargo nv run packages/modules/camera/example --shell macos
```

### 2. macOS Skia Metal `.app` (Live Zero-Copy `CVPixelBuffer` → Metal Texture Webcam)

Packages `nativeview-skia-shell` + `libnativeview_camera_demo.dylib` into a signed `.app` bundle (`io.github.nativeview.camera.demo.skia`) with `NSCameraUsageDescription` / `NSMicrophoneUsageDescription` and TCC camera/audio entitlements:

```bash
cargo nv build packages/modules/camera/example --shell skia
cargo nv run packages/modules/camera/example --shell skia
```

### 3. iOS Simulator `.app` (Full UI + Live AVFoundation Capabilities & Permissions)

> **Note:** The iOS Simulator does not emulate virtual camera hardware (`has_camera = false`, 0 devices). The app displays a dedicated Simulator banner while still exercising live AVFoundation capability queries, permission checks, and all UI/control paths cleanly.

```bash
# Build & validate NvCameraDemo.app (auto-detects -DNV_MODULES=camera + Info.plist usage descriptions):
cargo nv build packages/modules/camera/example -t ios-sim

# Build, install, and launch on the iOS Simulator:
cargo nv run packages/modules/camera/example -t ios-sim
```

### 4. Physical iOS Device (`aarch64-apple-ios`)

To test real iPhone/iPad lenses (`Wide` / `Ultra-Wide` / `Telephoto` / `TrueDepth`, torch, ProRAW, HDR video):

```bash
# 1. Cross-compile the Rust staticlib & runtime for physical arm64 iOS:
rustup target add aarch64-apple-ios
cargo build --manifest-path packages/modules/camera/example/Cargo.toml --lib --target aarch64-apple-ios --release
cargo rustc --locked -p nativeview-runtime --lib --crate-type staticlib --target aarch64-apple-ios --release

# 2. Configure `hosts/ios-shell` with `-DCMAKE_OSX_SYSROOT=iphoneos -DNV_MODULES=camera`,
#    embed your Team provisioning profile (`embedded.mobileprovision`) and the generated `Info.plist`,
#    then sign with your Apple Development certificate:
#      codesign --force --sign "Apple Development: <Your Name> (<TEAMID>)" \
#        --entitlements <your-ios-entitlements.plist> NvCameraDemo.app
# 3. Install & launch via `xcrun devicectl device install app --device <UDID> NvCameraDemo.app`.
```

### 5. Android (Jetpack Compose + CameraX 1.5.3 `AndroidCameraHost`)

`nativeview.toml` sets `[app.shell] android = "compose"` and declares `android.permission.CAMERA` + `android.permission.RECORD_AUDIO`. `cargo nv build -t android` auto-detects `host_module = "camera"`, synthesizes a cached Compose project linking `io.github.nativeview:nativeview-standard-android` + `io.github.nativeview:camera`, registers `AndroidCameraHost`, and builds a signed `arm64-v8a` APK:

```bash
cargo nv build packages/modules/camera/example -t android
cargo nv run packages/modules/camera/example -t android
```

### 6. Web (`getUserMedia` + `CameraWebSystem`)

```bash
cargo nv build packages/modules/camera/example -t web
# Serve over localhost (browsers require a secure context for navigator.mediaDevices.getUserMedia):
cargo nv run packages/modules/camera/example -t web --http-port 8092
```

### 7. Windows (Media Foundation + Win32 Native Shell or Skia Shell)

```powershell
cargo nv build packages/modules/camera/example -t windows --shell windows
cargo nv run packages/modules/camera/example -t windows --shell skia
```

### 8. Linux (V4L2 / PipeWire + Skia / GTK4 / Qt6 Shell)

`nativeview.toml` sets `[app.shell] linux = "skia"` as the default Linux runner with live preview and capture (`nativeview-camera-skia`). Override with `--shell gtk` or `--shell qt` to build CMake hosts with `-DNV_MODULES=camera`.

```bash
cargo nv run packages/modules/camera/example -t linux
cargo nv build packages/modules/camera/example -t linux --shell gtk
cargo nv build packages/modules/camera/example -t linux --shell qt
```

### 9. Standalone Flutter Showcase (`flutter/`)

Standalone web-safe Flutter showcase (`packages/modules/camera/example/flutter/`) wired directly to `nativeview_camera_flutter/web.dart` (`FlutterCameraTextureRegistry`, `CameraTextureLayerPainter`, and single-source `CameraPolicyHelpers` / `NvCameraPolicy`):

```bash
cd packages/modules/camera/example/flutter
flutter pub get
flutter analyze
flutter test
```

### 10. Standalone macOS SwiftUI Showcase (`macos/`)

Standalone Swift 6 SwiftPM app (`packages/modules/camera/example/macos/`) wired directly to `NativeViewCameraApple` (`AppleCameraHost`, `NativeViewCameraAppleCore`, `CameraHybridAbi`) and the generated Swift wire/table bindings (`CameraHybridSpec.generated.swift`, `NvCameraTables.generated.swift`). It mounts an `NSViewRepresentable` `AVCaptureVideoPreviewLayer` container and exercises live hardware/permission queries, session controls, preview fit/mirror/orientation modes, optics/3A presets, capture/recording triggers, and wire-decoded Direct-FFI events:

```bash
# Ensure generated ABI & table bindings exist locally:
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --locked -q -p nativeview-abi-codegen --

# Run unit tests and build with warnings treated as errors:
swift test --package-path packages/modules/camera/example/macos -Xswiftc -warnings-as-errors
swift build --package-path packages/modules/camera/example/macos -Xswiftc -warnings-as-errors

# Launch the interactive macOS window:
swift run --package-path packages/modules/camera/example/macos CameraShowcaseApp
```

### 11. Standalone Android Views Showcase (`android/`)

Standalone Android SDK Views app (`packages/modules/camera/example/android/`) registered as `:nativeview-camera-example-android` in `gradle/test-settings.gradle.kts` and wired directly to `:nativeview-camera-android` (`AndroidCameraHost`, `CameraPreviewSpec`, `CameraPolicySupport`, and generated `NvCameraPolicy` / `NvCameraTables` / `NvMediaFitValues`). It exercises live capabilities, permission checks, device/format discovery, session open/close lifecycle, preview fit/mirror/orientation/sampling controls, zoom/EV/WB/3A policy controls, policy validation probes, and a bounded event log:

```bash
./scripts/test-android.sh :nativeview-camera-example-android:testDebugUnitTest --no-daemon
```
