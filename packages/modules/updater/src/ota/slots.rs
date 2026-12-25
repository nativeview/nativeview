//! Atomic A/B OTA slot manager (`<app_data>/nv_updater/{state.json,state.json.bak,slots/{a,b},staging,cwasm}`).
//!
//! Guarantees power-loss atomic state persistence (`tmp + fsync + .bak + rename`), `.complete`
//! slot sentinels, native-build-fingerprint invalidation on native app upgrades, pre-launch
//! `boot_attempts` increment, automatic crash rollback after `MAX_BOOT_ATTEMPTS` or corruption,
//! and a bounded 16-entry `blacklisted_releases` ring.

use std::fs;
use std::path::{Path, PathBuf};

use crate::crypto::{sha256_hex_bytes, verify_sha256_bytes};
use crate::error::UpdaterError;
use crate::ota::compliance::{validate_ota_asset, validate_ota_rel_path, validate_ota_wasm};
use crate::ota::state::{
    load_state_with_backup, persist_state_atomic, write_file_synced,
};
use crate::policy::MAX_BOOT_ATTEMPTS;
use crate::spec::ActiveSlotInfo;

pub use crate::ota::state::{SlotId, SlotMetadata, SlotState};

const COMPLETE_SENTINEL: &str = ".complete";
const WASM_FILENAME: &str = "app.wasm";
const ASSETS_SUBDIR: &str = "assets";

/// Slot selected at host boot time by [`OtaSlotManager::resolve_boot_slot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBootSlot {
    /// Selected OTA slot (`None` => boot the embedded native-shipped bundle).
    pub slot: Option<SlotId>,
    /// Path to `app.wasm` inside the selected OTA slot, when `slot.is_some()`.
    pub wasm_path: Option<PathBuf>,
    /// Path to `assets/` inside the selected OTA slot, when present.
    pub assets_dir: Option<PathBuf>,
    /// Metadata for the selected OTA slot, when `slot.is_some()`.
    pub metadata: Option<SlotMetadata>,
    /// Whether this boot resolution automatically rolled back a failed/corrupt pending slot.
    pub rolled_back_reason: Option<String>,
    /// Active slot info after boot resolution.
    pub slot_info: ActiveSlotInfo,
}

/// Atomic A/B slot manager operating under `<app_data>/nv_updater/`.
pub struct OtaSlotManager {
    root: PathBuf,
    state: SlotState,
    invalidated_on_open: bool,
}

impl OtaSlotManager {
    /// Opens or initializes `<app_data_dir>/nv_updater/`.
    ///
    /// Recovers automatically from `state.json.bak` if `state.json` is missing or corrupted, and
    /// invalidates stale OTA slots whenever `native_build_fingerprint` or `native_version` changes
    /// (native app upgrade).
    pub fn open(
        app_data_dir: impl AsRef<Path>,
        native_version: &str,
        native_build_fingerprint: &str,
    ) -> Result<Self, UpdaterError> {
        let root = app_data_dir.as_ref().join("nv_updater");
        ensure_layout(&root)?;

        let loaded = load_state_with_backup(&root)?;
        let (state, invalidated) = match loaded {
            Some(existing)
                if existing.native_build_fingerprint == native_build_fingerprint
                    && existing.native_version == native_version =>
            {
                (existing, false)
            }
            Some(_) => {
                clear_dir_contents(&root.join("slots/a"))?;
                clear_dir_contents(&root.join("slots/b"))?;
                clear_dir_contents(&root.join("staging"))?;
                clear_dir_contents(&root.join("cwasm"))?;
                let fresh = SlotState::fresh(native_version, native_build_fingerprint);
                persist_state_atomic(&root, &fresh)?;
                (fresh, true)
            }
            None => {
                let fresh = SlotState::fresh(native_version, native_build_fingerprint);
                persist_state_atomic(&root, &fresh)?;
                (fresh, false)
            }
        };

        Ok(Self {
            root,
            state,
            invalidated_on_open: invalidated,
        })
    }

    /// Returns `true` if stale OTA slots were invalidated due to a native build upgrade on `open`.
    #[must_use]
    pub const fn invalidated_on_open(&self) -> bool {
        self.invalidated_on_open
    }

    /// Returns the `<app_data>/nv_updater` root directory.
    #[must_use]
    pub fn root_dir(&self) -> &Path {
        &self.root
    }

    /// Returns the directory for `slot` (`slots/a` or `slots/b`).
    #[must_use]
    pub fn slot_dir(&self, slot: SlotId) -> PathBuf {
        self.root.join("slots").join(slot.as_str())
    }

    /// Returns the path to `app.wasm` inside `slot`.
    #[must_use]
    pub fn slot_wasm_path(&self, slot: SlotId) -> PathBuf {
        self.slot_dir(slot).join(WASM_FILENAME)
    }

