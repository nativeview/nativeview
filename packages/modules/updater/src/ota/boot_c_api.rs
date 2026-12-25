//! Minimal C ABI boot-resolution and health-confirmation entry points for native hosts.
//!
//! Lets Swift, Kotlin, and C++ hosts resolve the active/pending OTA slot and confirm boot health
//! in ~5 lines without duplicating any slot logic (`HOST_PROD_LOC`).

use core::slice;

use nativeview_abi::{NvHostStatus, NvModStatus};

use crate::ota::slots::OtaSlotManager;

/// Flag bit set in `out_flags` when the resolved boot slot is an OTA slot (rather than embedded).
pub const NV_UPDATER_BOOT_FLAG_OTA_SLOT: u32 = 1 << 0;
/// Flag bit set in `out_flags` when boot resolution automatically rolled back a failed slot.
pub const NV_UPDATER_BOOT_FLAG_ROLLED_BACK: u32 = 1 << 1;

/// Resolves the OTA boot slot under `app_data_dir`, incrementing `boot_attempts` before launch
/// and writing UTF-8 paths to `app.wasm` and `assets/` into caller-owned buffers.
///
/// # Safety
/// All non-null input pointers must point to valid UTF-8 byte slices of their respective lengths,
/// and all non-null output pointers must be valid for writes up to their declared capacities.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_boot_resolve_slot(
    app_data_dir_ptr: *const u8,
    app_data_dir_len: usize,
    native_version_ptr: *const u8,
    native_version_len: usize,
    native_fingerprint_ptr: *const u8,
    native_fingerprint_len: usize,
    out_wasm_path_buf: *mut u8,
    out_wasm_path_cap: usize,
    out_wasm_path_len: *mut usize,
    out_assets_dir_buf: *mut u8,
    out_assets_dir_cap: usize,
    out_assets_dir_len: *mut usize,
    out_flags: *mut u32,
) -> i32 {
    // SAFETY: Caller upholds the C-ABI pointer/length contract documented above.
    let Ok(app_data_dir) = (unsafe { read_utf8(app_data_dir_ptr, app_data_dir_len) }) else {
        return NvModStatus::InvalidArg as i32;
    };
    // SAFETY: Caller upholds the C-ABI pointer/length contract documented above.
    let Ok(native_version) = (unsafe { read_utf8(native_version_ptr, native_version_len) }) else {
        return NvModStatus::InvalidArg as i32;
    };
    // SAFETY: Caller upholds the C-ABI pointer/length contract documented above.
    let Ok(native_fingerprint) =
        (unsafe { read_utf8(native_fingerprint_ptr, native_fingerprint_len) })
    else {
        return NvModStatus::InvalidArg as i32;
    };

    let Ok(mut mgr) = OtaSlotManager::open(app_data_dir, native_version, native_fingerprint) else {
        return NvModStatus::IoError as i32;
    };

    // Dry-run capacity check BEFORE mutating `boot_attempts` or persisting state so C callers
    // probing required buffer lengths never burn boot attempts.
    let (preview_slot, preview_wasm, preview_assets, preview_rb) = mgr.preview_boot_slot();
    let preview_wasm_str = preview_wasm
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let preview_assets_str = preview_assets
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut preview_flags = 0u32;
    if preview_slot.is_some() {
        preview_flags |= NV_UPDATER_BOOT_FLAG_OTA_SLOT;
    }
    if preview_rb {
        preview_flags |= NV_UPDATER_BOOT_FLAG_ROLLED_BACK;
    }
    if !out_flags.is_null() {
        // SAFETY: Non-null caller output pointer for a single `u32`.
        unsafe {
            *out_flags = preview_flags;
        }
    }
    if !out_wasm_path_len.is_null() {
        // SAFETY: Non-null caller output length pointer.
        unsafe {
            *out_wasm_path_len = preview_wasm_str.len();
        }
    }
    if !out_assets_dir_len.is_null() {
        // SAFETY: Non-null caller output length pointer.
        unsafe {
            *out_assets_dir_len = preview_assets_str.len();
        }
    }

    let wasm_fits = preview_wasm_str.is_empty()
        || (!out_wasm_path_buf.is_null() && out_wasm_path_cap >= preview_wasm_str.len());
    let assets_fits = preview_assets_str.is_empty()
        || (!out_assets_dir_buf.is_null() && out_assets_dir_cap >= preview_assets_str.len());
    if !wasm_fits || !assets_fits {
        return NvHostStatus::BufferTooSmall as i32;
    }

    let Ok(resolved) = mgr.resolve_boot_slot() else {
        return NvModStatus::IoError as i32;
    };

    let mut flags = 0u32;
    if resolved.slot.is_some() {
        flags |= NV_UPDATER_BOOT_FLAG_OTA_SLOT;
    }
    if resolved.rolled_back_reason.is_some() {
        flags |= NV_UPDATER_BOOT_FLAG_ROLLED_BACK;
    }
    if !out_flags.is_null() {
        // SAFETY: Non-null caller output pointer for a single `u32`.
        unsafe {
            *out_flags = flags;
        }
    }

    let wasm_str = resolved
        .wasm_path
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let assets_str = resolved
        .assets_dir
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();

    // SAFETY: Caller provided output buffer and length pointer per C-ABI contract.
    if unsafe {
        write_out_bytes(
            wasm_str.as_bytes(),
            out_wasm_path_buf,
            out_wasm_path_cap,
            out_wasm_path_len,
        )
    }
    .is_err()
    {
        return NvHostStatus::BufferTooSmall as i32;
    }
    // SAFETY: Caller provided output buffer and length pointer per C-ABI contract.
    if unsafe {
        write_out_bytes(
            assets_str.as_bytes(),
            out_assets_dir_buf,
            out_assets_dir_cap,
            out_assets_dir_len,
        )
    }
    .is_err()
    {
        return NvHostStatus::BufferTooSmall as i32;
    }

    NvModStatus::Ok as i32
}

