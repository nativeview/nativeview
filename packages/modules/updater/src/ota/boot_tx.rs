//! Prepared OTA boot transaction handle (`nv_updater_prepare_ota_boot` / `commit` / `abort` /
//! `mark_healthy`) and pre-OTA native startup recovery C ABI (`nv_updater_reconcile_native_boot`).
//!
//! Guarantees:
//! - Native rollback completes BEFORE `OtaSlotManager` opens (so a failed v3 never wipes v2's OTA slots).
//! - `VerifiedSlotAssetSource` and `NV_ACTIVE_OTA_RELEASE` are NOT activated until the host commits
//!   the exact `boot_token` handle AFTER `AppModule::from_interface` succeeds.
//! - Aborting or confirming health targets the exact `boot_token` handle rather than picking the
//!   latest process-global boot record.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use nativeview_abi::{NvHostStatus, NvModStatus};
use nativeview_resources::AssetSourceChain;

use crate::config::{UpdaterRuntimeConfig, resolve_canonical_ota_scope};
use crate::error::updater_error_to_status;
use crate::factory::reconcile_native_boot_before_ota;
use crate::native::swap::SwapReconcileResult;
use crate::ota::boot::{
    PreviewBootSlot, ProcessBootBinding, bind_process_boot_token,
};
use crate::ota::boot_c_api::{NV_UPDATER_BOOT_FLAG_OTA_SLOT, NV_UPDATER_BOOT_FLAG_ROLLED_BACK};
use crate::ota::hot_swap::{OTA_ASSET_SOURCE_NAME, VerifiedSlotAssetSource};
use crate::ota::slots::OtaSlotManager;

/// Return code of [`nv_updater_reconcile_native_boot`]: no pending native swap active.
pub const NV_UPDATER_NATIVE_BOOT_CLEAN: i32 = 0;
/// Return code of [`nv_updater_reconcile_native_boot`]: replacement booted, awaiting health confirmation.
pub const NV_UPDATER_NATIVE_BOOT_AWAITING_HEALTH: i32 = 1;
/// Return code of [`nv_updater_reconcile_native_boot`]: pending swap confirmed healthy.
pub const NV_UPDATER_NATIVE_BOOT_CONFIRMED: i32 = 2;
/// Return code of [`nv_updater_reconcile_native_boot`]: failed native update rolled back to backup.
pub const NV_UPDATER_NATIVE_BOOT_ROLLED_BACK: i32 = 3;
/// Return code of [`nv_updater_reconcile_native_boot`]: caller is not the replacement process.
pub const NV_UPDATER_NATIVE_BOOT_NOT_REPLACEMENT: i32 = 4;

struct PreparedOtaBoot {
    binding: ProcessBootBinding,
    prepared_assets: Option<Arc<VerifiedSlotAssetSource>>,
    committed: bool,
}

static NEXT_TX_TOKEN: AtomicU64 = AtomicU64::new(1);

fn prepared_boot_table() -> &'static Mutex<HashMap<u64, PreparedOtaBoot>> {
    static TABLE: OnceLock<Mutex<HashMap<u64, PreparedOtaBoot>>> = OnceLock::new();
    TABLE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Clears all prepared OTA boot transaction handles (intended for isolated test harnesses).
