//! C ABI verified OTA asset reader (`nv_updater_read_verified_ota_asset` /
//! `nv_updater_free_buffer`) backed strictly by the currently committed active
//! [`VerifiedSlotAssetSource`].

use std::sync::{Arc, Mutex, OnceLock};

#[cfg(feature = "cabi")]
use nativeview_resources::{
    AssetError, AssetSource, decode_relative_asset_path, strip_uri_scheme,
};

use crate::ota::hot_swap::VerifiedSlotAssetSource;

#[cfg(feature = "cabi")]
const fn asset_status_code(name: &str) -> Option<i32> {
    let names = nativeview_assets::NV_ASSET_STATUS_NAMES;
    let target = name.as_bytes();
    let mut i = 0;
    while i < names.len() {
        let cand = names[i].as_bytes();
        if cand.len() == target.len() {
            let mut j = 0;
            while j < cand.len() && cand[j] == target[j] {
                j += 1;
            }
            if j == cand.len() {
                return Some(i as i32);
            }
        }
        i += 1;
    }
    None
}

#[cfg(feature = "cabi")]
macro_rules! nv_asset_status {
    ($ident:ident, $name:literal) => {
        const $ident: i32 = match asset_status_code($name) {
            Some(code) => code,
            None => -1,
        };
        const _: [(); 1] = [(); (asset_status_code($name).is_some()) as usize];
    };
}

#[cfg(feature = "cabi")]
nv_asset_status!(NV_ASSET_OK, "OK");
#[cfg(feature = "cabi")]
nv_asset_status!(NV_ASSET_NOT_HANDLED, "NOT_HANDLED");
#[cfg(feature = "cabi")]
nv_asset_status!(NV_ASSET_INVALID_URI, "INVALID_URI");
#[cfg(feature = "cabi")]
nv_asset_status!(NV_ASSET_INVALID_ENCODING, "INVALID_ENCODING");
#[cfg(feature = "cabi")]
nv_asset_status!(NV_ASSET_PATH_TRAVERSAL, "PATH_TRAVERSAL");
#[cfg(feature = "cabi")]
nv_asset_status!(NV_ASSET_NOT_FOUND, "NOT_FOUND");
#[cfg(feature = "cabi")]
nv_asset_status!(NV_ASSET_NOT_REGULAR_FILE, "NOT_REGULAR_FILE");
#[cfg(feature = "cabi")]
nv_asset_status!(NV_ASSET_TOO_LARGE, "TOO_LARGE");
#[cfg(feature = "cabi")]
nv_asset_status!(NV_ASSET_IO, "IO");

type ActiveOtaAssetsSlot = Option<(u64, Arc<VerifiedSlotAssetSource>)>;

fn active_committed_assets() -> &'static Mutex<ActiveOtaAssetsSlot> {
    static ASSETS: OnceLock<Mutex<ActiveOtaAssetsSlot>> = OnceLock::new();
    ASSETS.get_or_init(|| Mutex::new(None))
}

#[cfg(feature = "cabi")]
pub(crate) fn set_active_committed_assets(entry: ActiveOtaAssetsSlot) {
    *active_committed_assets()
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = entry;
}

pub(crate) fn clear_active_committed_assets(match_token: Option<u64>) {
    let mut active = active_committed_assets()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if match_token.is_none_or(|tok| tok == 0 || active.as_ref().is_some_and(|(t, _)| *t == tok)) {
        *active = None;
    }
}

