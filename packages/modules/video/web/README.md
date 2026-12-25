<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-video-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-video-web.svg)](https://crates.io/crates/nativeview-video-web)
[![docs.rs](https://docs.rs/nativeview-video-web/badge.svg)](https://docs.rs/nativeview-video-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-video-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/video/web)

Browser leaf of `nativeview-video` (`NV_MOD_VIDEO_SERVICE_ID = 0x001C`, `nv.video_player`):
- Generated `export_video_web_host!` binding (ADR-018) over `js/host.js` + single-sourced
  `nv_video_policy.generated.js`, whose `HTMLVideoElement` controller implements `VideoProvider`.
- Zero-state [`VideoWebSystem`](https://docs.rs/nativeview-video-web/latest/nativeview_video_web/?search=VideoWebSystem) DOM / SSR presentation adapter of `VideoPlayer`.

[`WebVideo`](https://docs.rs/nativeview-video-web/latest/nativeview_video_web/?search=WebVideo) is `WebVideoHost` on `wasm32` and [`nativeview_video::MemoryVideo`](https://docs.rs/nativeview-video/latest/nativeview_video/?search=MemoryVideo) elsewhere
(native tests of web hosts): hosts create it with [`web_video`](https://docs.rs/nativeview-video-web/latest/nativeview_video_web/?search=web_video), box it with
[`web_video_host_ops`](https://docs.rs/nativeview-video-web/latest/nativeview_video_web/?search=web_video_host_ops), and route its events with [`subscribe_web_video`](https://docs.rs/nativeview-video-web/latest/nativeview_video_web/?search=subscribe_web_video).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
