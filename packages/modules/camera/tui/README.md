# `nativeview-camera-tui`

Terminal (`TuiTableSystem`) leaf for `nativeview-camera` (`nv.camera.preview`).

## Overview

`CameraTuiSystem` presents live camera preview frames published to `CameraTuiFrameHub` onto
`nativeview-backend-tui`:

- Decodes CPU-mappable `ExternalFrameLease` formats (`Rgba8`, `Bgra8`, `Nv12`, `P010`, `Yuv420_888`)
  via `nativeview_resources::external_frame::with_decoded_cpu_frame` into reusable scratch buffers
  (zero steady-state heap allocations).
- Applies `CameraOrientationLock` (`Auto`, `Portrait`, `LandscapeLeft`, `LandscapeRight`,
  `PortraitUpsideDown`), `CameraMirrorMode` (`Auto`, `Never`, `Always`), and `CameraResizeMode`
  (`Cover`, `Contain`, `Fill`).
- Submits frames via `TuiPainter::paint_raster_keyed` with a per-node `stable_key` so Kitty reuses
  one slot ID in place and `PixelPresenter` drops intermediate frames under stdout backpressure.
- Implements `may_be_time_varying` / `is_time_varying` gated on active session streaming so stopped
  or missing cameras do not burn idle CPU.
- Renders a framed status placeholder when `session_id == 0` or before the first camera frame arrives.

## Usage

```rust,no_run
use std::sync::Arc;
use nativeview_backend_tui::TuiBackend;
use nativeview_camera_tui::CameraTuiFrameHub;

let mut backend = TuiBackend::new(80, 24);
let hub = Arc::new(CameraTuiFrameHub::new());
nativeview_camera_tui::register_on_with_hub(&mut backend, hub);
```
