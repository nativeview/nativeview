# `nativeview-video-skia`

Thin Skia (`nativeview-backend-skia`) leaf adapter connecting `nativeview-video`'s `VideoPlayer` table to the
generic external-texture seam (`SkiaTableSystem::external_texture` + `ExternalFrameSource`).

## Role & API

- `video_session_texture_id(session_id)` maps a non-zero `session_id` to a namespaced
  `ExternalTextureId` (`VIDEO_TEXTURE_ID_TAG | session_id`, `0` -> `NONE`).
- `VideoFrameHub` wraps `nativeview_resources::external_frame::ExternalFrameHub` and implements
  `ExternalFrameSource`.
- `VideoSkiaSystem` implements `SkiaTableSystem` for `VideoPlayer::slot()`, reading
  `row.session_id()` and `row.fit()` lock-free in O(1) with zero heap allocations.
- `register_video_skia(&mut SkiaTableRegistry, Arc<VideoFrameHub>)` wires both the table system
  and frame source in one call.

## Example

```rust
use std::sync::Arc;
use nativeview_backend_skia::SkiaTableRegistry;
use nativeview_video_skia::{register_video_skia, video_session_texture_id, VideoFrameHub};

let hub = Arc::new(VideoFrameHub::new());
let mut registry = SkiaTableRegistry::new();
let _handle = register_video_skia(&mut registry, Arc::clone(&hub));
assert!(video_session_texture_id(1).is_valid());
```
