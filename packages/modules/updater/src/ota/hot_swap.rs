//! Transactional live in-process WASM + [`AssetSourceChain`] OTA hot-swap coordinator and
//! authenticated [`VerifiedSlotAssetSource`].
//!
//! Guarantees:
//! - Only files declared in an authenticated `NVAM0001` `assets.nvmanifest` (verified by exact
//!   size + SHA-256 on every read) are ever served via `asset://`.
//! - Prepares & verifies [`VerifiedSlotAssetSource`] and the replacement guest BEFORE publishing
//!   either into live state.
//! - Uses transaction-checked [`OtaSlotManager::rollback_transaction`] under `state.lock` so a
//!   failing hot-swap NEVER blacklists or undoes a concurrent update.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_assets::AssetManifest;
use nativeview_resources::{
    AssetError, AssetPayload, AssetSource, AssetSourceChain, decode_relative_asset_path,
    read_contained_file, strip_uri_scheme,
};

use crate::crypto::verify_sha256_bytes;
use crate::error::UpdaterError;
use crate::ota::compliance::validate_ota_rel_path;
use crate::ota::slots::{BootToken, OtaSlotManager, SlotId};
use crate::policy::MAX_OTA_ASSET_BYTES;
use crate::spec::ActiveSlotInfo;

/// Stable source name registered at the head of [`AssetSourceChain`] during OTA activation.
pub const OTA_ASSET_SOURCE_NAME: &str = "nv.updater.ota_slot";

/// Guest runner hooks invoked by [`OtaHotSwapCoordinator`] to snapshot state, prepare/commit a
/// replacement WASM guest module, and restore state without coupling `nativeview-updater` directly
/// to a specific WASM runtime backend.
pub trait HotSwapGuestHooks {
    /// Captures serializable UI/app state from the currently running guest before swap.
    fn snapshot_state(&mut self) -> Result<Vec<u8>, UpdaterError>;

    /// Compiles and instantiates `wasm_bytes` as the active guest module.
    fn load_wasm(&mut self, wasm_bytes: &[u8]) -> Result<(), UpdaterError>;

    /// Restores previously snapshotted state into the newly loaded guest.
    fn restore_state(&mut self, snapshot: &[u8]) -> Result<(), UpdaterError>;

    /// Returns `true` when this guest runner implements two-phase transactional
    /// [`Self::prepare_replacement`] / [`Self::commit_replacement`] / [`Self::abort_replacement`]
    /// so the original live guest stays untouched until commit.
    fn supports_transactional_prepare(&self) -> bool {
        false
    }

    /// Prepares, restores `snapshot`, and validates the replacement guest WITHOUT publishing it
    /// or replacing the currently live guest.
    fn prepare_replacement(
        &mut self,
        _wasm_bytes: &[u8],
        _snapshot: &[u8],
    ) -> Result<(), UpdaterError> {
        Err(UpdaterError::Unsupported(
            "guest does not implement transactional prepare_replacement".into(),
        ))
    }

    /// Atomically publishes the previously prepared replacement guest as the live guest.
    fn commit_replacement(&mut self) -> Result<(), UpdaterError> {
        Err(UpdaterError::Unsupported(
            "guest does not implement transactional commit_replacement".into(),
        ))
    }

    /// Discards any prepared replacement guest while leaving the original live guest intact.
    fn abort_replacement(&mut self) -> Result<(), UpdaterError> {
        Ok(())
    }
}

/// Authenticated [`AssetSource`] serving files strictly declared in a verified `NVAM0001`
/// `assets.nvmanifest` inside an OTA slot directory.
///
/// Any `asset://` path not listed in the authenticated manifest is rejected, and every read
/// verifies exact byte length and SHA-256 digest before returning bytes.
#[derive(Debug, Clone)]
pub struct VerifiedSlotAssetSource {
    assets_root: PathBuf,
    declared: HashMap<String, (u64, String)>,
}

