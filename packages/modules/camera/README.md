# `nve-camera`

Standalone opt-in cross-platform camera module (`packages/modules/camera`, `NVE_MOD_CAMERA_SERVICE_ID = 0x0019`, `SLOT_CAMERA`).

## Key Public API

- **Control plane (`spec/camera.nve.rs`, `0x0019`)**: `DirectCameraClient`, `NveModCameraHostOps`, `CameraBackend`, `MemoryCameraBackend`, `CameraEvent`
- **Render plane (`table`)**: slim 0-command `CameraPreviewTable` (`session_id`, `fit`, `mirror`, `orientation_lock`)
- **Single-source policy**: `negotiate_format`, `select_device`, `resolve_preview_transform`, `map_view_point_to_sensor`, `map_sensor_rect_to_view`
- **Zero-copy frames (`frame`)**: `NveVideoFrame`, `FrameLease`, `FrameBackpressureGate`, `LatestFrameSlot`, `CameraFrameProcessor`

```rust
use nve_camera::{resolve_preview_transform, CameraMirrorMode};

let xform = resolve_preview_transform(90, 0, false, CameraMirrorMode::Auto);
assert_eq!(xform.rotation_deg, 90);
assert!(!xform.mirror_x);
```

## Dependency Invariants

- **Depends on**: `nve-abi`, `nve-host-services`, `nve-resources`, `nve-store`.
- **Must NOT depend on**: `nve-backend-*`, `web-sys`, `skia-safe`, `dioxus*`, `serde_json`, or `hosts/*`.

## Verification

```bash
cargo test -p nve-camera
```