    /// Returns the path to `assets/` inside `slot`.
    #[must_use]
    pub fn slot_assets_dir(&self, slot: SlotId) -> PathBuf {
        self.slot_dir(slot).join(ASSETS_SUBDIR)
    }

    /// Borrows the current persisted [`SlotState`].
    #[must_use]
    pub fn state(&self) -> &SlotState {
        &self.state
    }

    /// Returns the current [`ActiveSlotInfo`] snapshot.
    #[must_use]
    pub fn active_slot_info(&self) -> ActiveSlotInfo {
        self.state.active_slot_info()
    }

    /// Returns the target inactive slot that will receive the next staged OTA release.
    #[must_use]
    pub fn next_inactive_slot(&self) -> SlotId {
        match self.state.active_slot {
            Some(active) => active.other(),
            None => SlotId::A,
        }
    }

    /// Validates, stages, fsyncs, and activates a signed OTA bundle in the inactive A/B slot.
    ///
    /// Leaves `active_slot` untouched and sets `pending_slot = Some(target)` with
    /// `boot_attempts = 0` so the next launch (or hot-swap) verifies health before promotion.
    pub fn stage_and_activate(
        &mut self,
        update_id: &str,
        version: &str,
        sequence: u64,
        wasm_bytes: &[u8],
        expected_wasm_sha256: &str,
        assets: &[(&str, &[u8])],
    ) -> Result<SlotId, UpdaterError> {
        self.stage_and_activate_with_assets_digest(
            update_id,
            version,
            sequence,
            wasm_bytes,
            expected_wasm_sha256,
            assets,
            None,
        )
    }

    /// Like [`Self::stage_and_activate`], additionally enforcing `expected_assets_sha256` against
    /// the staged asset manifest (`assets.nvmanifest` when present, or the single staged asset
    /// file) and persisting per-file asset digests for boot-time integrity checks.
    #[allow(clippy::too_many_arguments)]
    pub fn stage_and_activate_with_assets_digest(
        &mut self,
        update_id: &str,
        version: &str,
        sequence: u64,
        wasm_bytes: &[u8],
        expected_wasm_sha256: &str,
        assets: &[(&str, &[u8])],
        expected_assets_sha256: Option<&str>,
    ) -> Result<SlotId, UpdaterError> {
        if self.state.is_blacklisted(update_id) {
            return Err(UpdaterError::Blacklisted(update_id.to_owned()));
        }
        let current_seq = self
            .state
            .active_slot
            .and_then(|s| self.state.slot_meta(s))
            .map_or(0, |m| m.sequence);
        if sequence < current_seq {
            return Err(UpdaterError::DowngradeRejected {
                candidate: format!("{version} (seq {sequence})"),
                current: format!("seq {current_seq}"),
            });
        }

        validate_ota_wasm(wasm_bytes)?;
        verify_sha256_bytes(wasm_bytes, expected_wasm_sha256)?;
        let mut asset_digests = Vec::with_capacity(assets.len());
        for &(rel_path, content) in assets {
            validate_ota_asset(rel_path, content)?;
            asset_digests.push((rel_path.to_owned(), sha256_hex_bytes(content)));
        }
        asset_digests.sort_by(|a, b| a.0.cmp(&b.0));

        let normalized_assets_sha = match expected_assets_sha256 {
            Some(expected) => {
                let manifest_entry = assets
                    .iter()
                    .find(|&&(p, _)| p == "assets.nvmanifest")
                    .or_else(|| (assets.len() == 1).then(|| &assets[0]))
                    .ok_or_else(|| {
                        UpdaterError::InvalidArg(
                            "expected_assets_sha256 requires `assets.nvmanifest` or a single asset payload"
                                .into(),
                        )
                    })?;
                verify_sha256_bytes(manifest_entry.1, expected)?;
                Some(expected.trim().to_ascii_lowercase())
            }
            None => None,
        };

        let target = self.next_inactive_slot();
        let stage_dir = self
            .root
            .join("staging")
            .join(format!("slot_{}_{}", target.as_str(), sequence));
        if stage_dir.exists() {
            fs::remove_dir_all(&stage_dir)?;
        }
        fs::create_dir_all(stage_dir.join(ASSETS_SUBDIR))?;

        write_file_synced(&stage_dir.join(WASM_FILENAME), wasm_bytes)?;
        for &(rel_path, content) in assets {
            let dest = stage_dir.join(ASSETS_SUBDIR).join(rel_path);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            write_file_synced(&dest, content)?;
        }
        write_file_synced(&stage_dir.join(COMPLETE_SENTINEL), b"ok\n")?;

        let dest_slot_dir = self.slot_dir(target);
        if dest_slot_dir.exists() {
            fs::remove_dir_all(&dest_slot_dir)?;
        }
        fs::rename(&stage_dir, &dest_slot_dir)?;

        let meta = SlotMetadata {
            update_id: update_id.to_owned(),
            version: version.to_owned(),
            sequence,
            wasm_sha256: expected_wasm_sha256.trim().to_ascii_lowercase(),
            assets_sha256: normalized_assets_sha,
            asset_digests,
        };
        self.state.set_slot_meta(target, Some(meta));
        self.state.pending_slot = Some(target);
        self.state.boot_attempts = 0;
        persist_state_atomic(&self.root, &self.state)?;

        Ok(target)
    }

