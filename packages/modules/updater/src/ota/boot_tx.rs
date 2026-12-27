//! Prepared OTA boot transaction handle (`nv_updater_prepare_ota_boot` / `commit` / `abort` /
//! `mark_healthy`), cached pre-OTA native startup recovery (`nv_updater_reconcile_native_boot_ex`),
//! and C-ABI verified OTA asset reading (`nv_updater_read_verified_ota_asset`).
//!
//! Guarantees:
//! - Native reconciliation executes ONCE per process (cached across `reconcile_native_boot_ex`
//!   and `prepare_ota_boot`) so rollback preserves `effective_config` and `relaunch_executable`.
//! - While native swap is `AwaitingHealth`, previous-release OTA slots are preserved on disk.
//! - `VerifiedSlotAssetSource`, `ACTIVE_BOOT_TOKEN`, and `NV_ACTIVE_OTA_RELEASE` are NOT
//!   activated until `nv_updater_commit_ota_boot(boot_token)` succeeds.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
#[cfg(feature = "cabi")]
use std::path::PathBuf;
#[cfg(feature = "cabi")]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(feature = "cabi")]
use nativeview_abi::{NvHostStatus, NvModStatus};
#[cfg(feature = "cabi")]
use nativeview_resources::AssetSourceChain;

#[cfg(feature = "cabi")]
use crate::config::{UpdaterRuntimeConfig, resolve_canonical_ota_scope};
#[cfg(feature = "cabi")]
use crate::error::{UpdaterError, updater_error_to_status};
use crate::factory::NativeBootRecovery;
#[cfg(feature = "cabi")]
use crate::factory::reconcile_native_boot_before_ota;
#[cfg(feature = "cabi")]
use crate::native::swap::SwapReconcileResult;
use crate::ota::boot::ProcessBootBinding;
#[cfg(feature = "cabi")]
use crate::ota::boot::{
    PreviewBootSlot, bind_process_boot_token, clear_process_boot_token_if_matching,
};
use crate::ota::boot_assets_c_api::clear_active_committed_assets;
#[cfg(feature = "cabi")]
use crate::ota::boot_assets_c_api::set_active_committed_assets;
#[cfg(feature = "cabi")]
pub use crate::ota::boot_assets_c_api::{
    nv_updater_free_buffer, nv_updater_read_verified_ota_asset,
};
#[cfg(feature = "cabi")]
use crate::ota::boot_c_api::{NV_UPDATER_BOOT_FLAG_OTA_SLOT, NV_UPDATER_BOOT_FLAG_ROLLED_BACK};
#[cfg(feature = "cabi")]
use crate::ota::hot_swap::OTA_ASSET_SOURCE_NAME;
use crate::ota::hot_swap::VerifiedSlotAssetSource;
#[cfg(feature = "cabi")]
use crate::ota::slots::OtaSlotManager;

/// Return code of native boot reconciliation: no pending native swap active.
pub const NV_UPDATER_NATIVE_BOOT_CLEAN: i32 = 0;
/// Return code of native boot reconciliation: replacement booted, awaiting health confirmation.
pub const NV_UPDATER_NATIVE_BOOT_AWAITING_HEALTH: i32 = 1;
/// Return code of native boot reconciliation: pending swap confirmed healthy.
pub const NV_UPDATER_NATIVE_BOOT_CONFIRMED: i32 = 2;
/// Return code of native boot reconciliation: failed native update rolled back to backup.
pub const NV_UPDATER_NATIVE_BOOT_ROLLED_BACK: i32 = 3;
/// Return code of native boot reconciliation: caller is not the replacement process.
pub const NV_UPDATER_NATIVE_BOOT_NOT_REPLACEMENT: i32 = 4;
/// Return code of native boot reconciliation: Windows detached rollback script spawned; caller
/// must exit cleanly without relaunching so the helper restores backup and launches the old binary.
pub const NV_UPDATER_NATIVE_BOOT_ROLLBACK_DEFERRED: i32 = 5;

#[allow(dead_code)]
struct PreparedOtaBoot {
    binding: ProcessBootBinding,
    prepared_assets: Option<Arc<VerifiedSlotAssetSource>>,
    committed: bool,
}

#[cfg(feature = "cabi")]
static NEXT_TX_TOKEN: AtomicU64 = AtomicU64::new(1);

fn prepared_boot_table() -> &'static Mutex<HashMap<u64, PreparedOtaBoot>> {
    static TABLE: OnceLock<Mutex<HashMap<u64, PreparedOtaBoot>>> = OnceLock::new();
    TABLE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cached_native_recovery() -> &'static Mutex<Option<NativeBootRecovery>> {
    static CACHE: OnceLock<Mutex<Option<NativeBootRecovery>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// Clears the process-local cached [`NativeBootRecovery`] (used by tests when changing config).