pub fn clear_prepared_ota_boots() {
    prepared_boot_table()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

/// C ABI startup native recovery entry point invoked by native host shells BEFORE OTA slot
/// resolution (`P0.3`).
///
/// Returns `NV_UPDATER_NATIVE_BOOT_*` (`>= 0`) on success or `< 0` (`NvModStatus`) on error.
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_reconcile_native_boot() -> i32 {
    let cfg = match UpdaterRuntimeConfig::discover() {
        Ok(Some(c)) => c,
        Ok(None) => return NV_UPDATER_NATIVE_BOOT_CLEAN,
        Err(ref err) => return updater_error_to_status(err) as i32,
    };
    match reconcile_native_boot_before_ota(cfg) {
        Ok(rec) => match rec.outcome {
            SwapReconcileResult::Clean => NV_UPDATER_NATIVE_BOOT_CLEAN,
            SwapReconcileResult::AwaitingHealth { .. } => NV_UPDATER_NATIVE_BOOT_AWAITING_HEALTH,
            SwapReconcileResult::ConfirmedHealthy { .. } => NV_UPDATER_NATIVE_BOOT_CONFIRMED,
            SwapReconcileResult::RolledBack { .. } => NV_UPDATER_NATIVE_BOOT_ROLLED_BACK,
            SwapReconcileResult::NotReplacementProcess => NV_UPDATER_NATIVE_BOOT_NOT_REPLACEMENT,
        },
        Err(ref err) => updater_error_to_status(err) as i32,
    }
}

/// Prepares a generation-bound OTA boot transaction WITHOUT activating `VerifiedSlotAssetSource`
/// or committing `NV_ACTIVE_OTA_RELEASE` (`P0.8`).
///
/// Runs [`reconcile_native_boot_before_ota`] FIRST (`P0.3`), opens `OtaSlotManager` with the
/// restored/effective config scope, verifies slot assets into a prepared source, and returns an
/// opaque `out_boot_token` handle (`>= 1` when an OTA slot is prepared, `0` for embedded).
///
/// # Safety
/// All non-null output buffers and length pointers must be valid for writes up to their capacities.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn nv_updater_prepare_ota_boot(
    out_boot_token: *mut u64,
    out_wasm_path_buf: *mut u8,
    out_wasm_path_cap: usize,
    out_wasm_path_len: *mut usize,
    out_assets_dir_buf: *mut u8,
    out_assets_dir_cap: usize,
    out_assets_dir_len: *mut usize,
    out_release_tag_buf: *mut u8,
    out_release_tag_cap: usize,
    out_release_tag_len: *mut usize,
    out_wasm_sha_buf: *mut u8,
    out_wasm_sha_cap: usize,
    out_wasm_sha_len: *mut usize,
    out_assets_sha_buf: *mut u8,
    out_assets_sha_cap: usize,
    out_assets_sha_len: *mut usize,
    out_flags: *mut u32,
) -> i32 {
    if !out_boot_token.is_null() {
        // SAFETY: Non-null caller output pointer for a single `u64`.
        unsafe { *out_boot_token = 0; }
    }
    let raw_cfg = match UpdaterRuntimeConfig::discover() {
        Ok(Some(c)) => c,
        Ok(None) => return NvModStatus::NotFound as i32,
        Err(ref err) => return updater_error_to_status(err) as i32,
    };
    let recovery = match reconcile_native_boot_before_ota(raw_cfg) {
        Ok(r) => r,
        Err(ref err) => return updater_error_to_status(err) as i32,
    };
    let scope = match resolve_canonical_ota_scope(&recovery.effective_config) {
        Ok(s) => s,
        Err(ref err) => return updater_error_to_status(err) as i32,
    };
    let mut mgr = match OtaSlotManager::open_scoped(
        &scope.data_dir,
        &scope.app_id,
        &scope.ota_channel,
        &scope.native_version,
        scope.native_sequence,
        scope.native_artifact_sha256.clone(),
        &scope.native_fingerprint,
    ) {
        Ok(m) => m,
        Err(ref err) => return updater_error_to_status(err) as i32,
    };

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
        // SAFETY: Each preflight checks null pointers before writing required lengths.
        unsafe {
            preflight_buf(p_wasm.as_bytes(), out_wasm_path_buf, out_wasm_path_cap, out_wasm_path_len)
                & preflight_buf(p_assets.as_bytes(), out_assets_dir_buf, out_assets_dir_cap, out_assets_dir_len)
                & preflight_buf(preview.release_tag.as_bytes(), out_release_tag_buf, out_release_tag_cap, out_release_tag_len)
        }
    }) {
        Ok(opt) => opt,
        Err(ref err) => return updater_error_to_status(err) as i32,
    };
    let Some(resolved) = resolved_opt else {
        return NvHostStatus::BufferTooSmall as i32;
    };

    let wasm_sha = resolved
        .metadata
        .as_ref()
        .map(|m| m.wasm_sha256.clone())
        .unwrap_or_default();
    let assets_sha = resolved
        .metadata
        .as_ref()
        .and_then(|m| m.assets_manifest_sha256.clone())
        .unwrap_or_default();

    // Prepare VerifiedSlotAssetSource without registering it yet (fail-closed rollback on error).
    let prepared_assets = if let Some(slot) = resolved.slot {
        let slot_dir = mgr.slot_dir(slot);
        let manifest_path = slot_dir.join("assets.nvmanifest");
        if !assets_sha.is_empty() {
            match VerifiedSlotAssetSource::from_slot_dir(&slot_dir, Some(&assets_sha)) {
                Ok(src) => Some(Arc::new(src)),
                Err(ref err) => {
                    let _ = mgr.rollback_transaction(
                        slot,
                        &resolved.boot_token.update_id,
                        resolved.boot_token.generation,
                    );
                    return updater_error_to_status(err) as i32;
                }
            }
        } else if manifest_path.is_file() {
            let _ = mgr.rollback_transaction(
                slot,
                &resolved.boot_token.update_id,
                resolved.boot_token.generation,
            );
            return NvModStatus::PermissionDenied as i32;
        } else {
            None
        }
    } else {
        None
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
        unsafe { *out_flags = flags; }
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
    let release_tag = resolved
        .slot
        .zip(resolved.metadata.as_ref())
        .map(|(s, m)| format!("{}:{}:{}", s.as_str(), m.update_id, m.sequence))
        .unwrap_or_default();

    // SAFETY: Caller output buffers validated via `write_buf`.
    let write_ok = unsafe {
        write_buf(wasm_str.as_bytes(), out_wasm_path_buf, out_wasm_path_cap, out_wasm_path_len)
            .and_then(|()| write_buf(assets_str.as_bytes(), out_assets_dir_buf, out_assets_dir_cap, out_assets_dir_len))
            .and_then(|()| write_buf(release_tag.as_bytes(), out_release_tag_buf, out_release_tag_cap, out_release_tag_len))
            .and_then(|()| write_buf(wasm_sha.as_bytes(), out_wasm_sha_buf, out_wasm_sha_cap, out_wasm_sha_len))
            .and_then(|()| write_buf(assets_sha.as_bytes(), out_assets_sha_buf, out_assets_sha_cap, out_assets_sha_len))
    };
    if write_ok.is_err() {
        return NvHostStatus::BufferTooSmall as i32;
    }

    if resolved.slot.is_some() {
        let handle = NEXT_TX_TOKEN.fetch_add(1, Ordering::Relaxed);
        let binding = ProcessBootBinding {
            root: PathBuf::from(mgr.root_dir()),
            app_id: scope.app_id,
            channel: scope.ota_channel,
            native_version: scope.native_version,
            native_fingerprint: scope.native_fingerprint,
            wasm_sha256: (!wasm_sha.is_empty()).then_some(wasm_sha),
            assets_manifest_sha256: (!assets_sha.is_empty()).then_some(assets_sha),
            token: resolved.boot_token,
        };
        prepared_boot_table()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                handle,
                PreparedOtaBoot {
                    binding,
                    prepared_assets,
                    committed: false,
                },
            );
        if !out_boot_token.is_null() {
            // SAFETY: Non-null caller output pointer for a single `u64`.
            unsafe { *out_boot_token = handle; }
        }
    }
    NvModStatus::Ok as i32
}

