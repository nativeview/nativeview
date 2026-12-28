//! Signed WASM + static asset OTA engine (`applier`, `manifest`, `compliance`, `slots`, `hot_swap`, `boot_c_api`).

pub mod applier;
mod boot;
pub(crate) use boot::assets_c_api as boot_assets_c_api;
pub use boot::c_api as boot_c_api;
pub(crate) use boot::registry as boot_registry;
pub use boot::tx as boot_tx;
pub mod compliance;
pub mod hot_swap;
pub mod manifest;
pub mod slots;
pub mod state;
mod verify;

pub use applier::OtaSlotApplier;
pub use boot::{
    PreviewBootSlot, ProcessBootBinding, active_process_boot_token,
    active_process_boot_token_for_root, bind_process_boot_token,
    clear_process_boot_token_if_matching, clear_process_boot_tokens, latest_process_boot_binding,
};
pub use boot_tx::{
    NV_UPDATER_NATIVE_BOOT_AWAITING_HEALTH, NV_UPDATER_NATIVE_BOOT_CLEAN,
    NV_UPDATER_NATIVE_BOOT_CONFIRMED, NV_UPDATER_NATIVE_BOOT_NOT_REPLACEMENT,
    NV_UPDATER_NATIVE_BOOT_ROLLBACK_DEFERRED, NV_UPDATER_NATIVE_BOOT_ROLLED_BACK,
    clear_native_boot_recovery_cache, clear_prepared_ota_boots,
};
#[cfg(feature = "cabi")]
pub use boot_tx::{
    nv_updater_abort_ota_boot, nv_updater_commit_ota_boot, nv_updater_free_buffer,
    nv_updater_mark_ota_boot_healthy, nv_updater_prepare_ota_boot,
    nv_updater_read_verified_ota_asset, nv_updater_reconcile_native_boot,
    nv_updater_reconcile_native_boot_ex, nv_updater_relaunch_executable,
};
pub use compliance::{
    BANNED_NATIVE_EXTENSIONS, detect_native_binary_magic, validate_ota_asset,
    validate_ota_rel_path, validate_ota_wasm,
};
pub use hot_swap::{
    HotSwapGuestHooks, HotSwapResult, OTA_ASSET_SOURCE_NAME, OtaHotSwapCoordinator,
    VerifiedSlotAssetSource,
};
pub use manifest::{OtaManifest, parse_and_verify_ota_payload, parse_signed_ota_manifest};
pub use slots::{BootToken, OtaSlotManager, ResolvedBootSlot, SlotId, SlotMetadata, SlotState};

/// Canonical content-addressed URL derivation for OTA assets declared in `assets.nvmanifest`.
///
/// - When `manifest_base_url` is non-empty: `<trimmed_base>/<sha256_hex>/<rel_path>`.
/// - When `manifest_base_url` is empty: `<parent_of_assets_manifest_url>/assets/<sha256_hex>/<rel_path>`.
pub fn resolve_ota_asset_url(
    assets_manifest_url: &str,
    manifest_base_url: &str,
    rel_path: &str,
    sha256_hex: &str,
) -> Result<String, crate::error::UpdaterError> {
    compliance::validate_ota_rel_path(rel_path)?;
    let sha = crate::crypto::normalize_hex_lower(sha256_hex);
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(crate::error::UpdaterError::InvalidArg(format!(
            "invalid OTA asset sha256 `{sha256_hex}`"
        )));
    }
    let base = manifest_base_url.trim().trim_end_matches('/');
    let url = if !base.is_empty() {
        format!("{base}/{sha}/{rel_path}")
    } else {
        let parent = assets_manifest_url
            .rsplit_once('/')
            .map(|(prefix, _)| prefix)
            .filter(|p| !p.is_empty())
            .ok_or_else(|| {
                crate::error::UpdaterError::InvalidArg(format!(
                    "cannot derive asset base URL from `{assets_manifest_url}`"
                ))
            })?;
        format!("{parent}/assets/{sha}/{rel_path}")
    };
    crate::crypto::validate_update_url("asset_entry_url", &url)?;
    Ok(url)
}
