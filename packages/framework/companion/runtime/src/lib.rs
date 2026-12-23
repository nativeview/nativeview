//! Unified `staticlib` / `rlib` re-exporting `nv_runtime_get_interface` (from `nativeview-runtime`)
//! alongside every `nv_companion_*` C ABI symbol (from `nativeview-companion`) in a single archive
//! so native OS Companion shells avoid duplicate Rust `std` / panic-handler collisions.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

pub use nativeview_companion::c_api::{
    nv_companion_attach_dev_sheet, nv_companion_attach_primary, nv_companion_create,
    nv_companion_destroy, nv_companion_go_home, nv_companion_is_guest_active,
    nv_companion_last_error, nv_companion_open_url, nv_companion_poll, nv_companion_reload,
    NvCompanionHandle,
};
pub use nativeview_image::c_api::{
    nv_image_cache_cancel, nv_image_cache_create, nv_image_cache_deliver, nv_image_cache_destroy,
    nv_image_cache_fail, nv_image_cache_lookup, nv_image_cache_lookup_retained,
    nv_image_cache_peek_retained, nv_image_cache_stats, nv_image_cache_trim,
};
pub use nv_runtime::nv_runtime_get_interface;

#[repr(transparent)]
struct SyncFnPtr(*const ());

// SAFETY: Immutable function pointers stored purely to anchor exported C ABI symbols in the
// `staticlib` archive.
unsafe impl Sync for SyncFnPtr {}

/// Keeps `nv_runtime_get_interface`, every `nv_companion_*` symbol, and every `nv_image_cache_*`
/// symbol anchored in the `staticlib` archive even under aggressive dead-code stripping.
#[used]
static EXPORT_ANCHOR: [SyncFnPtr; 21] = [
    SyncFnPtr(nv_runtime_get_interface as *const ()),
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
    SyncFnPtr(nv_image_cache_create as *const ()),
    SyncFnPtr(nv_image_cache_destroy as *const ()),
    SyncFnPtr(nv_image_cache_lookup as *const ()),
    SyncFnPtr(nv_image_cache_deliver as *const ()),
    SyncFnPtr(nv_image_cache_fail as *const ()),
    SyncFnPtr(nv_image_cache_cancel as *const ()),
    SyncFnPtr(nv_image_cache_lookup_retained as *const ()),
    SyncFnPtr(nv_image_cache_peek_retained as *const ()),
    SyncFnPtr(nv_image_cache_stats as *const ()),
    SyncFnPtr(nv_image_cache_trim as *const ()),
];
