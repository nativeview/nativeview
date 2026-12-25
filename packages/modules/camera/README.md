<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-camera`

[![crates.io](https://img.shields.io/crates/v/nativeview-camera.svg)](https://crates.io/crates/nativeview-camera)
[![docs.rs](https://docs.rs/nativeview-camera/badge.svg)](https://docs.rs/nativeview-camera)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/camera) · [API Reference](https://docs.rs/nativeview-camera) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/camera)

Cross-platform camera capture for **Native View Engine**: live preview, still photos,
preview snapshots, pausable video recording, optical and manual 3A controls, OS video
effects, frame processing, and hardware-free testing.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/bento/camera-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/bento/camera-light.svg">
  <img alt="nativeview-camera feature bento" src="https://nativeview.org/assets/docs/bento/camera-light.svg">
</picture>

## Quick Start

Run a complete camera flow with [`MemoryCameraBackend`](https://docs.rs/nativeview-camera/latest/nativeview_camera/?search=MemoryCameraBackend), a virtual camera for tests. In an
app, connect to the real camera with [`DirectCameraClient::new`](https://docs.rs/nativeview-camera/latest/nativeview_camera/?search=DirectCameraClient%3A%3Anew), or inside a view with
`use_direct_host().client::<DirectCameraClient>()` so sessions close with the window; both
offer the same methods.

```rust
use nativeview_camera::{
    CameraFlashMode, CameraSessionConfig, MemoryCameraBackend, PhotoCaptureFormat,
    PhotoCaptureOptions,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let camera = MemoryCameraBackend::new();
    let devices = camera.list_devices()?;
    let back = &devices[0];

    let session_id = camera.open_session(CameraSessionConfig {
        device_id: back.id.clone(),
        enable_photo: true,
        active: true,
        ..CameraSessionConfig::default()
    })?;

    let photo = camera.take_photo(
        session_id,
        PhotoCaptureOptions {
            flash: CameraFlashMode::Auto,
            quality: 90,
            enable_hdr: false,
            enable_shutter_sound: true,
            output_path: None,
            format: PhotoCaptureFormat::Jpeg,
            preserve_exif: true,
        },
    )?;
    assert!(photo.width > 0 && photo.height > 0);

    camera.close_session(session_id)?;
    Ok(())
}
```

## Supported Platforms

- **iOS & macOS**: AVFoundation (photo JPEG/HEIF/RAW/ProRAW, video with pause/resume,
  multi-cam, manual 3A/WB on iOS, OS Video Effects).
- **Android**: CameraX + Camera2 interop (JPEG stills, video with pause/resume, manual
  3A/WB, `ImageAnalysis` frame processor).
- **Windows**: Media Foundation + D3D11/DXGI (JPEG stills, H.264/HEVC MP4 recording with
  pause/resume, driver-supported zoom & 3A controls).
- **Linux**: PipeWire (with XDG Camera Portal) and V4L2 fallback (JPEG stills, MJPEG-AVI
  recording with pause/resume, V4L2 controls).
- **Web**: `MediaDevices.getUserMedia`, `ImageCapture`, and `MediaRecorder` in
  secure contexts (`https://` / `localhost`).
- **Headless / Tests**: [`MemoryCameraBackend`](https://docs.rs/nativeview-camera/latest/nativeview_camera/?search=MemoryCameraBackend) with virtual back/front devices and formats.

## Features

- `spec` *(default)*: Client API, [`CameraPreviewTable`](https://docs.rs/nativeview-camera/latest/nativeview_camera/?search=CameraPreviewTable), format negotiation, orientation
  math, lifecycle helpers, [`FrameLease`](https://docs.rs/nativeview-camera/latest/nativeview_camera/?search=FrameLease), and [`MemoryCameraBackend`](https://docs.rs/nativeview-camera/latest/nativeview_camera/?search=MemoryCameraBackend). Links no OS camera
  frameworks.
- `native` *(opt-in)*: Compiles and links the platform OS camera core (`AppleCameraCore`,
  `WinCameraCore`, or `LinuxCameraCore`). Enable only in host binaries or hardware tests.
- `serde` *(opt-in)*: Enables `serde` derives on preview enum types.

## Documentation & Example

- Full module guides: [Camera Docs](https://nativeview.org/docs/modules/camera) (colocated in
  `packages/modules/camera/docs/`)
- Runnable demo app: `packages/modules/camera/example/`

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
