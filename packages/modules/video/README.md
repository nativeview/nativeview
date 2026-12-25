<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-video`

[![crates.io](https://img.shields.io/crates/v/nativeview-video.svg)](https://crates.io/crates/nativeview-video)
[![docs.rs](https://docs.rs/nativeview-video/badge.svg)](https://docs.rs/nativeview-video)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/video) · [API Reference](https://docs.rs/nativeview-video) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/video)

Cross-platform video playback for Native View Engine.

`nativeview-video` splits playback into a synchronous control plane ([`DirectVideoClient`](https://docs.rs/nativeview-video/latest/nativeview_video/?search=DirectVideoClient),
[`VideoBackend`](https://docs.rs/nativeview-video/latest/nativeview_video/?search=VideoBackend), [`MemoryVideo`](https://docs.rs/nativeview-video/latest/nativeview_video/?search=MemoryVideo)) for session lifecycle, seeking, audio/rate controls, and
push events ([`VideoEvent`](https://docs.rs/nativeview-video/latest/nativeview_video/?search=VideoEvent)), and a slim presentation table ([`VideoPlayer`](https://docs.rs/nativeview-video/latest/nativeview_video/?search=VideoPlayer)) that binds a live
`session_id` to a layout node with aspect fit ([`VideoResizeMode`](https://docs.rs/nativeview-video/latest/nativeview_video/?search=VideoResizeMode)), texture sampling
([`ImageSampling`](https://docs.rs/nativeview-video/latest/nativeview_video/?search=ImageSampling)), poster, and SSR bootstrap fields. Single-source media URI and parameter
validation live in [`policy`](https://docs.rs/nativeview-video/latest/nativeview_video/?search=policy).

## Quickstart

```rust
use nativeview_abi::{NvModStatus, SurfaceId, SurfaceToken};
use nativeview_video::{MemoryVideo, VideoBackend, VideoPlaybackState, VideoPlayerConfig};

fn main() -> Result<(), NvModStatus> {
    let backend = MemoryVideo::new();
    let surface = SurfaceToken::new(SurfaceId::new(1, 0), 1);

    let sid = backend.create_session(
        surface,
        VideoPlayerConfig {
            source_uri: "https://cdn.example.com/clip.mp4".to_owned(),
            autoplay: false,
            muted: true,
            looping: false,
            allow_background_audio: false,
            volume: 0.8,
            playback_rate: 1.0,
            progress_interval_ms: 250,
        },
    )?;
    backend.play(surface, sid)?;
    backend.seek_ms(surface, sid, 15_000)?;

    let snap = backend.playback_state(surface, sid)?;
    assert_eq!(snap.state, VideoPlaybackState::Playing);
    assert_eq!(snap.position_ms, 15_000);
    backend.close_session(surface, sid)?;
    Ok(())
}
```

## Platform Support

| Platform | Backend |
| :--- | :--- |
| **iOS & macOS** | AVFoundation (`AVPlayer` + `AVPlayerLayer`; watchOS reports `supported = false`) |
| **Android** | `android.media.MediaPlayer` + `SurfaceView` (rate control on API 23+) |
| **Windows** | Media Foundation (`mfplay.dll` / `IMFPMediaPlayer`) |
| **Linux (GTK4 / Qt 6)** | GStreamer 1.0 (`playbin3`/`playbin`) or Qt Multimedia (`QMediaPlayer`) |
| **Web (WASM)** | `nativeview-video-web` (`HTMLVideoElement`, allows `blob:` and `/path` URIs) |
| **Skia / Flutter** | `nativeview-video-skia` (`VideoFrameHub`) and `nativeview_video_flutter` |
| **Tests** | [`MemoryVideo`](https://docs.rs/nativeview-video/latest/nativeview_video/?search=MemoryVideo) |

Full task-oriented guides live in `packages/modules/video/docs/`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
