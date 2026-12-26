//! Minimal C ABI boot-resolution and health-confirmation entry points for native hosts.
//!
//! Lets Swift, Kotlin, and C++ hosts resolve the active/pending OTA slot and confirm boot health
//! (including generation-bound [`BootToken`] verification via `nv_updater_mark_healthy_token`)
//! without duplicating any slot logic (`HOST_PROD_LOC`).

use core::slice;
use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{NvHostStatus, NvModStatus};
use nativeview_resources::AssetSourceChain;

use crate::error::updater_error_to_status;
use crate::ota::hot_swap::{OTA_ASSET_SOURCE_NAME, OtaSlotAssetSource};
use crate::ota::slots::{BootToken, OtaSlotManager, SlotId};

fn open_boot_manager(
    app_data_dir: &str,
    native_version: &str,
    native_fingerprint: &str,
) -> Result<OtaSlotManager, crate::error::UpdaterError> {
    let path = Path::new(app_data_dir);
    if path.file_name().and_then(|n| n.to_str()) == Some("nv_updater") {
        OtaSlotManager::open_root(path, native_version, native_fingerprint)
    } else {
        OtaSlotManager::open(path, native_version, native_fingerprint)
    }
}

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
    // SAFETY: Forwarded C-ABI contract with null optional token output buffers.
    unsafe {
        nv_updater_boot_resolve_slot_token(
            app_data_dir_ptr,
            app_data_dir_len,
            native_version_ptr,
            native_version_len,
            native_fingerprint_ptr,
            native_fingerprint_len,
            out_wasm_path_buf,
            out_wasm_path_cap,
            out_wasm_path_len,
            out_assets_dir_buf,
            out_assets_dir_cap,
            out_assets_dir_len,
            out_flags,
            core::ptr::null_mut(),
            0,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            0,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        )
    }
}

