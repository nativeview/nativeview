//! Zero-permission native photo and video picker, embedded inline photo grid, and OS system
//! camera capture.
//!
//! `nativeview-media-picker` splits media selection into two tiers so apps never need broad
//! photo-library permissions:
//!
//! - **Tier 1 (Modal pick & system camera capture)**: [`MediaPickerAsyncBackend::pick_media`]
//!   presents the platform picker (`PHPickerViewController` on iOS, `MediaStore.ACTION_PICK_IMAGES`
//!   on Android, `<input type="file">` on Web, `NSOpenPanel` on macOS, `IFileOpenDialog` on
//!   Windows, `zenity` on Linux) and [`MediaPickerAsyncBackend::capture_media`] launches the OS
//!   camera sheet.
//! - **Tier 2 (Embedded inline photo grid)**: [`MediaPickerBackend::open_embedded`],
//!   [`MediaPickerBackend::update_embedded`], [`MediaPickerBackend::deselect_items`], and
//!   [`MediaPickerBackend::close_embedded`] paired with the [`MediaPicker`] (`"nv.media_picker"`)
//!   presentation table mount an inline picker on iOS 17+ (`PHPickerViewController`) and
//!   Android 14+/15+ (`EmbeddedPhotoPickerProvider`), with dropzone/modal fallbacks elsewhere.
//!
//! # Quickstart
//!
//! ```rust
//! use std::sync::{Arc, Mutex};
//! use nativeview_abi::SurfaceToken;
//! use nativeview_media_picker::{
//!     MediaFilter, MediaKind, MediaPickerAsyncBackend, MediaPickerBackend, MediaPickerOptions,
//!     MemoryMediaPicker, PickedMedia,
//! };
//!
//! fn main() {
//!     let picker = MemoryMediaPicker::new();
//!     let caps = picker.capabilities(SurfaceToken::NULL).expect("capabilities");
//!     assert!(caps.supports_photo_picker);
//!
//!     picker.enqueue_pick_result(Ok(vec![PickedMedia {
//!         asset_id: "photo-1".into(),
//!         uri_or_path: "file:///tmp/photo.jpg".into(),
//!         mime_type: "image/jpeg".into(),
//!         kind: MediaKind::Image,
//!         width: 1920,
//!         height: 1080,
//!         duration_ms: 0,
//!         file_size_bytes: 245_760,
//!         thumbnail_uri: None,
//!     }]));
//!
//!     let picked = Arc::new(Mutex::new(Vec::new()));
//!     let picked_cb = picked.clone();
//!     picker.pick_media(
//!         SurfaceToken::NULL,
//!         MediaPickerOptions {
//!             filter: MediaFilter::ImagesAndVideos,
//!             max_selection: 5,
//!             ordered_selection: true,
//!             include_thumbnails: true,
//!             preselected_asset_ids: Vec::new(),
//!         },
//!         Box::new(move |result| {
//!             if let Ok(items) = result {
//!                 *picked_cb.lock().expect("lock") = items;
//!             }
//!         }),
//!     );
//!     assert_eq!(picked.lock().expect("lock").len(), 1);
//! }
//! ```
//!
//! # Platforms & Guides
//!
//! Full platform notes, embedded inline picker lifecycle, progressive camera upgrade, and
//! headless testing guides live in `packages/modules/media-picker/docs/`.

/// Direct-FFI Rust bindings expanded from `src/spec.rs` via `#[nativeview_hybrid_spec]`.
pub mod spec;
/// Deterministic in-memory backend for headless tests and simulated previews.
pub mod memory;
/// Single-source selection bounds, validation policy, and Direct-FFI contract rules.
pub mod policy;
/// Slim presentation table (`nv.media_picker`) for Tier 2 embedded inline pickers.
pub mod table;
/// Opt-in NativeView DevTools media-picker simulator plugin (`devtools` feature).
#[cfg(feature = "devtools")]
pub mod devtools;

use core::mem::{align_of, size_of};

use nativeview_host_services::{ServiceSlot, ServiceSlotId, SLOT_MEDIA_PICKER};

