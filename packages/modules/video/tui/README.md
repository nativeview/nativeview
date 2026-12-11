# `nativeview-video-tui`

Terminal (`TuiTableSystem`) leaf for `nativeview-video` (`nv.video_player`).

## Overview

`VideoTuiSystem` presents live video playback frames published to `VideoTuiFrameHub` onto
`nativeview-backend-tui`:

- Decodes CPU-mappable `ExternalFrameLease` formats (`Rgba8`, `Bgra8`, `Nv12`, `P010`, `Yuv420_888`)
  via `nativeview_resources::external_frame::with_decoded_cpu_frame` into reusable scratch buffers
  (zero steady-state heap allocations).
- Respects `VideoResizeMode` (`Contain`, `Cover`, `Fill`) using `nativeview_media_fit::compute_placement`,
  cropping source frames for `Cover` and preserving aspect ratio in terminal cells for `Contain`.
- Submits frames through `TuiPainter::paint_raster_keyed` with a per-node `stable_key` so Kitty
  reuses one slot ID in place and `PixelPresenter` drops intermediate frames under stdout backpressure.
- Implements `may_be_time_varying` / `is_time_varying` gated on active session playback so idle or
  paused players do not burn CPU ticks.
- Renders a 1-row transport/status strip when `VideoPlayer::controls` is enabled and a framed poster
  or status placeholder when idle or waiting for frames.

## Usage

```rust,no_run
use std::sync::Arc;
use nativeview_backend_tui::TuiBackend;
use nativeview_video_tui::VideoTuiFrameHub;

let mut backend = TuiBackend::new(80, 24);
let hub = Arc::new(VideoTuiFrameHub::new());
nativeview_video_tui::register_on_with_hub(&mut backend, hub);
```
