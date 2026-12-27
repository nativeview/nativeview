//! Atomic A/B OTA slot manager (`<root>/{state.json,state.json.bak,state.lock,slots/{a,b},staging,cwasm}`).
//!
//! Guarantees:
//! - Cross-process / cross-instance serialized mutations via `state.lock`.
//! - Power-loss atomic state persistence (`tmp + fsync + .bak + rename`) bounded to O(1) size
//!   (`assets_manifest_sha256` only — per-file digests live in `slots/{a,b}/assets.nvmanifest`).
//! - Authenticated `NVAM0001` (`nativeview_assets::AssetManifest`) verification and aggregate
//!   `MAX_OTA_ASSET_BYTES` cap enforcement at both stage time and boot-time integrity checks.
//! - Pre-mutation `MAX_STATE_FILE_BYTES` validation before touching slot directories.
//! - Monotonic [`BootToken`] generation binding and `boot_attempts >= 1` promotion guard.

use std::fs;
use std::path::{Path, PathBuf};

use crate::crypto::{normalize_hex_lower, verify_sha256_bytes};
use crate::error::UpdaterError;
use crate::ota::compliance::validate_ota_wasm;
use crate::ota::state::{
    StateFileLock, load_state_with_backup, persist_state_atomic, serialize_state_json_checked,
    write_file_synced,
};
use crate::ota::verify::{
    ASSETS_MANIFEST_FILENAME, ASSETS_SUBDIR, COMPLETE_SENTINEL, WASM_FILENAME, clear_dir_contents,
    ensure_layout, validate_and_prepare_assets, verify_slot_dir_integrity,
};
use crate::spec::ActiveSlotInfo;

pub use crate::ota::state::{BootToken, SlotId, SlotMetadata, SlotState};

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
    /// Generation-bound [`BootToken`] required by [`OtaSlotManager::mark_healthy_with_token`].
    pub boot_token: BootToken,
}

/// Atomic A/B slot manager operating under an updater state root directory.
pub struct OtaSlotManager {
    pub(super) root: PathBuf,
    pub(super) state: SlotState,
    invalidated_on_open: bool,
    preserve_disk_state: bool,
    pub(super) bound_boot_token: Option<BootToken>,
}

impl OtaSlotManager {
    /// Opens or initializes `<app_data_dir>/nv_updater/`.
    pub fn open(
        app_data_dir: impl AsRef<Path>,
        native_version: &str,
        native_build_fingerprint: &str,
    ) -> Result<Self, UpdaterError> {
        Self::open_root(
            app_data_dir.as_ref().join("nv_updater"),
            native_version,
            native_build_fingerprint,
        )
    }

    /// Opens or initializes an [`OtaSlotManager`] rooted directly at `root_dir`.
    pub fn open_root(
        root_dir: impl AsRef<Path>,
        native_version: &str,
        native_build_fingerprint: &str,
    ) -> Result<Self, UpdaterError> {
        Self::open_scoped(
            root_dir,
            "",
            "",
            native_version,
            0,
            None,
            native_build_fingerprint,
        )
    }

    /// Opens or initializes an [`OtaSlotManager`] scoped to `(app_id, channel)` with independent
    /// native release identity (`native_version`, `native_sequence`, `native_artifact_sha256`).
    #[allow(clippy::too_many_arguments)]
    pub fn open_scoped(
        root_dir: impl AsRef<Path>,
        app_id: &str,
        channel: &str,
        native_version: &str,
        native_sequence: u64,
        native_artifact_sha256: Option<String>,
        native_build_fingerprint: &str,
    ) -> Result<Self, UpdaterError> {
        Self::open_scoped_with_policy(
            root_dir,
            app_id,
            channel,
            native_version,
            native_sequence,
            native_artifact_sha256,
            native_build_fingerprint,
            true,
        )
    }