/// Like [`nv_updater_boot_resolve_slot`], additionally returning the generation-bound [`BootToken`]
/// fields (`out_slot_*`, `out_update_id_*`, `out_generation`) for [`nv_updater_mark_healthy_token`].
///
/// # Safety
/// All non-null input pointers must point to valid UTF-8 byte slices of their respective lengths,
/// and all non-null output pointers must be valid for writes up to their declared capacities.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn nv_updater_boot_resolve_slot_token(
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
    out_slot_buf: *mut u8,
    out_slot_cap: usize,
    out_slot_len: *mut usize,
    out_update_id_buf: *mut u8,
    out_update_id_cap: usize,
    out_update_id_len: *mut usize,
    out_generation: *mut u64,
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

    let Ok(mut mgr) = open_boot_manager(app_data_dir, native_version, native_fingerprint) else {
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
    if !out_generation.is_null() {
        // SAFETY: Non-null caller output pointer for a single `u64`.
        unsafe {
            *out_generation = resolved.boot_token.generation;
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

    if !out_slot_buf.is_null() || !out_slot_len.is_null() {
        let slot_str = resolved.boot_token.slot.map_or("", SlotId::as_str);
        // SAFETY: Caller provided output buffer and/or length pointer per C-ABI contract.
        if unsafe {
            write_out_bytes(slot_str.as_bytes(), out_slot_buf, out_slot_cap, out_slot_len)
        }
        .is_err()
        {
            return NvHostStatus::BufferTooSmall as i32;
        }
    }
    if !out_update_id_buf.is_null() || !out_update_id_len.is_null() {
        // SAFETY: Caller provided output buffer and/or length pointer per C-ABI contract.
        if unsafe {
            write_out_bytes(
                resolved.boot_token.update_id.as_bytes(),
                out_update_id_buf,
                out_update_id_cap,
                out_update_id_len,
            )
        }
        .is_err()
        {
            return NvHostStatus::BufferTooSmall as i32;
        }
    }

    NvModStatus::Ok as i32
}

/// Marks the currently booted OTA slot healthy and clears pending crash-rollback counters.
///
/// Rejects freshly staged pending slots with `boot_attempts == 0`.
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

    let Ok(mut mgr) = open_boot_manager(app_data_dir, native_version, native_fingerprint) else {
        return NvModStatus::IoError as i32;
    };
    match mgr.mark_healthy() {
        Ok(_) => NvModStatus::Ok as i32,
        Err(err) => updater_error_to_status(&err) as i32,
    }
}

/// Marks the booted OTA slot healthy strictly when `(slot, update_id, generation)` matches the
/// [`BootToken`] returned by [`nv_updater_boot_resolve_slot_token`] and `boot_attempts >= 1`.
///
/// Pass `slot_len == 0` for the embedded bundle slot, or `"a"` / `"b"` for an OTA slot.
///
/// # Safety
/// All non-null input pointers must point to valid UTF-8 byte slices of their respective lengths.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn nv_updater_mark_healthy_token(
    app_data_dir_ptr: *const u8,
    app_data_dir_len: usize,
    native_version_ptr: *const u8,
    native_version_len: usize,
    native_fingerprint_ptr: *const u8,
    native_fingerprint_len: usize,
    slot_ptr: *const u8,
    slot_len: usize,
    update_id_ptr: *const u8,
    update_id_len: usize,
    generation: u64,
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
    // SAFETY: Caller upholds the C-ABI pointer/length contract documented above.
    let Ok(slot_str) = (unsafe { read_utf8(slot_ptr, slot_len) }) else {
        return NvModStatus::InvalidArg as i32;
    };
    // SAFETY: Caller upholds the C-ABI pointer/length contract documented above.
    let Ok(update_id) = (unsafe { read_utf8(update_id_ptr, update_id_len) }) else {
        return NvModStatus::InvalidArg as i32;
    };

    let slot = if slot_str.is_empty() {
        None
    } else if let Some(parsed) = SlotId::parse(slot_str) {
        Some(parsed)
    } else {
        return NvModStatus::InvalidArg as i32;
    };

    let Ok(mut mgr) = open_boot_manager(app_data_dir, native_version, native_fingerprint) else {
        return NvModStatus::IoError as i32;
    };
    let token = BootToken {
        slot,
        update_id: update_id.to_owned(),
        generation,
    };
    match mgr.mark_healthy_with_token(&token) {
        Ok(_) => NvModStatus::Ok as i32,
        Err(err) => updater_error_to_status(&err) as i32,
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

    let Ok(mgr) = open_boot_manager(app_data_dir, native_version, native_fingerprint) else {
        return NvModStatus::IoError as i32;
    };
    let st = mgr.state();
    let tag = st
        .pending_slot
        .or(st.active_slot)
        .and_then(|slot| {
            st.slot_meta(slot)
                .map(|m| format!("{}:{}:{}", slot.as_str(), m.update_id, m.sequence))
        })
        .unwrap_or_default();

    // SAFETY: Caller provided output buffer and length pointer per C-ABI contract.
    if unsafe { write_out_bytes(tag.as_bytes(), out_buf, out_cap, out_len) }.is_err() {
        return NvHostStatus::BufferTooSmall as i32;
    }
    NvModStatus::Ok as i32
}

/// Registers an activated OTA boot slot's `assets/` directory at the head of
/// [`AssetSourceChain::global`] via [`OtaSlotAssetSource`].
///
/// Passing an empty slice (`assets_dir_len == 0`) unregisters any previously active OTA asset
/// source so the embedded bundle's assets take precedence.
///
/// # Safety
/// When `assets_dir_len > 0`, `assets_dir_ptr` must point to `assets_dir_len` valid UTF-8 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_activate_boot_assets(
    assets_dir_ptr: *const u8,
    assets_dir_len: usize,
) -> i32 {
    // SAFETY: Caller upholds the C-ABI pointer/length contract documented above.
    let Ok(assets_dir) = (unsafe { read_utf8(assets_dir_ptr, assets_dir_len) }) else {
        return NvModStatus::InvalidArg as i32;
    };
    let chain = AssetSourceChain::global();
    if assets_dir.is_empty() {
        chain.unregister(OTA_ASSET_SOURCE_NAME);
        return NvModStatus::Ok as i32;
    }
    let path = Path::new(assets_dir);
    if !path.is_dir() {
        return NvModStatus::NotFound as i32;
    }
    chain.register(Arc::new(OtaSlotAssetSource::new(path)));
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
