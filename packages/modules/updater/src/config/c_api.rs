//! Embedded config, default writable data dir, and store-hint C ABI accessors.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[cfg(feature = "cabi")]
use nativeview_abi::{NvHostStatus, NvModStatus};

use crate::config::UpdaterRuntimeConfig;
use crate::error::UpdaterError;
use crate::policy::MAX_MANIFEST_BYTES;

static EMBEDDED_CONFIG_JSON: Mutex<Option<Vec<u8>>> = Mutex::new(None);
static DEFAULT_DATA_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static RUNTIME_APP_STORE_ID: Mutex<Option<String>> = Mutex::new(None);
static RUNTIME_MSIX_URI: Mutex<Option<String>> = Mutex::new(None);

pub(super) fn embedded_config_bytes() -> Option<Vec<u8>> {
    EMBEDDED_CONFIG_JSON
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Registers (or clears with `None`) an in-memory embedded `nv_updater_config.json` payload
/// supplied by mobile/embedded hosts (such as Android `AssetManager`) before engine creation.
pub fn set_embedded_config_json(raw: Option<&[u8]>) -> Result<(), UpdaterError> {
    let next = match raw {
        Some(bytes) if !bytes.is_empty() => {
            if bytes.len() > MAX_MANIFEST_BYTES as usize {
                return Err(UpdaterError::PayloadTooLarge {
                    actual: bytes.len() as u64,
                    max: u64::from(MAX_MANIFEST_BYTES),
                });
            }
            let _ = UpdaterRuntimeConfig::from_json_bytes(bytes)?;
            Some(bytes.to_vec())
        }
        _ => None,
    };
    *EMBEDDED_CONFIG_JSON
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = next;
    #[cfg(feature = "ota")]
    crate::ota::boot_tx::clear_native_boot_recovery_cache();
    Ok(())
}

/// Registers (or clears with `None`) the host-supplied default writable data directory
/// (e.g. Android `context.filesDir.absolutePath`) used when `nv_updater_config.json` does not
/// specify an explicit `data_dir` and standard desktop env vars are absent.
pub fn set_default_data_dir(dir: Option<&Path>) -> Result<(), UpdaterError> {
    let next = match dir {
        Some(p) if !p.as_os_str().is_empty() => {
            let s = p.to_string_lossy();
            if s.bytes().any(|b| b == 0 || b < 0x20 || b == 0x7f) {
                return Err(UpdaterError::InvalidArg(
                    "default data dir contains invalid control characters".into(),
                ));
            }
            Some(p.to_path_buf())
        }
        _ => None,
    };
    *DEFAULT_DATA_DIR.lock().unwrap_or_else(|e| e.into_inner()) = next;
    Ok(())
}

/// Returns the registered host-supplied default data directory, if any.
#[must_use]
pub fn default_data_dir_override() -> Option<PathBuf> {
    DEFAULT_DATA_DIR
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Publishes store identifiers (`app_store_id`, `msix_appinstaller_uri`) from
/// [`UpdaterRuntimeConfig`] so thin Apple/Windows platform leaves can query them over C ABI.
pub fn publish_runtime_store_hints(
    app_store_id: Option<&str>,
    msix_appinstaller_uri: Option<&str>,
) {
    *RUNTIME_APP_STORE_ID
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = app_store_id.map(str::to_owned);
    *RUNTIME_MSIX_URI.lock().unwrap_or_else(|e| e.into_inner()) =
        msix_appinstaller_uri.map(str::to_owned);
}

/// Returns the currently configured Apple App Store numeric identifier, if any.
#[must_use]
pub fn runtime_app_store_id() -> Option<String> {
    RUNTIME_APP_STORE_ID
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .or_else(|| {
            UpdaterRuntimeConfig::discover()
                .ok()
                .flatten()
                .and_then(|c| c.app_store_id)
        })
}

/// Returns the currently configured Windows MSIX `.appinstaller` HTTPS URI, if any.
#[must_use]
pub fn runtime_msix_appinstaller_uri() -> Option<String> {
    RUNTIME_MSIX_URI
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .or_else(|| {
            UpdaterRuntimeConfig::discover()
                .ok()
                .flatten()
                .and_then(|c| c.msix_appinstaller_uri)
        })
}

/// C ABI hook invoked by mobile/embedded hosts (such as Android `Startup.kt`) to supply a
/// writable base directory (`context.filesDir.absolutePath`) before engine construction.
///
/// Pass `len == 0` to clear any previously registered default data directory.
///
/// # Safety
/// When `len > 0`, `ptr` must point to `len` readable UTF-8 bytes.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_set_default_data_dir(ptr: *const u8, len: usize) -> i32 {
    if len == 0 {
        let _ = set_default_data_dir(None);
        return NvModStatus::Ok as i32;
    }
    if ptr.is_null() {
        return NvModStatus::InvalidArg as i32;
    }
    // SAFETY: Caller guarantees `ptr..len` is valid for reads.
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
    let Ok(s) = core::str::from_utf8(bytes) else {
        return NvModStatus::InvalidArg as i32;
    };
    match set_default_data_dir(Some(Path::new(s))) {
        Ok(()) => NvModStatus::Ok as i32,
        Err(ref err) => crate::error::updater_error_to_status(err) as i32,
    }
}

/// C ABI hook invoked by Android `Startup.kt` (or any embedded host) to supply
/// `assets/nv_updater_config.json` bytes before the updater engine is constructed.
///
/// Pass `len == 0` to clear any previously registered embedded config.
///
/// # Safety
/// When `len > 0`, `ptr` must point to `len` readable UTF-8 JSON bytes.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_set_embedded_config_json(ptr: *const u8, len: usize) -> i32 {
    if len == 0 {
        let _ = set_embedded_config_json(None);
        return NvModStatus::Ok as i32;
    }
    if ptr.is_null() {
        return NvModStatus::InvalidArg as i32;
    }
    // SAFETY: Caller guarantees `ptr..len` is valid for reads.
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
    match set_embedded_config_json(Some(bytes)) {
        Ok(()) => NvModStatus::Ok as i32,
        Err(ref err) => crate::error::updater_error_to_status(err) as i32,
    }
}

