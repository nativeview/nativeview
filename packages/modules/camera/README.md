<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-camera`

[![Workspace Module](https://img.shields.io/badge/nativeview-capability%20module-2563eb.svg)](https://nativeview.org/docs/modules)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Standalone opt-in capability module for **[Native View Engine](https://nativeview.org)**.

[Module Docs](https://nativeview.org/docs/modules/camera) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/camera)

Cross-platform camera module for **Native View Engine**.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/bento/camera-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/bento/camera-light.png">
  <img alt="nativeview-camera feature bento" src="https://nativeview.org/assets/docs/bento/camera-light.png">
</picture>

## Capabilities

- **Permissions & devices**: Check and request camera/microphone permissions, enumerate
  front, back, virtual multi-camera, and external cameras, and negotiate resolution, FPS, HDR,
  and stabilization formats via priority-ordered constraints.
- **Live preview**: Render live camera video inside `view!` using `CameraPreviewTable` with
  `Cover`/`Contain`/`Fill` aspect fit, mirroring, orientation locks, and invertible view/sensor
  coordinate transforms for tap-to-focus and overlays.
- **Photo, snapshot & video capture**: Take still photos (JPEG, HEIF, RAW DNG, Apple ProRAW,
  RAW+JPEG), capture preview snapshots, and record pausable video with disk-space guards.
- **Live controls & OS effects**: Optical/digital zoom, smooth zoom ramps, torch, tap-to-focus,
  exposure bias, manual ISO/shutter, Kelvin white balance, AF/AE/AWB locks, and OS Video
  Effects (Center Stage, Portrait, Studio Light, Background Replacement, Reactions).
- **Frame processing**: Process live capture frames via `CameraFrameProcessor` and
  `FrameLease` with on-demand CPU plane mapping, `LatestFrameSlot`, and
  `FrameBackpressureGate`.
- **Headless testing**: Test camera flows in CI without physical sensors using
  `MemoryCameraBackend`.

## Quick Start

Convert a tap point in normalized preview coordinates to sensor coordinates across sensor
rotation and aspect-ratio cropping:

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

- `spec` *(default)*: Rust client API, preview table, format negotiation, orientation math,
  lifecycle helpers, `FrameLease`, and `MemoryCameraBackend`. Links no OS camera
  frameworks — keep this default for app dynamic libraries.
- `native` *(opt-in)*: Compiles and links the platform OS camera core (`AppleCameraCore`,
  `WinCameraCore`, or `LinuxCameraCore`). Enable only in host binaries or hardware integration
  tests.
- `serde` *(opt-in)*: Enables `serde` derives on preview enum types.

## Documentation & Example

- Full module guides: [Camera Docs](https://nativeview.org/docs/modules/camera) (colocated in
  `packages/modules/camera/docs/`)
- Runnable demo app: `packages/modules/camera/example/`

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