pub fn clear_native_boot_recovery_cache() {
    *cached_native_recovery()
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;
}

/// Clears all prepared OTA boot transaction handles, active committed OTA asset override state,
/// and cached native boot recovery (intended for isolated test harnesses).
pub fn clear_prepared_ota_boots() {
    prepared_boot_table()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    clear_active_committed_assets(None);
    clear_native_boot_recovery_cache();
}

/// Runs [`reconcile_native_boot_before_ota`] at most once per process, caching the first
/// [`NativeBootRecovery`] so subsequent calls (e.g. `nv_updater_prepare_ota_boot`) reuse the
/// exact `effective_config`, `outcome`, and `relaunch_executable` without double-reconciling.
#[cfg(feature = "cabi")]
pub(crate) fn reconcile_native_boot_cached() -> Result<Option<NativeBootRecovery>, UpdaterError> {
    {
        let guard = cached_native_recovery()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(ref cached) = *guard {
            return Ok(Some(cached.clone()));
        }
    }
    let Some(cfg) = UpdaterRuntimeConfig::discover()? else {
        return Ok(None);
    };
    let rec = reconcile_native_boot_before_ota(cfg)?;
    let mut guard = cached_native_recovery()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(ref existing) = *guard {
        return Ok(Some(existing.clone()));
    }
    *guard = Some(rec.clone());
    Ok(Some(rec))
}

#[cfg(feature = "cabi")]
fn native_boot_status_code(outcome: &SwapReconcileResult) -> i32 {
    match outcome {
        SwapReconcileResult::Clean => NV_UPDATER_NATIVE_BOOT_CLEAN,
        SwapReconcileResult::AwaitingHealth { .. } => NV_UPDATER_NATIVE_BOOT_AWAITING_HEALTH,
        SwapReconcileResult::ConfirmedHealthy { .. } => NV_UPDATER_NATIVE_BOOT_CONFIRMED,
        SwapReconcileResult::RolledBack { .. } => NV_UPDATER_NATIVE_BOOT_ROLLED_BACK,
        SwapReconcileResult::NotReplacementProcess => NV_UPDATER_NATIVE_BOOT_NOT_REPLACEMENT,
        SwapReconcileResult::RollbackDeferred { .. } => NV_UPDATER_NATIVE_BOOT_ROLLBACK_DEFERRED,
    }
}

/// Relaunches a restored native executable forwarding `std::env::args_os().skip(1)` via `exec` on
/// desktop Unix or `CreateProcessW` + `exit(0)` on Windows (no-op when `NV_UPDATER_NO_RELAUNCH=1`).
///
/// # Safety
/// `path_ptr..path_len` must be valid readable UTF-8 memory for the duration of the call.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_relaunch_executable(
    path_ptr: *const u8,
    path_len: usize,
) -> i32 {
    if path_ptr.is_null() || path_len == 0 {
        return NvModStatus::InvalidArg as i32;
    }
    // SAFETY: Caller guarantees `path_ptr..path_len` is valid readable memory.
    let Ok(exe) = core::str::from_utf8(unsafe { core::slice::from_raw_parts(path_ptr, path_len) })
    else {
        return NvModStatus::InvalidArg as i32;
    };
    if exe.is_empty() || std::env::var("NV_UPDATER_NO_RELAUNCH").is_ok_and(|v| v == "1") {
        return NvModStatus::Ok as i32;
    }
    #[cfg(windows)]
    {
        match std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            .spawn()
        {
            Ok(_child) => std::process::exit(0),
            Err(_) => NvModStatus::IoError as i32,
        }
    }
    #[cfg(all(unix, not(target_os = "ios")))]
    {
        use std::os::unix::process::CommandExt;
        let mut cmd = std::process::Command::new(exe);
        cmd.args(std::env::args_os().skip(1));
        let _err = cmd.exec();
        NvModStatus::IoError as i32
    }
    #[cfg(not(any(windows, all(unix, not(target_os = "ios")))))]
    {
        NvModStatus::Unsupported as i32
    }
}

/// C ABI startup native recovery entry point invoked by native host shells BEFORE OTA slot
/// resolution, writing any restored `relaunch_executable` path on rollback into `out_relaunch_buf`.
///
/// Caches the first [`NativeBootRecovery`] result so a following [`nv_updater_prepare_ota_boot`]
/// reuses `effective_config` without double-reconciling.
///
/// # Safety
/// Non-null output buffers and length pointers must be valid for writes up to `out_relaunch_cap`.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_reconcile_native_boot_ex(
    out_relaunch_buf: *mut u8,
    out_relaunch_cap: usize,
    out_relaunch_len: *mut usize,
) -> i32 {
    let rec_opt = match reconcile_native_boot_cached() {
        Ok(r) => r,
        Err(ref err) => return updater_error_to_status(err) as i32,
    };
    let Some(rec) = rec_opt else {
        if !out_relaunch_len.is_null() {
            // SAFETY: Non-null caller output length pointer.
            unsafe { *out_relaunch_len = 0; }
        }
        return NV_UPDATER_NATIVE_BOOT_CLEAN;
    };
    let relaunch_str = rec
        .relaunch_executable
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    // SAFETY: Caller output buffer contract validated inside `write_buf`.
    if unsafe {
        write_buf(
            relaunch_str.as_bytes(),
            out_relaunch_buf,
            out_relaunch_cap,
            out_relaunch_len,
        )
    }
    .is_err()
    {
        return NvHostStatus::BufferTooSmall as i32;
    }
    native_boot_status_code(&rec.outcome)
}