/// Commits a prepared OTA boot transaction identified by `boot_token`, activating its prepared
/// [`VerifiedSlotAssetSource`] on [`AssetSourceChain::global`] and binding its process token.
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_commit_ota_boot(boot_token: u64) -> i32 {
    if boot_token == 0 {
        return NvModStatus::InvalidArg as i32;
    }
    let (binding, assets) = {
        let mut table = prepared_boot_table()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(entry) = table.get_mut(&boot_token) else {
            return NvModStatus::NotFound as i32;
        };
        entry.committed = true;
        (entry.binding.clone(), entry.prepared_assets.clone())
    };
    let chain = AssetSourceChain::global();
    match assets {
        Some(src) => chain.register(src),
        None => {
            let _ = chain.unregister(OTA_ASSET_SOURCE_NAME);
        }
    }
    bind_process_boot_token(binding);
    NvModStatus::Ok as i32
}

/// Aborts a prepared (or failed) OTA boot transaction identified by `boot_token`, unregisters
/// `VerifiedSlotAssetSource`, and transactionally rolls back the exact slot generation.
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_abort_ota_boot(boot_token: u64) -> i32 {
    AssetSourceChain::global().unregister(OTA_ASSET_SOURCE_NAME);
    if boot_token == 0 {
        return NvModStatus::Ok as i32;
    }
    let entry = prepared_boot_table()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&boot_token);
    let Some(entry) = entry else {
        return NvModStatus::NotFound as i32;
    };
    let Some(slot) = entry.binding.token.slot else {
        return NvModStatus::Ok as i32;
    };
    let Ok(mut mgr) = OtaSlotManager::open_scoped(
        &entry.binding.root,
        &entry.binding.app_id,
        &entry.binding.channel,
        &entry.binding.native_version,
        0,
        None,
        &entry.binding.native_fingerprint,
    ) else {
        return NvModStatus::IoError as i32;
    };
    match mgr.rollback_transaction(
        slot,
        &entry.binding.token.update_id,
        entry.binding.token.generation,
    ) {
        Ok(_) => NvModStatus::Ok as i32,
        Err(ref err) => updater_error_to_status(err) as i32,
    }
}

