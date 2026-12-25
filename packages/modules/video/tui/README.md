<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-video-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-video-tui.svg)](https://crates.io/crates/nativeview-video-tui)
[![docs.rs](https://docs.rs/nativeview-video-tui/badge.svg)](https://docs.rs/nativeview-video-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-video-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/video/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-video-tui/latest/nativeview_video_tui/?search=TuiTableSystem) leaf adapter for `nativeview-video` (`nv.video_player`).

Presents live CPU-mappable video frames (`Rgba8`, `Bgra8`, `Nv12`, `P010`, `Yuv420_888`) from
[`VideoFrameHub`](https://docs.rs/nativeview-video-tui/latest/nativeview_video_tui/?search=VideoFrameHub) through [`TuiPainter::paint_raster_keyed`](https://docs.rs/nativeview-video-tui/latest/nativeview_video_tui/?search=TuiPainter%3A%3Apaint_raster_keyed) with object-fit
(`Contain`/`Cover`/`Fill`), optional bottom transport chrome, poster/placeholder fallback,
stdout-backpressure frame dropping via `stable_key`, and playback-gated
[`TuiTableSystem::is_time_varying`](https://docs.rs/nativeview-video-tui/latest/nativeview_video_tui/?search=TuiTableSystem%3A%3Ais_time_varying) ticks.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