/// C ABI startup native recovery entry point delegating to [`nv_updater_reconcile_native_boot_ex`].
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_reconcile_native_boot() -> i32 {
    // SAFETY: Null output pointers request no relaunch path copy.
    unsafe { nv_updater_reconcile_native_boot_ex(core::ptr::null_mut(), 0, core::ptr::null_mut()) }
}

/// Prepares a generation-bound OTA boot transaction WITHOUT activating `VerifiedSlotAssetSource`,
/// binding `ACTIVE_BOOT_TOKEN`, or committing `NV_ACTIVE_OTA_RELEASE` (`P0.8`).
///
/// Reuses the cached [`NativeBootRecovery`] result (`P0.3`), preserves prior-release OTA slots on
/// disk while `AwaitingHealth`, verifies slot assets into a prepared source, and returns an opaque
/// `out_boot_token` handle (`>= 1` when an OTA slot is prepared, `0` for embedded).
///
/// # Safety
/// All non-null output buffers and length pointers must be valid for writes up to their capacities.
#[cfg(feature = "cabi")]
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
    let recovery = match reconcile_native_boot_cached() {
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

    let resolved_opt =
        match mgr.resolve_boot_slot_with_preflight_unbound(|preview: &PreviewBootSlot| {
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
                preflight_buf(
                    p_wasm.as_bytes(),
                    out_wasm_path_buf,
                    out_wasm_path_cap,
                    out_wasm_path_len,
                ) & preflight_buf(
                    p_assets.as_bytes(),
                    out_assets_dir_buf,
                    out_assets_dir_cap,
                    out_assets_dir_len,
                ) & preflight_buf(
                    preview.release_tag.as_bytes(),
                    out_release_tag_buf,
                    out_release_tag_cap,
                    out_release_tag_len,
                ) & preflight_buf(
                    preview.wasm_sha256.as_bytes(),
                    out_wasm_sha_buf,
                    out_wasm_sha_cap,
                    out_wasm_sha_len,
                ) & preflight_buf(
                    preview.assets_manifest_sha256.as_bytes(),
                    out_assets_sha_buf,
                    out_assets_sha_cap,
                    out_assets_sha_len,
                )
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
            .and_then(|()| {
                write_buf(assets_str.as_bytes(), out_assets_dir_buf, out_assets_dir_cap, out_assets_dir_len)
            })
            .and_then(|()| {
                write_buf(release_tag.as_bytes(), out_release_tag_buf, out_release_tag_cap, out_release_tag_len)
            })
            .and_then(|()| {
                write_buf(wasm_sha.as_bytes(), out_wasm_sha_buf, out_wasm_sha_cap, out_wasm_sha_len)
            })
            .and_then(|()| {
                write_buf(assets_sha.as_bytes(), out_assets_sha_buf, out_assets_sha_cap, out_assets_sha_len)
            })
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
/// [`VerifiedSlotAssetSource`] on [`AssetSourceChain::global`] and native C++/Apple asset override
/// hooks, and binding its process-global `ACTIVE_BOOT_TOKEN`.
#[cfg(feature = "cabi")]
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
        Some(src) => {
            set_active_committed_assets(Some((boot_token, Arc::clone(&src))));
            chain.register(src);
        }
        None => {
            set_active_committed_assets(None);
            let _ = chain.unregister(OTA_ASSET_SOURCE_NAME);
        }
    }
    bind_process_boot_token(binding);
    NvModStatus::Ok as i32
}

/// Aborts a prepared (or failed) OTA boot transaction identified by `boot_token`, clears the
/// active OTA asset override + `VerifiedSlotAssetSource` + matching process `ACTIVE_BOOT_TOKEN`,
/// and transactionally rolls back the exact slot generation.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_abort_ota_boot(boot_token: u64) -> i32 {
    AssetSourceChain::global().unregister(OTA_ASSET_SOURCE_NAME);
    clear_active_committed_assets(Some(boot_token));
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
    clear_process_boot_token_if_matching(&entry.binding.root, &entry.binding.token);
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
#[cfg(feature = "cabi")]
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

#[cfg(feature = "cabi")]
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

#[cfg(feature = "cabi")]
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
