//! Minimal C ABI boot-resolution and health-confirmation entry points for native hosts.
//!
//! Lets Swift, Kotlin, and C++ hosts resolve the active/pending OTA slot using the single-sourced
//! Rust config scope (`nv_updater_boot_resolve_from_config`), preflights ALL caller output buffers
//! BEFORE mutating `boot_attempts`, and enforces exact [`BootToken`] confirmation on
//! `nv_updater_boot_mark_healthy` / `nv_updater_mark_healthy_token`.

#[cfg(feature = "cabi")]
use core::slice;
#[cfg(feature = "cabi")]
use std::path::Path;
#[cfg(feature = "cabi")]
use std::sync::Arc;

#[cfg(feature = "cabi")]
use nativeview_abi::{NvHostStatus, NvModStatus};
#[cfg(feature = "cabi")]
use nativeview_resources::AssetSourceChain;

#[cfg(feature = "cabi")]
use crate::config::resolve_canonical_ota_scope;
#[cfg(feature = "cabi")]
use crate::error::updater_error_to_status;
#[cfg(feature = "cabi")]
use crate::native::swap::SwapReconcileResult;
#[cfg(feature = "cabi")]
use crate::ota::boot::{
    PreviewBootSlot, active_process_boot_token_for_root, latest_process_boot_binding,
};
pub use crate::ota::boot_tx::{
    NV_UPDATER_NATIVE_BOOT_AWAITING_HEALTH, NV_UPDATER_NATIVE_BOOT_CLEAN,
    NV_UPDATER_NATIVE_BOOT_CONFIRMED, NV_UPDATER_NATIVE_BOOT_NOT_REPLACEMENT,
    NV_UPDATER_NATIVE_BOOT_ROLLBACK_DEFERRED, NV_UPDATER_NATIVE_BOOT_ROLLED_BACK,
    clear_native_boot_recovery_cache, clear_prepared_ota_boots,
};
#[cfg(feature = "cabi")]
pub use crate::ota::boot_tx::{
    nv_updater_abort_ota_boot, nv_updater_commit_ota_boot, nv_updater_free_buffer,
    nv_updater_mark_ota_boot_healthy, nv_updater_prepare_ota_boot,
    nv_updater_read_verified_ota_asset, nv_updater_reconcile_native_boot,
    nv_updater_reconcile_native_boot_ex, nv_updater_relaunch_executable,
};
#[cfg(feature = "cabi")]
use crate::ota::hot_swap::{OTA_ASSET_SOURCE_NAME, VerifiedSlotAssetSource};
#[cfg(feature = "cabi")]
use crate::ota::slots::{BootToken, OtaSlotManager, SlotId};

/// Flag bit set in `out_flags` when the resolved boot slot is an OTA slot (rather than embedded).
pub const NV_UPDATER_BOOT_FLAG_OTA_SLOT: u32 = 1 << 0;
/// Flag bit set in `out_flags` when boot resolution automatically rolled back a failed slot.
pub const NV_UPDATER_BOOT_FLAG_ROLLED_BACK: u32 = 1 << 1;

