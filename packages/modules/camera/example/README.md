# `nve-example-camera-demo`

Colocated, standalone, multi-platform Camera reference app demonstrating `nve-camera` (`NVE_MOD_CAMERA_SERVICE_ID = 0x0019` Direct-FFI control plane + `CameraPreviewTable` `"nve.camera.preview"` render plane) across macOS AppKit, macOS Skia Metal, iOS Simulator, Physical iOS devices, Web (`getUserMedia`), Windows, and Linux.

## What It Exercises

- **Live Camera Viewport** (`"nve.camera.preview"`): rounded viewport with translucent HUD badges (`LIVE` / `REC` / `PAUSED` / `IDLE`, active session ID, device name, zoom factor) and live recording telemetry (`EVENT_RECORDING_PROGRESS`).
- **Live OS Telemetry**: subscribes to `EVENT_SESSION_STATE_CHANGED`, `EVENT_INTERRUPTED`, `EVENT_THERMAL_STATE_CHANGED`, `EVENT_ERROR` (decoding `CameraErrorCode::DiskFull = 1001`, etc.), and `EVENT_DEVICE_LIST_CHANGED`, with clean `use_drop` cancellation & session release.
- **Capabilities, Permissions & Device Switching**: live `capabilities()`, `check_permission(true)`, `request_permission(true)`, `list_devices()`, hardware/lens/zoom/ISO/RAW/3A/WB readout, and **Switch Camera** cycling.
- **Still Photo & Video Recording**: cycles `JPEG` / `HEIF` / `RAW DNG` / `ProRAW` / `RAW+JPEG`, flash (`Auto`/`On`/`Off`), `Preserve EXIF`, saves to OS temp dir on native (`None` on Web), and records `.mp4` / `.webm` clips with `Record` / `Pause` / `Resume` / `Stop` + `HDR` & `Audio` toggles.
- **L4 Pro Optics & Preview Presentation**: zoom presets (`1.0x`–`3.0x`), smooth zoom ramp (`ramp_zoom` / `cancel_zoom_ramp`), torch, EV bias, manual exposure presets (`ISO 200 · 1/120s`, `ISO 800 · 1/60s`), white balance (`Auto` / `Daylight 5600K` / `Tungsten 3200K` / `Locked`), `3A Lock`, `Focus Center (0.5, 0.5)`, and preview `Fit` / `Mirror` / `Orientation Lock`.

## Unit Tests & Lint Verification

```bash
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/camera/example/Cargo.toml
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/camera/example/Cargo.toml --no-deps --all-targets -- -D warnings
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo check --manifest-path packages/modules/camera/example/Cargo.toml --target wasm32-unknown-unknown --features web
```

## Platform Builds & Run Instructions

Desktop and Web builds auto-detect `nve-camera` via `[package.metadata.nve] host_module = "camera"` and read usage descriptions, entitlements, and default shell settings from `nve.toml`:

### 1. macOS AppKit `.app` (Live `AVCaptureVideoPreviewLayer` Webcam)

Builds `libnve_camera_demo.dylib` + cached `nve_macos_shell` (`-DNVE_MODULES=camera`), embeds `NSCameraUsageDescription` / `NSMicrophoneUsageDescription`, and ad-hoc signs with camera & microphone entitlements:

```bash
cargo nve build packages/modules/camera/example --shell macos
cargo nve run packages/modules/camera/example --shell macos
```

### 2. macOS Skia Metal `.app` (Live Zero-Copy `CVPixelBuffer` → Metal Texture Webcam)

Packages `nve-skia-shell` + `libnve_camera_demo.dylib` into a signed `.app` bundle (`dev.nve.camera.demo.skia`) with `NSCameraUsageDescription` / `NSMicrophoneUsageDescription` and TCC camera/audio entitlements:

```bash
cargo nve build packages/modules/camera/example --shell skia
cargo nve run packages/modules/camera/example --shell skia
```

### 3. iOS Simulator `.app` (Full UI + Live AVFoundation Capabilities & Permissions)

> **Note:** The iOS Simulator does not emulate virtual camera hardware (`has_camera = false`, 0 devices). The app displays a dedicated Simulator banner while still exercising live AVFoundation capability queries, permission checks, and all UI/control paths cleanly.

```bash
# Build & validate NveCameraDemo.app (auto-detects -DNVE_MODULES=camera + Info.plist usage descriptions):
cargo nve build packages/modules/camera/example -t ios-sim

# Build, install, and launch on the iOS Simulator:
cargo nve run packages/modules/camera/example -t ios-sim
```

### 4. Physical iOS Device (`aarch64-apple-ios`)

To test real iPhone/iPad lenses (`Wide` / `Ultra-Wide` / `Telephoto` / `TrueDepth`, torch, ProRAW, HDR video):

```bash
# 1. Cross-compile the Rust staticlib & runtime for physical arm64 iOS:
rustup target add aarch64-apple-ios
cargo build --manifest-path packages/modules/camera/example/Cargo.toml --lib --target aarch64-apple-ios --release
cargo rustc --locked -p nve-runtime --lib --crate-type staticlib --target aarch64-apple-ios --release

# 2. Configure `hosts/ios-shell` with `-DCMAKE_OSX_SYSROOT=iphoneos -DNVE_MODULES=camera`,
#    embed your Team provisioning profile (`embedded.mobileprovision`) and the generated `Info.plist`,
#    then sign with your Apple Development certificate:
#      codesign --force --sign "Apple Development: <Your Name> (<TEAMID>)" \
#        --entitlements <your-ios-entitlements.plist> NveCameraDemo.app
# 3. Install & launch via `xcrun devicectl device install app --device <UDID> NveCameraDemo.app`.
```

### 5. Android (Jetpack Compose + CameraX 1.5.3 `AndroidCameraHost`)

`nve.toml` sets `[app.shell] android = "compose"` and declares `android.permission.CAMERA` + `android.permission.RECORD_AUDIO`. `cargo nve build -t android` auto-detects `host_module = "camera"`, synthesizes a cached Compose project linking `dev.nve:nve-standard-android` + `dev.nve:camera`, registers `AndroidCameraHost`, and builds a signed `arm64-v8a` APK:

```bash
cargo nve build packages/modules/camera/example -t android
cargo nve run packages/modules/camera/example -t android
```

### 6. Web (`getUserMedia` + `CameraWebSystem`)

```bash
cargo nve build packages/modules/camera/example -t web
# Serve over localhost (browsers require a secure context for navigator.mediaDevices.getUserMedia):
cargo nve run packages/modules/camera/example -t web --http-port 8092
```

### 7. Windows (Media Foundation + Win32 Native Shell or Skia Shell)

```powershell
cargo nve build packages/modules/camera/example -t windows --shell windows
cargo nve run packages/modules/camera/example -t windows --shell skia
```

### 8. Linux (V4L2 / PipeWire + Skia / GTK4 / Qt6 Shell)

`nve.toml` sets `[app.shell] linux = "skia"` as the default Linux runner with live preview and capture (`nve-camera-skia`). Override with `--shell gtk` or `--shell qt` to build CMake hosts with `-DNVE_MODULES=camera`.

```bash
cargo nve run packages/modules/camera/example -t linux
cargo nve build packages/modules/camera/example -t linux --shell gtk
cargo nve build packages/modules/camera/example -t linux --shell qt
```