/// Marks the exact committed OTA boot transaction `boot_token` healthy (refusing unknown or
/// uncommitted tokens rather than picking the latest process-global record).
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_mark_ota_boot_healthy(boot_token: u64) -> i32 {
    if boot_token == 0 {
        return NvModStatus::InvalidArg as i32;
    }
    let binding = {
        let table = prepared_boot_table()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(entry) = table.get(&boot_token) else {
            return NvModStatus::NotFound as i32;
        };
        if !entry.committed {
            return NvModStatus::InternalError as i32;
        }
        entry.binding.clone()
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
        Ok(_) => {
            if let Some(updated_tok) = mgr.bound_boot_token().cloned() {
                let mut table = prepared_boot_table()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if let Some(entry) = table.get_mut(&boot_token) {
                    entry.binding.token = updated_tok;
                }
            }
            NvModStatus::Ok as i32
        }
        Err(ref err) => updater_error_to_status(err) as i32,
    }
}

unsafe fn preflight_buf(src: &[u8], ptr: *mut u8, cap: usize, len_out: *mut usize) -> bool {
    if ptr.is_null() && len_out.is_null() {
        return true;
    }
    if !len_out.is_null() {
        // SAFETY: Non-null caller length pointer.
        unsafe { *len_out = src.len(); }
    }
    src.is_empty() || (!ptr.is_null() && cap >= src.len())
}

unsafe fn write_buf(src: &[u8], ptr: *mut u8, cap: usize, len_out: *mut usize) -> Result<(), ()> {
    if ptr.is_null() && len_out.is_null() {
        return Ok(());
    }
    if !len_out.is_null() {
        // SAFETY: Non-null caller length pointer.
        unsafe { *len_out = src.len(); }
    }
    if src.is_empty() {
        return Ok(());
    }
    if ptr.is_null() || cap < src.len() {
        return Err(());
    }
    // SAFETY: Caller guarantees `ptr` has at least `cap >= src.len()` writable bytes.
    unsafe { core::ptr::copy_nonoverlapping(src.as_ptr(), ptr, src.len()); }
    Ok(())
}