#[cfg(feature = "cabi")]
mod cabi_impl {
use super::*;

struct OutBuf {
    ptr: *mut u8,
    cap: usize,
    len_out: *mut usize,
    always_required: bool,
}

impl OutBuf {
    const fn required(ptr: *mut u8, cap: usize, len_out: *mut usize) -> Self {
        Self { ptr, cap, len_out, always_required: true }
    }
    const fn optional(ptr: *mut u8, cap: usize, len_out: *mut usize) -> Self {
        Self { ptr, cap, len_out, always_required: false }
    }
    fn requested(&self) -> bool { self.always_required || !self.ptr.is_null() || !self.len_out.is_null() }
    unsafe fn preflight(&self, src: &[u8]) -> bool {
        if !self.requested() { return true; }
        // SAFETY: Non-null caller output length pointer.
        if !self.len_out.is_null() { unsafe { *self.len_out = src.len(); } }
        src.is_empty() || (!self.ptr.is_null() && self.cap >= src.len())
    }
    unsafe fn write(&self, src: &[u8]) -> Result<(), ()> {
        if !self.requested() { return Ok(()); }
        // SAFETY: Caller output buffer and length pointer contract.
        unsafe { write_out_bytes(src, self.ptr, self.cap, self.len_out) }
    }
}

struct BootOutBuffers {
    wasm: OutBuf,
    assets: OutBuf,
    release_tag: OutBuf,
    slot: OutBuf,
    update_id: OutBuf,
    generation: *mut u64,
    flags: *mut u32,
}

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

unsafe fn open_boot_manager_c(
    dir_ptr: *const u8,
    dir_len: usize,
    ver_ptr: *const u8,
    ver_len: usize,
    fp_ptr: *const u8,
    fp_len: usize,
) -> Result<OtaSlotManager, i32> {
    // SAFETY: Caller upholds C-ABI UTF-8 input slice contract for `dir_ptr..dir_len`.
    let dir = unsafe { read_utf8(dir_ptr, dir_len) }.map_err(|()| NvModStatus::InvalidArg as i32)?;
    // SAFETY: Caller upholds C-ABI UTF-8 input slice contract for `ver_ptr..ver_len`.
    let ver = unsafe { read_utf8(ver_ptr, ver_len) }.map_err(|()| NvModStatus::InvalidArg as i32)?;
    // SAFETY: Caller upholds C-ABI UTF-8 input slice contract for `fp_ptr..fp_len`.
    let fp = unsafe { read_utf8(fp_ptr, fp_len) }.map_err(|()| NvModStatus::InvalidArg as i32)?;
    open_boot_manager(dir, ver, fp).map_err(|_| NvModStatus::IoError as i32)
}

unsafe fn resolve_into_c_buffers(mgr: &mut OtaSlotManager, out: &BootOutBuffers) -> i32 {
    // Perform slot selection, ALL 5 output buffer capacity checks, AND `boot_attempts` mutation
    // atomically inside ONE `StateFileLock` transaction — zero TOCTOU window!
    let resolved_opt = match mgr.resolve_boot_slot_with_preflight(|preview: &PreviewBootSlot| {
        let p_wasm = preview
            .wasm_path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let p_assets = preview
            .assets_dir
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let p_slot = preview.slot.map_or("", SlotId::as_str);

        let mut p_flags = 0u32;
        if preview.slot.is_some() {
            p_flags |= NV_UPDATER_BOOT_FLAG_OTA_SLOT;
        }
        if preview.will_roll_back {
            p_flags |= NV_UPDATER_BOOT_FLAG_ROLLED_BACK;
        }
        if !out.flags.is_null() {
            // SAFETY: Non-null caller output pointer for a single `u32`.
            unsafe {
                *out.flags = p_flags;
            }
        }
        // SAFETY: Each preflight checks null pointers before writing required lengths.
        unsafe {
            out.wasm.preflight(p_wasm.as_bytes())
                & out.assets.preflight(p_assets.as_bytes())
                & out.release_tag.preflight(preview.release_tag.as_bytes())
                & out.slot.preflight(p_slot.as_bytes())
                & out.update_id.preflight(preview.update_id.as_bytes())
        }
    }) {
        Ok(opt) => opt,
        Err(_) => return NvModStatus::IoError as i32,
    };

    let Some(resolved) = resolved_opt else {
        return NvHostStatus::BufferTooSmall as i32;
    };

    let mut flags = 0u32;
    if resolved.slot.is_some() { flags |= NV_UPDATER_BOOT_FLAG_OTA_SLOT; }
    if resolved.rolled_back_reason.is_some() { flags |= NV_UPDATER_BOOT_FLAG_ROLLED_BACK; }
    if !out.flags.is_null() {
        // SAFETY: Non-null caller output pointer for a single `u32`.
        unsafe { *out.flags = flags; }
    }
    if !out.generation.is_null() {
        // SAFETY: Non-null caller output pointer for a single `u64`.
        unsafe { *out.generation = resolved.boot_token.generation; }
    }

    let wasm_str = resolved.wasm_path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let assets_str = resolved.assets_dir.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let release_tag = resolved
        .slot
        .zip(resolved.metadata.as_ref())
        .map(|(s, m)| format!("{}:{}:{}", s.as_str(), m.update_id, m.sequence))
        .unwrap_or_default();
    let slot_str = resolved.boot_token.slot.map_or("", SlotId::as_str);

    // SAFETY: Caller output buffers were validated for capacity above.
    let write_res = unsafe {
        out.wasm.write(wasm_str.as_bytes())
            .and_then(|()| out.assets.write(assets_str.as_bytes()))
            .and_then(|()| out.release_tag.write(release_tag.as_bytes()))
            .and_then(|()| out.slot.write(slot_str.as_bytes()))
            .and_then(|()| out.update_id.write(resolved.boot_token.update_id.as_bytes()))
    };
    if write_res.is_err() {
        return NvHostStatus::BufferTooSmall as i32;
    }
    NvModStatus::Ok as i32
}

/// Resolves the OTA boot slot by discovering `nv_updater_config.json` via
/// [`UpdaterRuntimeConfig::discover`] and opening the EXACT same [`OtaSlotManager::open_scoped`]
/// scope as `factory.rs`.
///
/// # Safety
/// All non-null output pointers must be valid for writes up to their declared capacities.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn nv_updater_boot_resolve_from_config(
    out_wasm_path_buf: *mut u8, out_wasm_path_cap: usize, out_wasm_path_len: *mut usize,
    out_assets_dir_buf: *mut u8, out_assets_dir_cap: usize, out_assets_dir_len: *mut usize,
    out_release_tag_buf: *mut u8, out_release_tag_cap: usize, out_release_tag_len: *mut usize,
    out_slot_buf: *mut u8, out_slot_cap: usize, out_slot_len: *mut usize,
    out_update_id_buf: *mut u8, out_update_id_cap: usize, out_update_id_len: *mut usize,
    out_generation: *mut u64, out_flags: *mut u32,
) -> i32 {
    let recovery = match crate::ota::boot_tx::reconcile_native_boot_cached() {
        Ok(Some(r)) => r,
        Ok(None) => return NvModStatus::NotFound as i32,
        Err(ref err) => return updater_error_to_status(err) as i32,
    };
    let allow_native_invalidation = !matches!(
        recovery.outcome,
        SwapReconcileResult::AwaitingHealth { .. } | SwapReconcileResult::RollbackDeferred { .. }
    );
    let scope = match resolve_canonical_ota_scope(&recovery.effective_config) {
        Ok(s) => s,
        Err(ref err) => return updater_error_to_status(err) as i32,
    };
    let mut mgr = match OtaSlotManager::open_scoped_with_policy(
        &scope.data_dir,
        &scope.app_id,
        &scope.ota_channel,
        &scope.native_version,
        scope.native_sequence,
        scope.native_artifact_sha256.clone(),
        &scope.native_fingerprint,
        allow_native_invalidation,
    ) {
        Ok(m) => m,
        Err(ref err) => return updater_error_to_status(err) as i32,
    };
    let out = BootOutBuffers {
        wasm: OutBuf::required(out_wasm_path_buf, out_wasm_path_cap, out_wasm_path_len),
        assets: OutBuf::required(out_assets_dir_buf, out_assets_dir_cap, out_assets_dir_len),
        release_tag: OutBuf::optional(out_release_tag_buf, out_release_tag_cap, out_release_tag_len),
        slot: OutBuf::optional(out_slot_buf, out_slot_cap, out_slot_len),
        update_id: OutBuf::optional(out_update_id_buf, out_update_id_cap, out_update_id_len),
        generation: out_generation,
        flags: out_flags,
    };
    // SAFETY: Caller output buffers passed through verbatim.
    unsafe { resolve_into_c_buffers(&mut mgr, &out) }
}

