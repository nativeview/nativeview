# `nve-video-skia`

Thin Skia (`nve-backend-skia`) leaf adapter connecting `nve-video`'s `VideoPlayer` table to the
generic external-texture seam (`SkiaTableSystem::external_texture` + `ExternalFrameSource`).

## Role & API

- `video_uri_texture_id(uri)` maps a non-empty source URI to a deterministic `xxh64`-derived
  `ExternalTextureId`.
- `VideoFrameHub` wraps `nve_resources::external_frame::ExternalFrameHub` with optional per-node
  `NodeId -> ExternalTextureId` bindings and implements `ExternalFrameSource`.
- `VideoSkiaSystem` implements `SkiaTableSystem` for `VideoPlayer::slot()`, resolving either an
  explicit node binding or the node's `source_uri` to an `ExternalTextureBinding` with
  `ImageFit::Contain`.
- `register_video_skia(&mut SkiaTableRegistry, Arc<VideoFrameHub>)` wires both the table system
  and frame source in one call.

## Example

```rust
use std::sync::Arc;
use nve_backend_skia::SkiaTableRegistry;
use nve_video_skia::{register_video_skia, video_uri_texture_id, VideoFrameHub};

let hub = Arc::new(VideoFrameHub::new());
let mut registry = SkiaTableRegistry::new();
let _handle = register_video_skia(&mut registry, Arc::clone(&hub));
assert!(video_uri_texture_id("https://cdn.nve.dev/demo.mp4").is_valid());
```