    /// Like [`Self::open_scoped`], controlling whether a native version/fingerprint mismatch is
    /// allowed to invalidate on-disk OTA slots.
    ///
    /// When `allow_native_invalidation == false` (e.g. while a newly swapped native release is in
    /// `SwapReconcileResult::AwaitingHealth`), mismatched previous-release OTA slots and
    /// `state.json` are left completely untouched on disk so they survive intact if the native
    /// update crashes and rolls back; the returned manager runs in-memory with empty slots
    /// (booting the embedded bundle).
    #[allow(clippy::too_many_arguments)]
    pub fn open_scoped_with_policy(
        root_dir: impl AsRef<Path>,
        app_id: &str,
        channel: &str,
        native_version: &str,
        native_sequence: u64,
        native_artifact_sha256: Option<String>,
        native_build_fingerprint: &str,
        allow_native_invalidation: bool,
    ) -> Result<Self, UpdaterError> {
        let root = root_dir.as_ref().to_path_buf();
        ensure_layout(&root)?;
        let _lock = StateFileLock::acquire(&root)?;
        let default_channel = if channel.is_empty() { "stable" } else { channel };

        let loaded = load_state_with_backup(&root)?;
        let (state, invalidated, preserve_disk_state) = match loaded {
            Some(mut existing)
                if existing.native_build_fingerprint == native_build_fingerprint
                    && existing.native_version == native_version
                    && (app_id.is_empty()
                        || existing.app_id.is_empty()
                        || existing.app_id == app_id)
                    && (channel.is_empty()
                        || existing.channel.is_empty()
                        || existing.channel == channel
                        || existing.app_id.is_empty()) =>
            {
                let mut changed = false;
                if existing.app_id.is_empty() && !app_id.is_empty() {
                    existing.app_id = app_id.to_owned();
                    changed = true;
                }
                if !channel.is_empty() && existing.channel != channel {
                    existing.channel = channel.to_owned();
                    changed = true;
                }
                if native_sequence > existing.native_sequence {
                    existing.native_sequence = native_sequence;
                    changed = true;
                }
                if native_artifact_sha256.is_some()
                    && existing.native_artifact_sha256 != native_artifact_sha256
                {
                    existing.native_artifact_sha256 = native_artifact_sha256;
                    changed = true;
                }
                if changed && allow_native_invalidation {
                    persist_state_atomic(&root, &existing)?;
                }
                (existing, false, false)
            }
            Some(_) if !allow_native_invalidation => {
                let fresh = SlotState::fresh(
                    app_id,
                    default_channel,
                    native_version,
                    native_sequence,
                    native_artifact_sha256,
                    native_build_fingerprint,
                );
                (fresh, false, true)
            }
            Some(_) => {
                clear_dir_contents(&root.join("slots/a"))?;
                clear_dir_contents(&root.join("slots/b"))?;
                clear_dir_contents(&root.join("staging"))?;
                clear_dir_contents(&root.join("cwasm"))?;
                let fresh = SlotState::fresh(
                    app_id,
                    default_channel,
                    native_version,
                    native_sequence,
                    native_artifact_sha256,
                    native_build_fingerprint,
                );
                persist_state_atomic(&root, &fresh)?;
                (fresh, true, false)
            }
            None => {
                let fresh = SlotState::fresh(
                    app_id,
                    default_channel,
                    native_version,
                    native_sequence,
                    native_artifact_sha256,
                    native_build_fingerprint,
                );
                if allow_native_invalidation {
                    persist_state_atomic(&root, &fresh)?;
                }
                (fresh, false, !allow_native_invalidation)
            }
        };

        Ok(Self {
            root,
            state,
            invalidated_on_open: invalidated,
            preserve_disk_state,
            bound_boot_token: None,
        })
    }

    /// Returns the in-memory [`BootToken`] bound to this manager by the most recent boot or
    /// hot-swap resolution, if any.
    #[must_use]
    pub fn bound_boot_token(&self) -> Option<&BootToken> {
        self.bound_boot_token.as_ref()
    }

    /// Returns `true` if stale OTA slots were invalidated due to a native build upgrade on `open`.
    #[must_use]
    pub const fn invalidated_on_open(&self) -> bool {
        self.invalidated_on_open
    }

    /// Returns the updater state root directory.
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