/// Resolves the OTA boot slot under `app_data_dir`, incrementing `boot_attempts` before launch
/// and writing UTF-8 paths to `app.wasm` and `assets/` into caller-owned buffers.
///
/// # Safety
/// All non-null input pointers must point to valid UTF-8 byte slices of their respective lengths,
/// and all non-null output pointers must be valid for writes up to their declared capacities.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_boot_resolve_slot(
    app_data_dir_ptr: *const u8, app_data_dir_len: usize,
    native_version_ptr: *const u8, native_version_len: usize,
    native_fingerprint_ptr: *const u8, native_fingerprint_len: usize,
    out_wasm_path_buf: *mut u8, out_wasm_path_cap: usize, out_wasm_path_len: *mut usize,
    out_assets_dir_buf: *mut u8, out_assets_dir_cap: usize, out_assets_dir_len: *mut usize,
    out_flags: *mut u32,
) -> i32 {
    // SAFETY: Forwarded C-ABI contract with null optional token output buffers.
    unsafe {
        nv_updater_boot_resolve_slot_token(
            app_data_dir_ptr, app_data_dir_len, native_version_ptr, native_version_len,
            native_fingerprint_ptr, native_fingerprint_len, out_wasm_path_buf, out_wasm_path_cap,
            out_wasm_path_len, out_assets_dir_buf, out_assets_dir_cap, out_assets_dir_len,
            out_flags, core::ptr::null_mut(), 0, core::ptr::null_mut(),
            core::ptr::null_mut(), 0, core::ptr::null_mut(), core::ptr::null_mut(),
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
    app_data_dir_ptr: *const u8, app_data_dir_len: usize,
    native_version_ptr: *const u8, native_version_len: usize,
    native_fingerprint_ptr: *const u8, native_fingerprint_len: usize,
    out_wasm_path_buf: *mut u8, out_wasm_path_cap: usize, out_wasm_path_len: *mut usize,
    out_assets_dir_buf: *mut u8, out_assets_dir_cap: usize, out_assets_dir_len: *mut usize,
    out_flags: *mut u32,
    out_slot_buf: *mut u8, out_slot_cap: usize, out_slot_len: *mut usize,
    out_update_id_buf: *mut u8, out_update_id_cap: usize, out_update_id_len: *mut usize,
    out_generation: *mut u64,
) -> i32 {
    // SAFETY: Caller input pointer contract.
    let mut mgr = match unsafe {
        open_boot_manager_c(
            app_data_dir_ptr, app_data_dir_len, native_version_ptr, native_version_len,
            native_fingerprint_ptr, native_fingerprint_len,
        )
    } {
        Ok(m) => m,
        Err(rc) => return rc,
    };
    let out = BootOutBuffers {
        wasm: OutBuf::required(out_wasm_path_buf, out_wasm_path_cap, out_wasm_path_len),
        assets: OutBuf::required(out_assets_dir_buf, out_assets_dir_cap, out_assets_dir_len),
        release_tag: OutBuf::optional(core::ptr::null_mut(), 0, core::ptr::null_mut()),
        slot: OutBuf::optional(out_slot_buf, out_slot_cap, out_slot_len),
        update_id: OutBuf::optional(out_update_id_buf, out_update_id_cap, out_update_id_len),
        generation: out_generation,
        flags: out_flags,
    };
    // SAFETY: Caller output buffers passed through verbatim.
    unsafe { resolve_into_c_buffers(&mut mgr, &out) }
}

/// Exports the authenticated `wasm_sha256` and `assets_manifest_sha256` hex digests recorded by
/// the latest boot resolution so native host shells can pass them directly to
/// `nv_ota_guest_open_interface` for pre-instantiation digest revalidation.
///
/// # Safety
/// Non-null output buffers and length pointers must be valid for writes up to their capacities.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_boot_expected_digests(
    out_wasm_sha_buf: *mut u8,
    out_wasm_sha_cap: usize,
    out_wasm_sha_len: *mut usize,
    out_assets_sha_buf: *mut u8,
    out_assets_sha_cap: usize,
    out_assets_sha_len: *mut usize,
) -> i32 {
    let Some(binding) = latest_process_boot_binding() else {
        return NvModStatus::NotFound as i32;
    };
    let wasm_sha = binding.wasm_sha256.as_deref().unwrap_or("");
    let assets_sha = binding.assets_manifest_sha256.as_deref().unwrap_or("");
    // SAFETY: Caller output buffer contracts checked inside `write_out_bytes`.
    let w_ok = unsafe { write_out_bytes(wasm_sha.as_bytes(), out_wasm_sha_buf, out_wasm_sha_cap, out_wasm_sha_len) };
    // SAFETY: Caller output buffer contracts checked inside `write_out_bytes`.
    let a_ok = unsafe { write_out_bytes(assets_sha.as_bytes(), out_assets_sha_buf, out_assets_sha_cap, out_assets_sha_len) };
    if w_ok.is_err() || a_ok.is_err() {
        return NvHostStatus::BufferTooSmall as i32;
    }
    NvModStatus::Ok as i32
}

/// Transactionally rolls back the process's booted OTA slot (e.g. when guest initialization
/// fails on startup) using the exact generation-bound [`ProcessBootBinding`].
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_boot_rollback() -> i32 {
    let Some(binding) = latest_process_boot_binding() else {
        return NvModStatus::NotFound as i32;
    };
    let Some(slot) = binding.token.slot else {
        return NvModStatus::Ok as i32;
    };
    let Ok(mut mgr) = OtaSlotManager::open_scoped(
        &binding.root,
        &binding.app_id,
        &binding.channel,
        &binding.native_version,
        0,
        None,
        &binding.native_fingerprint,
    ) else {
        return NvModStatus::IoError as i32;
    };
    match mgr.rollback_transaction(slot, &binding.token.update_id, binding.token.generation) {
        Ok(_) => NvModStatus::Ok as i32,
        Err(ref err) => updater_error_to_status(err) as i32,
    }
}

/// Marks the process's active booted OTA slot healthy using the exact process-bound [`BootToken`]
/// recorded by [`nv_updater_boot_resolve_from_config`] or [`nv_updater_boot_resolve_slot_token`].
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_boot_mark_healthy() -> i32 {
    let Some(binding) = latest_process_boot_binding() else {
        return NvModStatus::InternalError as i32;
    };
    let Ok(mut mgr) = OtaSlotManager::open_scoped(
        &binding.root,
        &binding.app_id,
        &binding.channel,
        &binding.native_version,
        0,
        None,
        &binding.native_fingerprint,
    ) else {
        return NvModStatus::IoError as i32;
    };
    match mgr.mark_healthy_with_token(&binding.token) {
        Ok(_) => NvModStatus::Ok as i32,
        Err(ref err) => updater_error_to_status(err) as i32,
    }
}

/// Marks the currently booted OTA slot healthy strictly using the process-bound [`BootToken`]
/// for `app_data_dir` (refusing tokenless cross-process promotion of unbooted slots).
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
    // SAFETY: Caller input pointer contract.
    let mut mgr = match unsafe {
        open_boot_manager_c(
            app_data_dir_ptr, app_data_dir_len, native_version_ptr, native_version_len,
            native_fingerprint_ptr, native_fingerprint_len,
        )
    } {
        Ok(m) => m,
        Err(rc) => return rc,
    };
    let Some(token) = active_process_boot_token_for_root(mgr.root_dir()) else {
        return NvModStatus::InternalError as i32;
    };
    match mgr.mark_healthy_with_token(&token) {
        Ok(_) => NvModStatus::Ok as i32,
        Err(ref err) => updater_error_to_status(err) as i32,
    }
}