/// Marks the currently booted OTA slot healthy and clears pending crash-rollback counters.
///
/// # Safety
/// All input pointers must point to valid UTF-8 byte slices of their respective lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_mark_healthy(
    app_data_dir_ptr: *const u8,
    app_data_dir_len: usize,
    native_version_ptr: *const u8,
    native_version_len: usize,
    native_fingerprint_ptr: *const u8,
    native_fingerprint_len: usize,
) -> i32 {
    // SAFETY: Caller upholds the C-ABI pointer/length contract documented above.
    let Ok(app_data_dir) = (unsafe { read_utf8(app_data_dir_ptr, app_data_dir_len) }) else {
        return NvModStatus::InvalidArg as i32;
    };
    // SAFETY: Caller upholds the C-ABI pointer/length contract documented above.
    let Ok(native_version) = (unsafe { read_utf8(native_version_ptr, native_version_len) }) else {
        return NvModStatus::InvalidArg as i32;
    };
    // SAFETY: Caller upholds the C-ABI pointer/length contract documented above.
    let Ok(native_fingerprint) =
        (unsafe { read_utf8(native_fingerprint_ptr, native_fingerprint_len) })
    else {
        return NvModStatus::InvalidArg as i32;
    };

    let Ok(mut mgr) = OtaSlotManager::open(app_data_dir, native_version, native_fingerprint) else {
        return NvModStatus::IoError as i32;
    };
    match mgr.mark_healthy() {
        Ok(_) => NvModStatus::Ok as i32,
        Err(_) => NvModStatus::IoError as i32,
    }
}

/// Writes the active OTA release tag (`"<slot>:<update_id>:<sequence>"`, or empty when running the
/// embedded bundle) into `out_buf` for `Frame0Cache` invalidation.
///
/// # Safety
/// All non-null input pointers must point to valid UTF-8 byte slices of their respective lengths,
/// and non-null output pointers must be valid for writes up to `out_cap`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_active_ota_release_tag(
    app_data_dir_ptr: *const u8,
    app_data_dir_len: usize,
    native_version_ptr: *const u8,
    native_version_len: usize,
    native_fingerprint_ptr: *const u8,
    native_fingerprint_len: usize,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    // SAFETY: Caller upholds the C-ABI pointer/length contract documented above.
    let Ok(app_data_dir) = (unsafe { read_utf8(app_data_dir_ptr, app_data_dir_len) }) else {
        return NvModStatus::InvalidArg as i32;
    };
    // SAFETY: Caller upholds the C-ABI pointer/length contract documented above.
    let Ok(native_version) = (unsafe { read_utf8(native_version_ptr, native_version_len) }) else {
        return NvModStatus::InvalidArg as i32;
    };
    // SAFETY: Caller upholds the C-ABI pointer/length contract documented above.
    let Ok(native_fingerprint) =
        (unsafe { read_utf8(native_fingerprint_ptr, native_fingerprint_len) })
    else {
        return NvModStatus::InvalidArg as i32;
    };

    let Ok(mgr) = OtaSlotManager::open(app_data_dir, native_version, native_fingerprint) else {
        return NvModStatus::IoError as i32;
    };
    let st = mgr.state();
    let tag = st
        .pending_slot
        .or(st.active_slot)
        .and_then(|slot| st.slot_meta(slot).map(|m| format!("{}:{}:{}", slot.as_str(), m.update_id, m.sequence)))
        .unwrap_or_default();

    // SAFETY: Caller provided output buffer and length pointer per C-ABI contract.
    if unsafe { write_out_bytes(tag.as_bytes(), out_buf, out_cap, out_len) }.is_err() {
        return NvHostStatus::BufferTooSmall as i32;
    }
    NvModStatus::Ok as i32
}

unsafe fn read_utf8<'a>(ptr: *const u8, len: usize) -> Result<&'a str, ()> {
    if len == 0 {
        return Ok("");
    }
    if ptr.is_null() {
        return Err(());
    }
    // SAFETY: Caller guarantees `ptr..len` is valid for reads.
    let bytes = unsafe { slice::from_raw_parts(ptr, len) };
    core::str::from_utf8(bytes).map_err(|_| ())
}

unsafe fn write_out_bytes(
    src: &[u8],
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> Result<(), ()> {
    if !out_len.is_null() {
        // SAFETY: Non-null caller output pointer.
        unsafe {
            *out_len = src.len();
        }
    }
    if src.is_empty() {
        return Ok(());
    }
    if out_buf.is_null() || out_cap < src.len() {
        return Err(());
    }
    // SAFETY: Caller guarantees `out_buf` has at least `out_cap >= src.len()` writable bytes.
    unsafe {
        core::ptr::copy_nonoverlapping(src.as_ptr(), out_buf, src.len());
    }
    Ok(())
}