    /// Returns the path to `assets.nvmanifest` inside `slot`.
    #[must_use]
    pub fn slot_assets_manifest_path(&self, slot: SlotId) -> PathBuf {
        self.slot_dir(slot).join(ASSETS_MANIFEST_FILENAME)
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

    /// Updates persisted independent native release identity without altering OTA slots/sequence.
    pub fn record_native_identity(
        &mut self,
        native_version: &str,
        native_sequence: u64,
        native_artifact_sha256: Option<String>,
    ) -> Result<(), UpdaterError> {
        if self.preserve_disk_state {
            self.state.native_version = native_version.to_owned();
            self.state.native_sequence = native_sequence;
            self.state.native_artifact_sha256 = native_artifact_sha256;
            return Ok(());
        }
        let _lock = StateFileLock::acquire(&self.root)?;
        self.reload_locked()?;
        self.state.native_version = native_version.to_owned();
        self.state.native_sequence = native_sequence;
        self.state.native_artifact_sha256 = native_artifact_sha256;
        self.state.generation = self.state.generation.saturating_add(1);
        persist_state_atomic(&self.root, &self.state)?;
        Ok(())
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
    pub fn stage_and_activate(
        &mut self,
        update_id: &str,
        version: &str,
        sequence: u64,
        wasm_bytes: &[u8],
        expected_wasm_sha256: &str,
        assets: &[(&str, &[u8])],
    ) -> Result<SlotId, UpdaterError> {
        self.stage_and_activate_with_assets_manifest(
            update_id,
            version,
            sequence,
            wasm_bytes,
            expected_wasm_sha256,
            None,
            None,
            assets,
        )
    }

    /// Helper extracting an inline `("assets.nvmanifest", bytes)` entry and delegating to
    /// [`Self::stage_and_activate_with_assets_manifest`].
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
        let mut manifest_bytes: Option<&[u8]> = None;
        let mut content_assets: Vec<(&str, &[u8])> = Vec::with_capacity(assets.len());
        for &(rel, bytes) in assets {
            if rel == ASSETS_MANIFEST_FILENAME {
                if manifest_bytes.is_some() {
                    return Err(UpdaterError::InvalidArg(
                        "duplicate `assets.nvmanifest` entry".into(),
                    ));
                }
                manifest_bytes = Some(bytes);
            } else {
                content_assets.push((rel, bytes));
            }
        }
        if expected_assets_sha256.is_some() && manifest_bytes.is_none() {
            return Err(UpdaterError::InvalidArg(
                "expected_assets_sha256 requires an authenticated NVAM0001 `assets.nvmanifest`"
                    .into(),
            ));
        }
        self.stage_and_activate_with_assets_manifest(
            update_id,
            version,
            sequence,
            wasm_bytes,
            expected_wasm_sha256,
            manifest_bytes,
            expected_assets_sha256,
            &content_assets,
        )
    }

    /// Validates, stages, fsyncs, and activates a signed OTA bundle in the inactive A/B slot with
    /// authenticated `NVAM0001` (`AssetManifest`) verification, `MAX_OTA_ASSET_BYTES` aggregate
    /// size cap enforcement, O(1) `state.json` persistence, and pre-mutation state size checks.
    #[allow(clippy::too_many_arguments)]
    pub fn stage_and_activate_with_assets_manifest(
        &mut self,
        update_id: &str,
        version: &str,
        sequence: u64,
        wasm_bytes: &[u8],
        expected_wasm_sha256: &str,
        assets_manifest_bytes: Option<&[u8]>,
        expected_assets_manifest_sha256: Option<&str>,
        assets: &[(&str, &[u8])],
    ) -> Result<SlotId, UpdaterError> {
        if self.preserve_disk_state {
            return Err(UpdaterError::StateError(
                "cannot stage OTA bundle while native update awaits health confirmation".into(),
            ));
        }
        let _lock = StateFileLock::acquire(&self.root)?;
        self.reload_locked()?;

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

        let (encoded_manifest, manifest_sha256) = validate_and_prepare_assets(
            assets_manifest_bytes,
            expected_assets_manifest_sha256,
            assets,
        )?;

        let target = self.next_inactive_slot();
        let meta = SlotMetadata {
            update_id: update_id.to_owned(),
            version: version.to_owned(),
            sequence,
            wasm_sha256: normalize_hex_lower(expected_wasm_sha256),
            assets_manifest_sha256: manifest_sha256,
        };

        let mut next_state = self.state.clone();
        next_state.set_slot_meta(target, Some(meta));
        next_state.pending_slot = Some(target);
        next_state.boot_attempts = 0;
        next_state.generation = next_state.generation.saturating_add(1);
        next_state.sync_ota_version();
        let _ = serialize_state_json_checked(&next_state)?;

        let stage_dir = self
            .root
            .join("staging")
            .join(format!("slot_{}_{}", target.as_str(), sequence));
        if stage_dir.exists() {
            fs::remove_dir_all(&stage_dir)?;
        }
        fs::create_dir_all(stage_dir.join(ASSETS_SUBDIR))?;

        write_file_synced(&stage_dir.join(WASM_FILENAME), wasm_bytes)?;
        if let Some(ref manifest_raw) = encoded_manifest {
            write_file_synced(&stage_dir.join(ASSETS_MANIFEST_FILENAME), manifest_raw)?;
        }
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

        persist_state_atomic(&self.root, &next_state)?;
        self.state = next_state;

        Ok(target)
    }

    /// Verifies `.complete`, `app.wasm` SHA-256 + compliance, and authenticated `assets.nvmanifest`.
    pub fn verify_slot_integrity(&self, slot: SlotId) -> Result<(), UpdaterError> {
        verify_slot_dir_integrity(slot, &self.slot_dir(slot), self.state.slot_meta(slot))
    }

    pub(super) fn reload_locked(&mut self) -> Result<(), UpdaterError> {
        if self.preserve_disk_state {
            return Ok(());
        }
        if let Some(fresh) = load_state_with_backup(&self.root)? {
            self.state = fresh;
        }
        Ok(())
    }
}
