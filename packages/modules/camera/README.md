<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-camera`

[![Workspace Module](https://img.shields.io/badge/nativeview-capability%20module-2563eb.svg)](https://nativeview.org/docs/modules)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Standalone opt-in capability module for **[Native View Engine](https://nativeview.org)**.

[Module Docs](https://nativeview.org/docs/modules/camera) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/camera)

Cross-platform opt-in camera capture module for **Native View Engine**
(`NV_MOD_CAMERA_SERVICE_ID = 0x0019`, `SLOT_CAMERA`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-camera-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-camera-light.svg">
  <img alt="nativeview-camera Architecture" src="https://nativeview.org/assets/docs/module-camera-light.svg">
</picture>

## Architecture

`nativeview-camera` splits camera capture into four focused layers shared identically across
Apple (AVFoundation), Android (CameraX/Camera2), Windows (Media Foundation), Linux
(PipeWire + V4L2), Web (`getUserMedia`), Skia, Flutter, and headless CI:

- **Control plane** (`spec`, `0x0019`): Direct-FFI OS service (`DirectCameraClient`,
  `NvModCameraHostOps`, `CameraBackend`, `MemoryCameraBackend`) with 27 typed methods
  (including 0-alloc POD zoom/torch/3A controls, photo/video/ZSL snapshot capture, and OS
  Video Effects) and 7 typed `CameraEvent` push events.
- **Render plane** (`table`): Slim 3-word (`12-byte`) `CameraPreviewTable`
  (`"nv.camera.preview"`, 0 strings, 0 commands) carrying only `session_id`, `fit`, `mirror`,
  `orientation_lock`, `sampling`, and `Ready`/`Error` listeners.
- **Zero-copy frames** (`frame`): Lifetime-safe `NvVideoFrame`, `FrameLease`,
  `FrameBackpressureGate`, `LatestFrameSlot`, GPU `ExternalTextureId`, on-demand
  `CpuPlanesGuard`, and the in-process `CameraFrameProcessor` callback trait.
- **Single-source pure-Rust policy** (`negotiate`, `orientation`, `lifecycle`): Priority-ordered
  soft-constraint format negotiation, invertible sensor <-> view coordinate transforms,
  `InterruptionStateMachine`, `ThermalDegradationPolicy`, and `DiskSpacePolicy`.

## Quick Start

Resolve upright preview transforms and map tap-to-focus points cleanly across sensor rotations:

```rust
use nativeview_camera::{
    map_view_point_to_sensor, resolve_preview_transform, CameraMirrorMode, CameraResizeMode,
};

let xform = resolve_preview_transform(90, 0, false, CameraMirrorMode::Auto);
assert_eq!(xform.rotation_deg, 90);
assert!(!xform.mirror_x);

let sensor_pt = map_view_point_to_sensor(
    (0.5, 0.5),
    (390.0, 844.0),
    (1920, 1080),
    CameraResizeMode::Cover,
    xform,
)
.expect("center maps inside sensor");
assert!((sensor_pt.0 - 0.5).abs() < 1e-4 && (sensor_pt.1 - 0.5).abs() < 1e-4);
```

## Features

- `spec` *(default)*: Pure-Rust Direct-FFI control-plane types, `CameraPreviewTable`,
  format negotiation, orientation math, lifecycle policies, `FrameLease`, and
  `MemoryCameraBackend`. Links zero OS camera frameworks — keep this default for app dylibs.
- `native` *(opt-in)*: Compiles and links the canonical OS camera core (`AppleCameraCore`,
  `WinCameraCore`, or `LinuxCameraCore`) and exposes `NativeCamera`. Enable only in native host
  binaries (e.g. `nativeview-skia-shell`) or hardware integration tests.
- `serde` *(opt-in)*: Enables `serde` derives on preview enum types.

## Full Module Documentation

Read the complete 8-page guide — including OS permission manifests, multi-cam format
negotiation, zero-copy frame processors, manual 3A, OS Video Effects, and headless CI testing —
in the [Camera Module Docs](https://nativeview.org/docs/modules/camera) (colocated in
`packages/modules/camera/docs/`).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
