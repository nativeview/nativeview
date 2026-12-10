<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-media-picker`

[![crates.io](https://img.shields.io/crates/v/nativeview-media-picker.svg)](https://crates.io/crates/nativeview-media-picker)
[![docs.rs](https://docs.rs/nativeview-media-picker/badge.svg)](https://docs.rs/nativeview-media-picker)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/media-picker) · [API Reference](https://docs.rs/nativeview-media-picker) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/media-picker)

Zero-permission native photo and video picker, embedded inline photo grid, and OS system
camera capture.

`nativeview-media-picker` splits media selection into two tiers so apps never need broad
photo-library permissions:

- **Tier 1 (Modal pick & system camera capture)**: [`MediaPickerAsyncBackend::pick_media`](https://docs.rs/nativeview-media-picker/latest/nativeview_media_picker/?search=MediaPickerAsyncBackend%3A%3Apick_media)
  presents the platform picker (`PHPickerViewController` on iOS, `MediaStore.ACTION_PICK_IMAGES`
  on Android, `<input type="file">` on Web, `NSOpenPanel` on macOS, `IFileOpenDialog` on
  Windows, `zenity` on Linux) and [`MediaPickerAsyncBackend::capture_media`](https://docs.rs/nativeview-media-picker/latest/nativeview_media_picker/?search=MediaPickerAsyncBackend%3A%3Acapture_media) launches the OS
  camera sheet.
- **Tier 2 (Embedded inline photo grid)**: [`MediaPickerBackend::open_embedded`](https://docs.rs/nativeview-media-picker/latest/nativeview_media_picker/?search=MediaPickerBackend%3A%3Aopen_embedded),
  [`MediaPickerBackend::update_embedded`](https://docs.rs/nativeview-media-picker/latest/nativeview_media_picker/?search=MediaPickerBackend%3A%3Aupdate_embedded), [`MediaPickerBackend::deselect_items`](https://docs.rs/nativeview-media-picker/latest/nativeview_media_picker/?search=MediaPickerBackend%3A%3Adeselect_items), and
  [`MediaPickerBackend::close_embedded`](https://docs.rs/nativeview-media-picker/latest/nativeview_media_picker/?search=MediaPickerBackend%3A%3Aclose_embedded) paired with the [`MediaPicker`](https://docs.rs/nativeview-media-picker/latest/nativeview_media_picker/?search=MediaPicker) (`"nv.media_picker"`)
  presentation table mount an inline picker on iOS 17+ (`PHPickerViewController`) and
  Android 14+/15+ (`EmbeddedPhotoPickerProvider`), with dropzone/modal fallbacks elsewhere.

# Quickstart

```rust
use std::sync::{Arc, Mutex};
use nativeview_abi::SurfaceToken;
use nativeview_media_picker::{
    MediaFilter, MediaKind, MediaPickerAsyncBackend, MediaPickerBackend, MediaPickerOptions,
    MemoryMediaPicker, PickedMedia,
};

fn main() {
    let picker = MemoryMediaPicker::new();
    let caps = picker.capabilities(SurfaceToken::NULL).expect("capabilities");
    assert!(caps.supports_photo_picker);

    picker.enqueue_pick_result(Ok(vec![PickedMedia {
        asset_id: "photo-1".into(),
        uri_or_path: "file:///tmp/photo.jpg".into(),
        mime_type: "image/jpeg".into(),
        kind: MediaKind::Image,
        width: 1920,
        height: 1080,
        duration_ms: 0,
        file_size_bytes: 245_760,
        thumbnail_uri: None,
    }]));

    let picked = Arc::new(Mutex::new(Vec::new()));
    let picked_cb = picked.clone();
    picker.pick_media(
        SurfaceToken::NULL,
        MediaPickerOptions {
            filter: MediaFilter::ImagesAndVideos,
            max_selection: 5,
            ordered_selection: true,
            include_thumbnails: true,
            preselected_asset_ids: Vec::new(),
        },
        Box::new(move |result| {
            if let Ok(items) = result {
                *picked_cb.lock().expect("lock") = items;
            }
        }),
    );
    assert_eq!(picked.lock().expect("lock").len(), 1);
}
```

# Platforms & Guides

Full platform notes, embedded inline picker lifecycle, progressive camera upgrade, and
headless testing guides live in `packages/modules/media-picker/docs/`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