pub use memory::{MemoryEmbeddedSessionSnapshot, MemoryMediaPicker, MemoryMediaPickerEvent};
pub use policy::{
    validate_asset_ids, validate_capture_options, validate_embedded_options,
    validate_picker_options, MediaPickerRules, MEDIA_PICKER_MAX_ASSET_IDS,
    MEDIA_PICKER_MAX_ASSET_ID_BYTES, MEDIA_PICKER_MAX_SELECTION, MEDIA_PICKER_MAX_URI_BYTES,
    MEDIA_PICKER_MAX_VIDEO_DURATION_SECS, MEDIA_PICKER_POLICY,
};
pub use spec::{
    box_media_picker_host_ops, decode_media_picker_embedded_closed, decode_media_picker_error,
    decode_media_picker_selection_changed, emit_media_picker_embedded_closed,
    emit_media_picker_error, emit_media_picker_selection_changed,
    register_media_picker_wire_bridge, DirectMediaPickerClient, EmbeddedCloseReason,
    EmbeddedPickerOptions, MediaCameraFacing, MediaCaptureMode, MediaFilter, MediaKind,
    MediaPickerAsyncBackend, MediaPickerBackend, MediaPickerCapabilities, MediaPickerContract,
    MediaPickerEmbeddedClosedEvent, MediaPickerErrorEvent, MediaPickerOptions,
    MediaPickerProvider, MediaPickerSelectionChangedEvent, MediaPickerService,
    NvModMediaPickerHostOps, PickedMedia, SystemCaptureOptions,
    NV_MOD_MEDIA_PICKER_EVENT_EMBEDDED_CLOSED, NV_MOD_MEDIA_PICKER_EVENT_ERROR,
    NV_MOD_MEDIA_PICKER_EVENT_SELECTION_CHANGED, NV_MOD_MEDIA_PICKER_SCHEMA_HASH,
    NV_MOD_MEDIA_PICKER_SERVICE_ID,
};
pub use table::MediaPicker;
#[cfg(feature = "devtools")]
pub use devtools::{
    MEDIA_PICKER_PLUGIN_ID, media_picker_devtools_plugin, register_media_picker_devtools,
};

/// Exact C-ABI POD size in bytes of [`MediaPickerCapabilities`].
pub const MEDIA_PICKER_CAPABILITIES_REPR_C_LEN: usize = 8;

const _: () = {
    assert!(size_of::<MediaPickerCapabilities>() == MEDIA_PICKER_CAPABILITIES_REPR_C_LEN);
    assert!(align_of::<MediaPickerCapabilities>() == 1);
    assert!(core::mem::offset_of!(MediaPickerCapabilities, supports_photo_picker) == 0);
    assert!(core::mem::offset_of!(MediaPickerCapabilities, supports_embedded_picker) == 1);
    assert!(core::mem::offset_of!(MediaPickerCapabilities, supports_system_camera) == 2);
    assert!(core::mem::offset_of!(MediaPickerCapabilities, supports_video) == 3);
    assert!(core::mem::offset_of!(MediaPickerCapabilities, supports_multi_select) == 4);
    assert!(core::mem::offset_of!(MediaPickerCapabilities, supports_ordered_selection) == 5);
    assert!(core::mem::offset_of!(MediaPickerCapabilities, reserved0) == 6);
    assert!(core::mem::offset_of!(MediaPickerCapabilities, reserved1) == 7);
};

/// Typed discriminant for `MediaPicker` Direct-FFI push events.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nativeview_abi::ReprEnum)]
pub enum MediaPickerEventKind {
    SelectionChanged = 1,
    EmbeddedClosed = 2,
    Error = 3,
}

const _: () = {
    assert!(
        MediaPickerEventKind::SelectionChanged as u32
            == NV_MOD_MEDIA_PICKER_EVENT_SELECTION_CHANGED
    );
    assert!(
        MediaPickerEventKind::EmbeddedClosed as u32 == NV_MOD_MEDIA_PICKER_EVENT_EMBEDDED_CLOSED
    );
    assert!(MediaPickerEventKind::Error as u32 == NV_MOD_MEDIA_PICKER_EVENT_ERROR);
};

impl ServiceSlot for MediaPickerService {
    const SLOT: ServiceSlotId = SLOT_MEDIA_PICKER;
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}
    #[doc = include_str!("../docs/embedded-picker.mdx")]
    mod embedded_picker {}
    #[doc = include_str!("../docs/progressive-camera-upgrade.mdx")]
    mod progressive_camera_upgrade {}
    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}
