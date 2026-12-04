# `nativeview-camera-skia`

Thin Skia (`nativeview-backend-skia`) leaf adapter connecting `nativeview-camera`'s `CameraPreviewTable` to the
generic external-texture seam (`SkiaTableSystem::external_texture` + `ExternalFrameSource`).

## Role & API

- `camera_session_texture_id(session_id)` maps a non-zero camera session ID to a namespaced
  `ExternalTextureId`.
- `CameraFrameHub` wraps `nativeview_resources::external_frame::ExternalFrameHub` and implements
  `ExternalFrameSource` for live camera preview frame handoff.
- `CameraSkiaSystem` implements `SkiaTableSystem` for `CameraPreviewTable::slot()`, translating
  `session_id`, `fit`, `mirror`, and `orientation_lock` into an `ExternalTextureBinding` without
  recording into `PluginPictureCache`.
- `register_camera_skia(&mut SkiaTableRegistry, Arc<CameraFrameHub>)` wires both the table system
  and frame source in one call.

## Example

```rust
use std::sync::Arc;
use nativeview_backend_skia::SkiaTableRegistry;
use nativeview_camera_skia::{camera_session_texture_id, register_camera_skia, CameraFrameHub};

let hub = Arc::new(CameraFrameHub::new());
let mut registry = SkiaTableRegistry::new();
let _handle = register_camera_skia(&mut registry, Arc::clone(&hub));
assert!(camera_session_texture_id(1).is_valid());
```