/// Marks the booted OTA slot healthy strictly when `(slot, update_id, generation)` matches the
/// [`BootToken`] returned by [`nv_updater_boot_resolve_slot_token`] and `boot_attempts >= 1`.
///
/// # Safety
/// All non-null input pointers must point to valid UTF-8 byte slices of their respective lengths.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn nv_updater_mark_healthy_token(
    app_data_dir_ptr: *const u8, app_data_dir_len: usize,
    native_version_ptr: *const u8, native_version_len: usize,
    native_fingerprint_ptr: *const u8, native_fingerprint_len: usize,
    slot_ptr: *const u8, slot_len: usize,
    update_id_ptr: *const u8, update_id_len: usize,
    generation: u64,
) -> i32 {
    // SAFETY: Caller input pointer contract.
    let mut mgr = match unsafe {
        open_boot_manager_c(
            app_data_dir_ptr, app_data_dir_len, native_version_ptr, native_version_len,
            native_fingerprint_ptr, native_fingerprint_len,
        )
    } {
        Ok(m) => m,
        Err(rc) => return rc,
    };
    // SAFETY: Caller upholds UTF-8 input slice contracts.
    let Ok(slot_str) = (unsafe { read_utf8(slot_ptr, slot_len) }) else {
        return NvModStatus::InvalidArg as i32;
    };
    // SAFETY: Caller upholds UTF-8 input slice contracts.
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
    let token = BootToken { slot, update_id: update_id.to_owned(), generation };
    match mgr.mark_healthy_with_token(&token) {
        Ok(_) => NvModStatus::Ok as i32,
        Err(ref err) => updater_error_to_status(err) as i32,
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
    // SAFETY: Caller input pointer contract.
    let mgr = match unsafe {
        open_boot_manager_c(
            app_data_dir_ptr, app_data_dir_len, native_version_ptr, native_version_len,
            native_fingerprint_ptr, native_fingerprint_len,
        )
    } {
        Ok(m) => m,
        Err(rc) => return rc,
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
    // SAFETY: Caller output buffer and length pointer contract.
    if unsafe { write_out_bytes(tag.as_bytes(), out_buf, out_cap, out_len) }.is_err() {
        return NvHostStatus::BufferTooSmall as i32;
    }
    NvModStatus::Ok as i32
}

/// Registers an activated OTA boot slot's authenticated [`VerifiedSlotAssetSource`] at the head of
/// [`AssetSourceChain::global`], verifying `assets.nvmanifest` (`NVAM0001`) digest and rejecting
/// undeclared or tampered files fail-closed.
///
/// # Safety
/// When `assets_dir_len > 0`, `assets_dir_ptr` must point to `assets_dir_len` valid UTF-8 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_activate_boot_assets(
    assets_dir_ptr: *const u8,
    assets_dir_len: usize,
) -> i32 {
    // SAFETY: Caller upholds UTF-8 input slice contract.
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
    let slot_dir = if path.file_name().and_then(|n| n.to_str()) == Some("assets") {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    let expected_manifest_sha = latest_process_boot_binding().and_then(|b| {
        let expected_slot_dir = b
            .token
            .slot
            .map(|s| b.root.join("slots").join(s.as_str()))?;
        let lhs = std::fs::canonicalize(slot_dir).unwrap_or_else(|_| slot_dir.to_path_buf());
        let rhs = std::fs::canonicalize(&expected_slot_dir).unwrap_or(expected_slot_dir);
        (lhs == rhs).then_some(b.assets_manifest_sha256).flatten()
    });
    let manifest_path = slot_dir.join("assets.nvmanifest");
    if !manifest_path.is_file() {
        if expected_manifest_sha.is_some() || dir_has_any_file(path) {
            chain.unregister(OTA_ASSET_SOURCE_NAME);
            return NvModStatus::PermissionDenied as i32;
        }
        chain.unregister(OTA_ASSET_SOURCE_NAME);
        return NvModStatus::Ok as i32;
    }
    let Some(expected_sha) = expected_manifest_sha.as_deref() else {
        chain.unregister(OTA_ASSET_SOURCE_NAME);
        return NvModStatus::PermissionDenied as i32;
    };
    match VerifiedSlotAssetSource::from_slot_dir(slot_dir, Some(expected_sha)) {
        Ok(src) => {
            chain.register(Arc::new(src));
            NvModStatus::Ok as i32
        }
        Err(ref err) => {
            chain.unregister(OTA_ASSET_SOURCE_NAME);
            updater_error_to_status(err) as i32
        }
    }
}

fn dir_has_any_file(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false; };
    entries.flatten().any(|e| { let p = e.path(); if p.is_dir() { dir_has_any_file(&p) } else { true } })
}

unsafe fn read_utf8<'a>(ptr: *const u8, len: usize) -> Result<&'a str, ()> {
    if len == 0 { return Ok(""); }
    if ptr.is_null() { return Err(()); }
    // SAFETY: Caller guarantees `ptr..len` is valid for reads.
    core::str::from_utf8(unsafe { slice::from_raw_parts(ptr, len) }).map_err(|_| ())
}

unsafe fn write_out_bytes(src: &[u8], out_buf: *mut u8, out_cap: usize, out_len: *mut usize) -> Result<(), ()> {
    // SAFETY: Non-null caller output pointer.
    if !out_len.is_null() { unsafe { *out_len = src.len(); } }
    if src.is_empty() { return Ok(()); }
    if out_buf.is_null() || out_cap < src.len() { return Err(()); }
    // SAFETY: Caller guarantees `out_buf` has at least `out_cap >= src.len()` writable bytes.
    unsafe { core::ptr::copy_nonoverlapping(src.as_ptr(), out_buf, src.len()); }
    Ok(())
}
}

#[cfg(feature = "cabi")]
pub use cabi_impl::{
    nv_updater_activate_boot_assets, nv_updater_active_ota_release_tag,
    nv_updater_boot_expected_digests, nv_updater_boot_mark_healthy,
    nv_updater_boot_resolve_from_config, nv_updater_boot_resolve_slot,
    nv_updater_boot_resolve_slot_token, nv_updater_boot_rollback, nv_updater_mark_healthy,
    nv_updater_mark_healthy_token,
};