/// Reads an `asset://` URI strictly from the currently committed active [`VerifiedSlotAssetSource`]
/// (verifying exact `assets.nvmanifest` SHA-256 and `max_bytes`), returning an `NvAssetStatus` code:
/// - `NV_ASSET_OK (0)`: allocated buffer returned in `*out_buf` / `*out_len` (caller frees with
///   [`nv_updater_free_buffer`]).
/// - `NV_ASSET_NOT_FOUND (5)` / `NV_ASSET_NOT_HANDLED (1)`: not overridden by the active OTA slot;
///   callers may fall through to bundled assets.
/// - Any other status (`NV_ASSET_PATH_TRAVERSAL`, `NV_ASSET_TOO_LARGE`, `NV_ASSET_IO`, etc.): fail
///   closed without falling through.
///
/// # Safety
/// `uri_ptr..uri_len` must be valid readable UTF-8 when `uri_len > 0`. `out_buf` and `out_len`
/// must be valid non-null writable pointers; `out_size` is optional (nullable).
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_read_verified_ota_asset(
    uri_ptr: *const u8,
    uri_len: usize,
    max_bytes: u64,
    out_buf: *mut *mut u8,
    out_len: *mut usize,
    out_size: *mut u64,
) -> i32 {
    if !out_buf.is_null() {
        // SAFETY: Non-null caller output pointer.
        unsafe { *out_buf = core::ptr::null_mut(); }
    }
    if !out_len.is_null() {
        // SAFETY: Non-null caller output pointer.
        unsafe { *out_len = 0; }
    }
    if !out_size.is_null() {
        // SAFETY: Non-null caller output pointer.
        unsafe { *out_size = 0; }
    }
    if out_buf.is_null() || out_len.is_null() || uri_ptr.is_null() || uri_len == 0 {
        return NV_ASSET_INVALID_URI;
    }
    // SAFETY: Caller guarantees `uri_ptr..uri_len` is valid readable memory.
    let Ok(uri) = core::str::from_utf8(unsafe { core::slice::from_raw_parts(uri_ptr, uri_len) })
    else {
        return NV_ASSET_INVALID_ENCODING;
    };
    let Some(rel) = strip_uri_scheme(uri, "asset://") else {
        return NV_ASSET_NOT_HANDLED;
    };
    let clean = match decode_relative_asset_path(rel) {
        Ok(p) => p,
        Err(AssetError::InvalidEncoding) => return NV_ASSET_INVALID_ENCODING,
        Err(AssetError::PathTraversal) => return NV_ASSET_PATH_TRAVERSAL,
        Err(_) => return NV_ASSET_INVALID_URI,
    };
    let Some(src) = active_committed_assets()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|(_, s)| Arc::clone(s))
    else {
        return NV_ASSET_NOT_FOUND;
    };
    if !src.contains_declared(&clean) {
        return NV_ASSET_NOT_FOUND;
    }
    match src.load(uri) {
        Some(Ok(payload)) => {
            let actual_len = payload.bytes.len() as u64;
            if !out_size.is_null() {
                // SAFETY: Non-null caller output pointer.
                unsafe { *out_size = actual_len; }
            }
            if actual_len > max_bytes {
                return NV_ASSET_TOO_LARGE;
            }
            if payload.bytes.is_empty() {
                return NV_ASSET_OK;
            }
            let boxed: Box<[u8]> = payload.bytes.to_vec().into_boxed_slice();
            let len = boxed.len();
            let raw_ptr = Box::into_raw(boxed).cast::<u8>();
            // SAFETY: Verified non-null caller output pointers.
            unsafe {
                *out_buf = raw_ptr;
                *out_len = len;
            }
            NV_ASSET_OK
        }
        Some(Err(AssetError::TooLarge { size, .. })) => {
            if !out_size.is_null() {
                // SAFETY: Non-null caller output pointer.
                unsafe { *out_size = size as u64; }
            }
            NV_ASSET_TOO_LARGE
        }
        Some(Err(AssetError::PathTraversal)) => NV_ASSET_PATH_TRAVERSAL,
        Some(Err(AssetError::InvalidEncoding)) => NV_ASSET_INVALID_ENCODING,
        Some(Err(AssetError::InvalidUri(_))) => NV_ASSET_INVALID_URI,
        Some(Err(AssetError::NotRegularFile)) => NV_ASSET_NOT_REGULAR_FILE,
        Some(Err(_)) | None => NV_ASSET_IO,
    }
}

/// Frees a byte buffer previously allocated and returned by [`nv_updater_read_verified_ota_asset`].
///
/// # Safety
/// `(ptr, len)` must either be `(NULL, 0)` or the exact pair returned by a successful call to
/// [`nv_updater_read_verified_ota_asset`], freed at most once.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_free_buffer(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    // SAFETY: Reconstructs the exact `Box<[u8]>` created by `nv_updater_read_verified_ota_asset`.
    unsafe {
        let _ = Box::from_raw(core::ptr::slice_from_raw_parts_mut(ptr, len));
    }
}