    /// Read-only dry-run of [`Self::resolve_boot_slot`] that determines the paths and rollback
    /// status without mutating `boot_attempts` or persisting `state.json`.
    #[must_use]
    pub fn preview_boot_slot(&self) -> (Option<SlotId>, Option<PathBuf>, Option<PathBuf>, bool) {
        let mut will_roll_back = false;
        if let Some(pending) = self.state.pending_slot {
            if self.state.boot_attempts >= MAX_BOOT_ATTEMPTS
                || self.verify_slot_integrity(pending).is_err()
            {
                will_roll_back = true;
            } else {
                let assets_dir = self.slot_assets_dir(pending);
                return (
                    Some(pending),
                    Some(self.slot_wasm_path(pending)),
                    assets_dir.exists().then_some(assets_dir),
                    false,
                );
            }
        }
        if let Some(active) = self.state.active_slot {
            if self.verify_slot_integrity(active).is_ok() {
                let assets_dir = self.slot_assets_dir(active);
                return (
                    Some(active),
                    Some(self.slot_wasm_path(active)),
                    assets_dir.exists().then_some(assets_dir),
                    will_roll_back,
                );
            }
            will_roll_back = true;
        }
        (None, None, None, will_roll_back)
    }

    /// Resolves which slot the host should boot, incrementing `boot_attempts` *before* returning
    /// a `pending_slot` and automatically rolling back + blacklisting if `boot_attempts >=
    /// MAX_BOOT_ATTEMPTS` or if the slot fails sentinel/SHA-256 integrity checks.
    pub fn resolve_boot_slot(&mut self) -> Result<ResolvedBootSlot, UpdaterError> {
        let mut rolled_back_reason = None;

        if let Some(pending) = self.state.pending_slot {
            let pending_id = self
                .state
                .slot_meta(pending)
                .map(|m| m.update_id.clone())
                .unwrap_or_default();

            if self.state.boot_attempts >= MAX_BOOT_ATTEMPTS {
                rolled_back_reason = Some(format!(
                    "pending slot `{}` exceeded MAX_BOOT_ATTEMPTS ({})",
                    pending.as_str(),
                    MAX_BOOT_ATTEMPTS
                ));
                self.state.record_blacklist(&pending_id);
                self.state.pending_slot = None;
                self.state.boot_attempts = 0;
                persist_state_atomic(&self.root, &self.state)?;
            } else if let Err(err) = self.verify_slot_integrity(pending) {
                rolled_back_reason = Some(format!(
                    "pending slot `{}` failed integrity check: {err}",
                    pending.as_str()
                ));
                self.state.record_blacklist(&pending_id);
                self.state.pending_slot = None;
                self.state.boot_attempts = 0;
                persist_state_atomic(&self.root, &self.state)?;
            } else {
                // Critical crash-rollback invariant: increment and fsync BEFORE guest launch.
                self.state.boot_attempts = self.state.boot_attempts.saturating_add(1);
                persist_state_atomic(&self.root, &self.state)?;
                let meta = self.state.slot_meta(pending).cloned();
                let assets_dir = self.slot_assets_dir(pending);
                return Ok(ResolvedBootSlot {
                    slot: Some(pending),
                    wasm_path: Some(self.slot_wasm_path(pending)),
                    assets_dir: assets_dir.exists().then_some(assets_dir),
                    metadata: meta,
                    rolled_back_reason: None,
                    slot_info: self.state.active_slot_info(),
                });
            }
        }

        if let Some(active) = self.state.active_slot {
            if self.verify_slot_integrity(active).is_ok() {
                let meta = self.state.slot_meta(active).cloned();
                let assets_dir = self.slot_assets_dir(active);
                return Ok(ResolvedBootSlot {
                    slot: Some(active),
                    wasm_path: Some(self.slot_wasm_path(active)),
                    assets_dir: assets_dir.exists().then_some(assets_dir),
                    metadata: meta,
                    rolled_back_reason,
                    slot_info: self.state.active_slot_info(),
                });
            }
            // Active slot itself became corrupted on disk: fall back cleanly to embedded bundle.
            let active_id = self
                .state
                .slot_meta(active)
                .map(|m| m.update_id.clone())
                .unwrap_or_default();
            self.state.record_blacklist(&active_id);
            self.state.active_slot = None;
            persist_state_atomic(&self.root, &self.state)?;
            rolled_back_reason = Some(format!(
                "active slot `{}` corrupted; reverted to embedded bundle",
                active.as_str()
            ));
        }

        Ok(ResolvedBootSlot {
            slot: None,
            wasm_path: None,
            assets_dir: None,
            metadata: None,
            rolled_back_reason,
            slot_info: self.state.active_slot_info(),
        })
    }