impl VerifiedSlotAssetSource {
    /// Loads and authenticates `<slot_dir>/assets.nvmanifest` against `expected_manifest_sha256`
    /// (when provided), building a fail-closed asset lookup table rooted at `<slot_dir>/assets`.
    pub fn from_slot_dir(
        slot_dir: impl AsRef<Path>,
        expected_manifest_sha256: Option<&str>,
    ) -> Result<Self, UpdaterError> {
        let slot_dir = slot_dir.as_ref();
        let manifest_path = slot_dir.join("assets.nvmanifest");
        let manifest_raw = fs::read(&manifest_path).map_err(|e| {
            UpdaterError::NotFound(format!(
                "missing authenticated `assets.nvmanifest` at `{}`: {e}",
                manifest_path.display()
            ))
        })?;
        if let Some(expected) = expected_manifest_sha256 {
            verify_sha256_bytes(&manifest_raw, expected)?;
        }
        let manifest = AssetManifest::decode(&manifest_raw).map_err(|e| {
            UpdaterError::InvalidArg(format!("invalid NVAM0001 assets.nvmanifest: {e}"))
        })?;
        let mut declared = HashMap::with_capacity(manifest.entries().len());
        let mut total = 0u64;
        for entry in manifest.entries() {
            validate_ota_rel_path(&entry.path)?;
            total = total
                .checked_add(entry.size)
                .ok_or(UpdaterError::PayloadTooLarge {
                    actual: u64::MAX,
                    max: u64::from(MAX_OTA_ASSET_BYTES),
                })?;
            if total > u64::from(MAX_OTA_ASSET_BYTES) {
                return Err(UpdaterError::PayloadTooLarge {
                    actual: total,
                    max: u64::from(MAX_OTA_ASSET_BYTES),
                });
            }
            declared.insert(entry.path.clone(), (entry.size, entry.sha256_hex()));
        }
        Ok(Self {
            assets_root: slot_dir.join("assets"),
            declared,
        })
    }

    /// Returns the number of authenticated assets declared in `assets.nvmanifest`.
    #[must_use]
    pub fn declared_count(&self) -> usize {
        self.declared.len()
    }

    /// Returns `true` if `rel_path` is declared in the authenticated `assets.nvmanifest`.
    #[must_use]
    pub fn contains_declared(&self, rel_path: &str) -> bool {
        self.declared.contains_key(rel_path)
    }

    /// Returns the slot `assets/` directory path.
    #[must_use]
    pub fn assets_root(&self) -> &Path {
        &self.assets_root
    }
}

impl AssetSource for VerifiedSlotAssetSource {
    fn name(&self) -> &'static str {
        OTA_ASSET_SOURCE_NAME
    }

    fn can_load(&self, uri: &str) -> bool {
        strip_uri_scheme(uri, "asset://").is_some()
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        let rel = strip_uri_scheme(uri, "asset://")?;
        let clean = match decode_relative_asset_path(rel) {
            Ok(p) => p,
            Err(e) => return Some(Err(e)),
        };
        let Some((expected_size, expected_sha)) = self.declared.get(&clean) else {
            return Some(Err(AssetError::InvalidUri(format!(
                "OTA asset `{clean}` is not declared in authenticated assets.nvmanifest"
            ))));
        };
        match read_contained_file(&self.assets_root, &clean, MAX_OTA_ASSET_BYTES as usize) {
            Ok(mut payload) => {
                if payload.bytes.len() as u64 != *expected_size {
                    return Some(Err(AssetError::Io(format!(
                        "OTA asset `{clean}` size mismatch: expected {expected_size}, got {}",
                        payload.bytes.len()
                    ))));
                }
                if let Err(err) = verify_sha256_bytes(&payload.bytes, expected_sha) {
                    return Some(Err(AssetError::Io(format!(
                        "OTA asset `{clean}` digest verification failed: {err}"
                    ))));
                }
                if payload.media_type.is_none() {
                    payload.media_type = Some(mime_hint_for_path(Path::new(&clean)).into());
                }
                Some(Ok(payload))
            }
            Err(e) => Some(Err(e)),
        }
    }
}

fn mime_hint_for_path(path: &Path) -> &'static str {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return "application/octet-stream";
    };
    if ext.eq_ignore_ascii_case("png") {
        "image/png"
    } else if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") {
        "image/jpeg"
    } else if ext.eq_ignore_ascii_case("webp") {
        "image/webp"
    } else if ext.eq_ignore_ascii_case("svg") {
        "image/svg+xml"
    } else if ext.eq_ignore_ascii_case("json") {
        "application/json"
    } else if ext.eq_ignore_ascii_case("txt") {
        "text/plain"
    } else if ext.eq_ignore_ascii_case("ttf") {
        "font/ttf"
    } else if ext.eq_ignore_ascii_case("otf") {
        "font/otf"
    } else if ext.eq_ignore_ascii_case("woff2") {
        "font/woff2"
    } else {
        "application/octet-stream"
    }
}

