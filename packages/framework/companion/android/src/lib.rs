//! Unified Android Companion `staticlib` / `cdylib` (`libnv_companion_android.a` linked into
//! `libnv_android_shell.so` via `-DNV_ENABLE_COMPANION=ON`, plus standalone `cdylib` for JVM tests)
//! combining:
//! - `nativeview-runtime` (`nv_runtime_get_interface`, `nv_runtime_register_wire_bridge`, box-shape
//!   and linking helpers so `libnv_android_shell.so` owns one single runtime & `DirectHostRegistry`)
//! - `nativeview-companion` (`nv_companion_*` C ABI)
//! - JNI entrypoints for `io.github.nativeview.companion.NvCompanionBridge`
//! - Pure-Rust `rqrr` QR decode JNI entrypoint for `io.github.nativeview.camera.NativeBarcodeDecoder`
//! - SSRF-hardened Rust `DirectHttpEngine` (`0x0023`) registration.

#![warn(missing_docs)]

pub mod bridge;
pub mod http_host;
pub mod jni_sys;
pub mod qr_jni;

pub use bridge::{
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeAttachDevSheet,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeAttachPrimary,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeCreate,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeDestroy,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeGoHome,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeIsGuestActive,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeLastError,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeOpenUrl,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativePoll,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeRegisterHttpHost,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeReload,
    Java_io_github_nativeview_companion_NvCompanionBridge_nativeUnregisterHttpHost,
};
pub use http_host::{register_http_host, unregister_http_host};
pub use nativeview_camera::barcode::nv_camera_decode_qr_luma_strided_into;
pub use nativeview_companion::c_api::{
    nv_companion_attach_dev_sheet, nv_companion_attach_primary, nv_companion_create,
    nv_companion_destroy, nv_companion_go_home, nv_companion_is_guest_active,
    nv_companion_last_error, nv_companion_open_url, nv_companion_poll, nv_companion_reload,
    NvCompanionHandle,
};
pub use nv_runtime::c_api::box_shape::{
    nv_box_shape_contains_point, nv_box_shape_offsets_exactly, nv_box_shape_rect_radii,
    nv_box_shape_resolve,
};
pub use nv_runtime::c_api::url_queue::{
    nv_linking_queue_clear, nv_linking_queue_create, nv_linking_queue_destroy,
    nv_linking_queue_discard_surface, nv_linking_queue_enqueue, nv_linking_queue_len,
    nv_linking_queue_take, nv_linking_validate_url,
};
pub use nv_runtime::{nv_runtime_get_interface, nv_runtime_register_wire_bridge};
pub use qr_jni::Java_io_github_nativeview_camera_NativeBarcodeDecoder_nativeDecodeQrLumaDirect;

#[repr(transparent)]
struct SyncFnPtr(*const ());

// SAFETY: Immutable function pointers anchored solely to prevent dead-code stripping in the
// `cdylib` symbol table.
unsafe impl Sync for SyncFnPtr {}

/// Anchors every `nv_runtime_*`, `nv_companion_*`, camera barcode, and JNI entrypoint in the
/// unified `libnv_android_shell.so` / `libnv_companion_android` dynamic symbol table.
#[used]
static EXPORT_ANCHOR: [SyncFnPtr; 38] = [
    SyncFnPtr(nv_runtime_get_interface as *const ()),
    SyncFnPtr(nv_runtime_register_wire_bridge as *const ()),
    SyncFnPtr(nv_box_shape_resolve as *const ()),
    SyncFnPtr(nv_box_shape_contains_point as *const ()),
    SyncFnPtr(nv_box_shape_offsets_exactly as *const ()),
    SyncFnPtr(nv_box_shape_rect_radii as *const ()),
    SyncFnPtr(nv_linking_queue_create as *const ()),
    SyncFnPtr(nv_linking_queue_destroy as *const ()),
    SyncFnPtr(nv_linking_queue_enqueue as *const ()),
    SyncFnPtr(nv_linking_queue_take as *const ()),
    SyncFnPtr(nv_linking_queue_clear as *const ()),
    SyncFnPtr(nv_linking_queue_discard_surface as *const ()),
    SyncFnPtr(nv_linking_queue_len as *const ()),
    SyncFnPtr(nv_linking_validate_url as *const ()),
    SyncFnPtr(nv_companion_create as *const ()),
    SyncFnPtr(nv_companion_destroy as *const ()),
    SyncFnPtr(nv_companion_attach_primary as *const ()),
    SyncFnPtr(nv_companion_attach_dev_sheet as *const ()),
    SyncFnPtr(nv_companion_open_url as *const ()),
    SyncFnPtr(nv_companion_go_home as *const ()),
    SyncFnPtr(nv_companion_reload as *const ()),
    SyncFnPtr(nv_companion_is_guest_active as *const ()),
    SyncFnPtr(nv_companion_poll as *const ()),
    SyncFnPtr(nv_companion_last_error as *const ()),
    SyncFnPtr(nv_camera_decode_qr_luma_strided_into as *const ()),
    SyncFnPtr(Java_io_github_nativeview_companion_NvCompanionBridge_nativeCreate as *const ()),
    SyncFnPtr(Java_io_github_nativeview_companion_NvCompanionBridge_nativeDestroy as *const ()),
    SyncFnPtr(
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeAttachPrimary as *const (),
    ),
    SyncFnPtr(
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeAttachDevSheet as *const (),
    ),
    SyncFnPtr(Java_io_github_nativeview_companion_NvCompanionBridge_nativeOpenUrl as *const ()),
    SyncFnPtr(Java_io_github_nativeview_companion_NvCompanionBridge_nativeGoHome as *const ()),
    SyncFnPtr(Java_io_github_nativeview_companion_NvCompanionBridge_nativeReload as *const ()),
    SyncFnPtr(
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeIsGuestActive as *const (),
    ),
    SyncFnPtr(Java_io_github_nativeview_companion_NvCompanionBridge_nativePoll as *const ()),
    SyncFnPtr(Java_io_github_nativeview_companion_NvCompanionBridge_nativeLastError as *const ()),
    SyncFnPtr(
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeRegisterHttpHost as *const (),
    ),
    SyncFnPtr(
        Java_io_github_nativeview_companion_NvCompanionBridge_nativeUnregisterHttpHost as *const (),
    ),
    SyncFnPtr(
        Java_io_github_nativeview_camera_NativeBarcodeDecoder_nativeDecodeQrLumaDirect as *const (),
    ),
];
