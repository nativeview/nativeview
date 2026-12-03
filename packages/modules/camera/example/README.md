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

### 1. macOS AppKit `.app` (Live `AVCaptureVideoPreviewLayer` Webcam)

Builds `libnve_camera_demo.dylib` + `nve_macos_shell` (`-DNVE_ENABLE_CAMERA=ON`), embeds `NSCameraUsageDescription` / `NSMicrophoneUsageDescription`, and ad-hoc signs with camera & microphone entitlements:

```bash
./packages/modules/camera/example/macos/build-macos.sh --debug
./packages/modules/camera/example/macos/build-macos.sh --debug --run
```

### 2. macOS Skia Metal `.app` (Live Zero-Copy `CVPixelBuffer` → Metal Texture Webcam)

Packages `nve-skia-shell` + `libnve_camera_demo.dylib` into `macos/build/NveCameraDemoSkia.app` with `NSCameraUsageDescription` / `NSMicrophoneUsageDescription` and TCC camera/audio entitlements so macOS grants live hardware capture without aborting:

```bash
# Build & validate bundle only:
./packages/modules/camera/example/macos/run-skia.sh --debug --build-only

# Build & launch:
./packages/modules/camera/example/macos/run-skia.sh --debug
```

### 3. iOS Simulator `.app` (Full UI + Live AVFoundation Capabilities & Permissions)

> **Note:** The iOS Simulator does not emulate virtual camera hardware (`has_camera = false`, 0 devices). The app displays a dedicated Simulator banner while still exercising live AVFoundation capability queries, permission checks, and all UI/control paths cleanly.

```bash
# Build & validate ios/build/NveCameraDemo.app:
./packages/modules/camera/example/ios/build-simulator.sh --debug

# Build, install, and launch on the booted iOS Simulator:
./packages/modules/camera/example/ios/build-simulator.sh --debug --run
```

### 4. Physical iOS Device (`aarch64-apple-ios`)

To test real iPhone/iPad lenses (`Wide` / `Ultra-Wide` / `Telephoto` / `TrueDepth`, torch, ProRAW, HDR video):

```bash
# 1. Cross-compile the Rust staticlib & runtime for physical arm64 iOS:
rustup target add aarch64-apple-ios
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo build --manifest-path packages/modules/camera/example/Cargo.toml --lib --target aarch64-apple-ios --release
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo rustc --locked -p nve-runtime --lib --crate-type staticlib --target aarch64-apple-ios --release

# 2. Link with `xcrun --sdk iphoneos clang++ -target arm64-apple-ios17.0` using the same
#    `-DNVE_ENABLE_CAMERA=1` sources and frameworks as `ios/build-simulator.sh`, embed your
#    Team provisioning profile (`embedded.mobileprovision`) and `ios/Info.plist`, then sign
#    with your Apple Development certificate:
#      codesign --force --sign "Apple Development: <Your Name> (<TEAMID>)" \
#        --entitlements <your-ios-entitlements.plist> NveCameraDemo.app
# 3. Install & launch via `xcrun devicectl device install app --device <UDID> NveCameraDemo.app`.
```

### 5. Web (`getUserMedia` + `CameraWebSystem`)

```bash
./packages/modules/camera/example/web/build-web.sh --debug
# Serve over localhost (browsers require a secure context for navigator.mediaDevices.getUserMedia):
python3 -m http.server 8092 -d packages/modules/camera/example/web/dist
```

### 6. Windows (Media Foundation + Win32 Native Shell or Skia Shell)

```powershell
.\packages\modules\camera\example\windows\build-windows.ps1 -DebugBuild -Shell windows
.\packages\modules\camera\example\windows\build-windows.ps1 -DebugBuild -Shell skia -Run
```

### 7. Linux (V4L2 / PipeWire + Skia Shell)

`--shell skia` (default) is the full Linux camera runner with live preview and capture (`nve-camera-skia`). `--shell gtk` and `--shell qt` pass `-DNVE_ENABLE_CAMERA=ON` via `NveOsModules.cmake` for Direct-FFI camera control-plane builds.

```bash
./packages/modules/camera/example/linux/run-linux.sh --debug --shell skia
./packages/modules/camera/example/linux/run-linux.sh --debug --shell gtk --build-only
./packages/modules/camera/example/linux/run-linux.sh --debug --shell qt --build-only
```
