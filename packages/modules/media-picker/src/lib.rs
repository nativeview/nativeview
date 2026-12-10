//! Zero-permission native photo/video picker, embedded inline picker view, and system camera
//! capture (`packages/modules/media-picker`, `NV_MOD_MEDIA_PICKER_SERVICE_ID = 0x0021`,
//! `SLOT_MEDIA_PICKER`).
//!
//! Splits media picking into two composable tiers:
//! - **Tier 1 (Modal zero-permission pick & capture)**: `pick_media` (`PHPickerViewController`,
//!   Android `PickVisualMedia`, Web `<input type="file">`, desktop native panels) and
//!   `capture_media` (OS system camera sheet).
//! - **Tier 2 (Embedded inline photo grid)**: `open_embedded` / `update_embedded` /
//!   `deselect_items` / `close_embedded` paired with the slim [`MediaPicker`] (`"nv.media_picker"`)
//!   presentation table for iOS 17+ inline `PHPickerViewController` and Android 14+/15+
//!   `EmbeddedPhotoPickerProvider`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

/// Direct-FFI Rust bindings expanded from `src/spec.rs` via `#[nativeview_hybrid_spec]`.
pub mod spec;
/// Deterministic in-memory backend for headless tests and simulated previews.
pub mod memory;
/// Single-source selection bounds, validation policy, and Direct-FFI contract rules.
pub mod policy;
/// Slim presentation table (`nv.media_picker`) for Tier 2 embedded inline pickers.
pub mod table;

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

/// Exact C-ABI POD size in bytes of [`MediaPickerCapabilities`].
pub const MEDIA_PICKER_CAPABILITIES_REPR_C_LEN: usize = 8;

const _: () = {
    assert!(size_of::<MediaPickerCapabilities>() == MEDIA_PICKER_CAPABILITIES_REPR_C_LEN);
    assert!(align_of::<MediaPickerCapabilities>() == 1);
};

#[cfg(test)]
mod layout_locks {
    use core::mem::offset_of;

    use super::MediaPickerCapabilities;

    const _: () = {
        assert!(offset_of!(MediaPickerCapabilities, supports_photo_picker) == 0);
        assert!(offset_of!(MediaPickerCapabilities, supports_embedded_picker) == 1);
        assert!(offset_of!(MediaPickerCapabilities, supports_system_camera) == 2);
        assert!(offset_of!(MediaPickerCapabilities, supports_video) == 3);
        assert!(offset_of!(MediaPickerCapabilities, supports_multi_select) == 4);
        assert!(offset_of!(MediaPickerCapabilities, supports_ordered_selection) == 5);
        assert!(offset_of!(MediaPickerCapabilities, reserved0) == 6);
        assert!(offset_of!(MediaPickerCapabilities, reserved1) == 7);
    };
}

/// Typed discriminant for `NV_MOD_MEDIA_PICKER_SERVICE_ID` Direct-FFI push events.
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