    /// Promotes any pending slot to `active_slot` and resets `boot_attempts` to `0`.
    pub fn mark_healthy(&mut self) -> Result<ActiveSlotInfo, UpdaterError> {
        if let Some(pending) = self.state.pending_slot.take() {
            self.verify_slot_integrity(pending)?;
            self.state.active_slot = Some(pending);
        }
        self.state.boot_attempts = 0;
        persist_state_atomic(&self.root, &self.state)?;
        Ok(self.state.active_slot_info())
    }

    /// Explicitly rolls back the pending slot (or active slot if no pending slot exists),
    /// blacklisting the rolled-back release so it is not immediately re-downloaded.
    pub fn rollback(&mut self, _reason: Option<&str>) -> Result<ActiveSlotInfo, UpdaterError> {
        if let Some(pending) = self.state.pending_slot.take() {
            if let Some(meta) = self.state.slot_meta(pending) {
                let id = meta.update_id.clone();
                self.state.record_blacklist(&id);
            }
            self.state.boot_attempts = 0;
            persist_state_atomic(&self.root, &self.state)?;
            return Ok(self.state.active_slot_info());
        }

        if let Some(active) = self.state.active_slot {
            if let Some(meta) = self.state.slot_meta(active) {
                let id = meta.update_id.clone();
                self.state.record_blacklist(&id);
            }
            let fallback = active.other();
            let fallback_allowed = self
                .state
                .slot_meta(fallback)
                .is_some_and(|m| !self.state.is_blacklisted(&m.update_id));
            if fallback_allowed && self.verify_slot_integrity(fallback).is_ok() {
                self.state.active_slot = Some(fallback);
            } else {
                self.state.active_slot = None;
            }
            self.state.boot_attempts = 0;
            persist_state_atomic(&self.root, &self.state)?;
        }

        Ok(self.state.active_slot_info())
    }

    /// Checks that `slot` has `.complete`, readable `app.wasm`, and matching SHA-256 digest.
    pub fn verify_slot_integrity(&self, slot: SlotId) -> Result<(), UpdaterError> {
        let dir = self.slot_dir(slot);
        if !dir.join(COMPLETE_SENTINEL).is_file() {
            return Err(UpdaterError::StateError(format!(
                "slot `{}` missing .complete sentinel",
                slot.as_str()
            )));
        }
        let meta = self.state.slot_meta(slot).ok_or_else(|| {
            UpdaterError::StateError(format!("slot `{}` missing metadata", slot.as_str()))
        })?;
        let wasm_bytes = fs::read(dir.join(WASM_FILENAME))?;
        validate_ota_wasm(&wasm_bytes)?;
        verify_sha256_bytes(&wasm_bytes, &meta.wasm_sha256)?;

        let assets_root = dir.join(ASSETS_SUBDIR);
        for (rel_path, expected_sha) in &meta.asset_digests {
            validate_ota_rel_path(rel_path)?;
            let bytes = fs::read(assets_root.join(rel_path))?;
            validate_ota_asset(rel_path, &bytes)?;
            verify_sha256_bytes(&bytes, expected_sha)?;
        }
        if let Some(ref expected_manifest_sha) = meta.assets_sha256 {
            let manifest_rel = meta
                .asset_digests
                .iter()
                .find(|(p, _)| p == "assets.nvmanifest")
                .or_else(|| (meta.asset_digests.len() == 1).then(|| &meta.asset_digests[0]))
                .map(|(p, _)| p.as_str())
                .ok_or_else(|| {
                    UpdaterError::StateError(format!(
                        "slot `{}` missing asset manifest matching assets_sha256",
                        slot.as_str()
                    ))
                })?;
            let bytes = fs::read(assets_root.join(manifest_rel))?;
            verify_sha256_bytes(&bytes, expected_manifest_sha)?;
        }
        Ok(())
    }
}

fn ensure_layout(root: &Path) -> Result<(), UpdaterError> {
    for sub in ["slots/a", "slots/b", "staging", "cwasm"] {
        fs::create_dir_all(root.join(sub))?;
    }
    Ok(())
}

fn clear_dir_contents(dir: &Path) -> Result<(), UpdaterError> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            fs::remove_dir_all(path)?;
        } else {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}
