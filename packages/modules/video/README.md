<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-video`

[![Workspace Module](https://img.shields.io/badge/nativeview-capability%20module-2563eb.svg)](https://nativeview.org/docs/modules)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Standalone opt-in capability module for **[Native View Engine](https://nativeview.org)**.

[Module Docs](https://nativeview.org/docs/modules/video) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/video)

Cross-platform video playback for Native View Engine.

`nativeview-video` splits playback into a synchronous control plane (`DirectVideoClient`,
`VideoBackend`, `MemoryVideo`) for session lifecycle, seeking, audio/rate controls, and
push events (`VideoEvent`), and a slim presentation table (`VideoPlayer`) that binds a live
`session_id` to a layout node with aspect fit (`VideoResizeMode`), texture sampling
(`ImageSampling`), poster, and SSR bootstrap fields. Single-source media URI and parameter
validation live in `policy`.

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
| **Web (WASM)** | `nativeview-video-web` (`HTMLVideoElement`, allows `blob:` URIs) |
| **Skia / Flutter** | `nativeview-video-skia` (`VideoFrameHub`) and `nativeview_video_flutter` |
| **Tests** | `MemoryVideo` |

Full task-oriented guides live in `packages/modules/video/docs/`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