/// Outcome of an [`OtaHotSwapCoordinator::perform_hot_swap`] operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotSwapResult {
    /// Slot now running after the hot-swap completed.
    pub slot: SlotId,
    /// Snapshot of active slot info (`healthy == false` until caller invokes `mark_healthy`).
    pub slot_info: ActiveSlotInfo,
    /// Byte size of the preserved guest state snapshot.
    pub restored_state_bytes: usize,
    /// Generation-bound [`BootToken`] for confirming health via `mark_healthy_with_token`.
    pub boot_token: BootToken,
}

/// Coordinates transactional live WASM + [`AssetSourceChain`] swapping over an [`OtaSlotManager`].
pub struct OtaHotSwapCoordinator<'a> {
    slots: &'a mut OtaSlotManager,
    asset_chain: &'a AssetSourceChain,
    embedded_wasm_fallback: Option<&'a [u8]>,
}

impl<'a> OtaHotSwapCoordinator<'a> {
    /// Creates a coordinator bound to `slots` and `asset_chain`.
    #[must_use]
    pub fn new(slots: &'a mut OtaSlotManager, asset_chain: &'a AssetSourceChain) -> Self {
        Self {
            slots,
            asset_chain,
            embedded_wasm_fallback: None,
        }
    }

    /// Supplies embedded WASM bytes used to recover the guest if a non-transactional hot-swap
    /// traps when no previous healthy OTA slot exists.
    #[must_use]
    pub fn with_embedded_wasm_fallback(mut self, wasm: &'a [u8]) -> Self {
        self.embedded_wasm_fallback = Some(wasm);
        self
    }

