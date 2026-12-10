# `nativeview-media-picker`

Zero-permission photo and video picker, embedded inline picker view, and OS system camera capture for Native View Engine.

## Overview

`nativeview-media-picker` provides two tiers of media selection without requesting photo-library permissions:

- **Tier 1 (Modal pick & system camera capture)**:
  - `pick_media(MediaPickerOptions)`: presents the platform's native media picker (`PHPickerViewController` on iOS, `MediaStore.ACTION_PICK_IMAGES` on Android, `<input type="file">` on Web, `NSOpenPanel` on macOS, `IFileOpenDialog` on Windows, `zenity` media dialog on Linux).
  - `capture_media(SystemCaptureOptions)`: launches the OS camera sheet (`UIImagePickerController` on iOS, `ACTION_IMAGE_CAPTURE` / `ACTION_VIDEO_CAPTURE` on Android, `<input type="file" capture>` on Web). On Android and Web this requires no runtime camera permission; on iOS Apple requires `NSCameraUsageDescription`.
- **Tier 2 (Embedded inline photo grid)**:
  - `open_embedded(EmbeddedPickerOptions)`, `update_embedded`, `deselect_items`, and `close_embedded` paired with the `MediaPicker` (`nv.media_picker`) presentation table.
  - Mounts an out-of-process `PHPickerViewController` (`.continuous` selection, `edgesWithoutContentMargins`) on iOS 17+ and provides an Android 14+/15+ `EmbeddedPhotoPickerRegistry` (`SurfaceView`) session manager, Flutter `NativeMediaPickerView` (`PlatformView`), and Web/Skia dropzone fallback.
  - On older OS versions, Web, and Desktop, check `capabilities().supports_embedded_picker` and fall back to Tier 1 `pick_media` or the built-in Web/Skia dropzone.

## Quick Start

```rust
use std::sync::Arc;
use nativeview_abi::SurfaceToken;
use nativeview_media_picker::{
    MediaFilter, MediaPickerAsyncBackend, MediaPickerBackend, MediaPickerOptions,
    MemoryMediaPicker,
};

let picker = Arc::new(MemoryMediaPicker::new());
let caps = picker.capabilities(SurfaceToken::NULL).expect("capabilities");
assert!(caps.supports_photo_picker);

picker.pick_media(
    SurfaceToken::NULL,
    MediaPickerOptions {
        filter: MediaFilter::ImagesAndVideos,
        max_selection: 5,
        ordered_selection: true,
        include_thumbnails: true,
        preselected_asset_ids: vec![],
    },
    Box::new(|result| {
        if let Ok(items) = result {
            for item in items {
                let _ = (item.asset_id, item.uri_or_path, item.mime_type);
            }
        }
    }),
);
```

## Progressive Inline Camera Upgrade

Apps that want an inline live camera viewfinder (once the user grants camera permission) can pair `nativeview-media-picker` with `nativeview-camera`'s `CameraPreviewTable` and `nativeview-motion`'s `SharedContentMode::LiveTransfer`. See `packages/modules/media-picker/example/` for a runnable showcase implementing both a multi-tab detent attachment sheet and a `+` attachment popover morph.

## Documentation

User-facing guides live in `packages/modules/media-picker/docs/` (`/modules/media-picker`).
