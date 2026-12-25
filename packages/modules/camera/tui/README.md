<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-camera-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-camera-tui.svg)](https://crates.io/crates/nativeview-camera-tui)
[![docs.rs](https://docs.rs/nativeview-camera-tui/badge.svg)](https://docs.rs/nativeview-camera-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-camera-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/camera/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-camera-tui/latest/nativeview_camera_tui/?search=TuiTableSystem) leaf adapter for `nativeview-camera` (`nv.camera.preview`).

Presents live CPU-mappable camera frames (`Rgba8`, `Bgra8`, `Nv12`, `P010`, `Yuv420_888`) from
[`CameraFrameHub`](https://docs.rs/nativeview-camera-tui/latest/nativeview_camera_tui/?search=CameraFrameHub) through [`TuiPainter::paint_raster_keyed`](https://docs.rs/nativeview-camera-tui/latest/nativeview_camera_tui/?search=TuiPainter%3A%3Apaint_raster_keyed) with orientation rotation,
horizontal mirroring, object-fit (`Cover`/`Contain`/`Fill`), stdout-backpressure frame dropping,
streaming-gated [`TuiTableSystem::is_time_varying`](https://docs.rs/nativeview-camera-tui/latest/nativeview_camera_tui/?search=TuiTableSystem%3A%3Ais_time_varying), and a status placeholder when no camera
stream is active.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