    /// Executes a transactional live hot-swap into the currently pending OTA slot.
    ///
    /// - Prepares & verifies [`VerifiedSlotAssetSource`] BEFORE publishing the swapped guest.
    /// - Binds the transition strictly to `(slot, update_id, generation)` under `state.lock`.
    /// - Uses transaction-checked [`OtaSlotManager::rollback_transaction`] on failure so a
    ///   concurrent update is never blacklisted or undone.
    pub fn perform_hot_swap(
        &mut self,
        hooks: &mut dyn HotSwapGuestHooks,
    ) -> Result<HotSwapResult, UpdaterError> {
        let pending = self.slots.state().pending_slot.ok_or_else(|| {
            UpdaterError::StateError("no pending OTA slot available for hot-swap".into())
        })?;
        let expected_generation = self.slots.state().generation;
        let pending_meta = self
            .slots
            .state()
            .slot_meta(pending)
            .cloned()
            .ok_or_else(|| {
                UpdaterError::StateError(format!(
                    "pending OTA slot `{}` missing metadata",
                    pending.as_str()
                ))
            })?;
        let expected_update_id = pending_meta.update_id.clone();
        let previous_slot = self.slots.state().active_slot;

        // Read previous WASM fallibly up front; for non-transactional guests, fail closed if no
        // recoverable fallback guest exists!
        let previous_wasm = match previous_slot {
            Some(prev) => Some(fs::read(self.slots.slot_wasm_path(prev))?),
            None => self.embedded_wasm_fallback.map(|b| b.to_vec()),
        };
        if !hooks.supports_transactional_prepare() && previous_wasm.is_none() {
            return Err(UpdaterError::StateError(
                "refusing non-transactional hot-swap without a recoverable fallback guest (provide previous healthy slot or embedded_wasm_fallback)".into(),
            ));
        }

        self.slots.verify_slot_integrity(pending)?;
        let next_wasm = fs::read(self.slots.slot_wasm_path(pending))?;

        // Prepare & verify `VerifiedSlotAssetSource` BEFORE committing or publishing the guest!
        let prepared_next_assets = match pending_meta.assets_manifest_sha256.as_deref() {
            Some(sha) => Some(Arc::new(VerifiedSlotAssetSource::from_slot_dir(
                self.slots.slot_dir(pending),
                Some(sha),
            )?)),
            None => None,
        };
        let previous_assets = previous_slot.and_then(|prev| {
            let sha = self
                .slots
                .state()
                .slot_meta(prev)
                .and_then(|m| m.assets_manifest_sha256.as_deref())?;
            VerifiedSlotAssetSource::from_slot_dir(self.slots.slot_dir(prev), Some(sha))
                .ok()
                .map(Arc::new)
        });

        let snapshot = hooks.snapshot_state()?;
        let snapshot_len = snapshot.len();

        let boot_token = if hooks.supports_transactional_prepare() {
            // Phase 1: Prepare & validate replacement while original guest & AssetSourceChain stay alive.
            if let Err(prepare_err) = hooks.prepare_replacement(&next_wasm, &snapshot) {
                let mut secondary_errs = Vec::new();
                if let Err(abort_err) = hooks.abort_replacement() {
                    secondary_errs.push(format!("abort_replacement failed: {abort_err}"));
                }
                if let Err(rb_err) = self.slots.rollback_transaction(
                    pending,
                    &expected_update_id,
                    expected_generation,
                ) {
                    secondary_errs.push(format!("slot rollback failed: {rb_err}"));
                }
                return Err(combine_swap_errors(prepare_err, &secondary_errs));
            }

            // Phase 2: Persist boot transition under `state.lock` BEFORE publishing live swap!
            let boot_token = match self.slots.record_hot_swap_boot_checked(
                pending,
                &expected_update_id,
                expected_generation,
            ) {
                Ok(tok) => tok,
                Err(state_err) => {
                    let mut secondary_errs = Vec::new();
                    if let Err(abort_err) = hooks.abort_replacement() {
                        secondary_errs.push(format!("abort_replacement failed: {abort_err}"));
                    }
                    return Err(combine_swap_errors(state_err, &secondary_errs));
                }
            };

            // Phase 3: Publish replacement guest; transaction-checked rollback on commit error.
            if let Err(commit_err) = hooks.commit_replacement() {
                let mut secondary_errs = Vec::new();
                if let Err(abort_err) = hooks.abort_replacement() {
                    secondary_errs.push(format!("abort_replacement failed: {abort_err}"));
                }
                if let Err(rb_err) = self.slots.rollback_transaction(
                    pending,
                    &expected_update_id,
                    boot_token.generation,
                ) {
                    secondary_errs.push(format!("slot rollback failed: {rb_err}"));
                }
                return Err(combine_swap_errors(commit_err, &secondary_errs));
            }

            apply_verified_asset_source(self.asset_chain, prepared_next_assets);
            boot_token
        } else {
            let boot_token = self.slots.record_hot_swap_boot_checked(
                pending,
                &expected_update_id,
                expected_generation,
            )?;
            let prev_bytes = previous_wasm
                .expect("verified non-transactional fallback guest exists before swap");
            let swap_outcome = hooks
                .load_wasm(&next_wasm)
                .and_then(|()| hooks.restore_state(&snapshot));

            if let Err(swap_err) = swap_outcome {
                let mut secondary_errs = Vec::new();
                if let Err(load_err) = hooks.load_wasm(&prev_bytes) {
                    secondary_errs.push(format!("restore previous wasm failed: {load_err}"));
                } else if let Err(restore_err) = hooks.restore_state(&snapshot) {
                    secondary_errs
                        .push(format!("restore previous state failed: {restore_err}"));
                }
                if let Err(rb_err) = self.slots.rollback_transaction(
                    pending,
                    &expected_update_id,
                    boot_token.generation,
                ) {
                    secondary_errs.push(format!("slot rollback failed: {rb_err}"));
                }
                apply_verified_asset_source(self.asset_chain, previous_assets);
                return Err(combine_swap_errors(swap_err, &secondary_errs));
            }

            apply_verified_asset_source(self.asset_chain, prepared_next_assets);
            boot_token
        };

        Ok(HotSwapResult {
            slot: pending,
            slot_info: self.slots.active_slot_info(),
            restored_state_bytes: snapshot_len,
            boot_token,
        })
    }
}

fn apply_verified_asset_source(
    chain: &AssetSourceChain,
    source: Option<Arc<VerifiedSlotAssetSource>>,
) {
    match source {
        Some(src) => {
            #[cfg(feature = "cabi")]
            crate::ota::boot_assets_c_api::set_active_committed_assets(Some((
                0,
                Arc::clone(&src),
            )));
            chain.register(src);
        }
        None => {
            #[cfg(feature = "cabi")]
            crate::ota::boot_assets_c_api::set_active_committed_assets(None);
            let _ = chain.unregister(OTA_ASSET_SOURCE_NAME);
        }
    }
}

fn combine_swap_errors(primary: UpdaterError, secondary: &[String]) -> UpdaterError {
    if secondary.is_empty() {
        return primary;
    }
    UpdaterError::StateError(format!(
        "hot-swap failed ({primary}); recovery errors: {}",
        secondary.join("; ")
    ))
}
