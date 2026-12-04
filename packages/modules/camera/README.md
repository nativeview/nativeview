# `nativeview-camera`

Standalone opt-in cross-platform camera module (`packages/modules/camera`, `NV_MOD_CAMERA_SERVICE_ID = 0x0019`, `SLOT_CAMERA`).

## Key Public API

- **Control plane (`src/spec.rs`, `0x0019`)**: `DirectCameraClient`, `NvModCameraHostOps`, `CameraBackend`, `MemoryCameraBackend`, `CameraEvent`, `SnapshotOptions` (`take_snapshot` zero-shutter-lag preview-frame capture)
- **Render plane (`table`)**: slim 0-command `CameraPreviewTable` (`session_id`, `fit`, `mirror`, `orientation_lock`)
- **Single-source policy**: `negotiate_format`, `select_device`, `resolve_preview_transform`, `map_view_point_to_sensor`, `map_sensor_rect_to_view`
- **Zero-copy frames (`frame`)**: `NvVideoFrame`, `FrameLease`, `FrameBackpressureGate`, `LatestFrameSlot`, `CameraFrameProcessor`

```rust
use nativeview_camera::{resolve_preview_transform, CameraMirrorMode};

let xform = resolve_preview_transform(90, 0, false, CameraMirrorMode::Auto);
assert_eq!(xform.rotation_deg, 90);
assert!(!xform.mirror_x);
```

## Features

- `spec` *(default)*: Pure-Rust Direct-FFI control-plane types, `CameraPreviewTable`, format negotiation, orientation math, lifecycle policy, and zero-copy `FrameLease` types. Compiles zero native C/ObjC code and links zero OS camera frameworks — keep this default for app dylibs and pure-spec consumers.
- `native` *(opt-in)*: Compiles and links the canonical OS camera core (`NativeViewCameraAppleCore`, `nv_camera_win_core`, or `nv_camera_linux_core`) and exposes `NativeCamera` and OS core FFI wrappers. Enable only in native host processes (such as `nativeview-skia-shell`) or native integration tests so dynamically loaded app dylibs never duplicate ObjC runtime classes. When building workspace app dylibs (e.g. `nativeview-example-kitchen-sink`), build them in their own `cargo build -p <app>` invocation rather than alongside `-p nativeview-skia-shell` or `--workspace` so Cargo feature unification does not pull `nativeview-camera/native` into the app dylib.
- `serde` *(opt-in)*: Enables `serde` support.

## Dependency Invariants

- **Depends on**: `nativeview-abi`, `nativeview-host-services`, `nativeview-resources`, `nativeview-store`.
- **Must NOT depend on**: `nv-backend-*`, `web-sys`, `skia-safe`, `dioxus*`, `serde_json`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-camera
```