/// C ABI accessor writing the configured `app_store_id` from [`UpdaterRuntimeConfig`] into `out_buf`.
///
/// # Safety
/// Non-null output pointers must be valid for writes up to `out_cap`.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_get_app_store_id(
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    let val = runtime_app_store_id().unwrap_or_default();
    // SAFETY: Forwarded C-ABI output buffer contract.
    unsafe { write_c_str_out(val.as_bytes(), out_buf, out_cap, out_len) }
}

/// C ABI accessor writing the configured `msix_appinstaller_uri` from [`UpdaterRuntimeConfig`] into `out_buf`.
///
/// # Safety
/// Non-null output pointers must be valid for writes up to `out_cap`.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_get_msix_appinstaller_uri(
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    let val = runtime_msix_appinstaller_uri().unwrap_or_default();
    // SAFETY: Forwarded C-ABI output buffer contract.
    unsafe { write_c_str_out(val.as_bytes(), out_buf, out_cap, out_len) }
}

#[cfg(feature = "cabi")]
unsafe fn write_c_str_out(
    src: &[u8],
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if !out_len.is_null() {
        // SAFETY: Non-null caller output pointer.
        unsafe {
            *out_len = src.len();
        }
    }
    if src.is_empty() {
        return NvModStatus::Ok as i32;
    }
    if out_buf.is_null() || out_cap < src.len() {
        return NvHostStatus::BufferTooSmall as i32;
    }
    // SAFETY: Caller guarantees `out_buf` has `out_cap >= src.len()` writable bytes.
    unsafe {
        core::ptr::copy_nonoverlapping(src.as_ptr(), out_buf, src.len());
    }
    NvModStatus::Ok as i32
}
