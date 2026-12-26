//! Boot slot resolution, process-bound [`BootToken`] health confirmation, and rollback
//! operations for [`OtaSlotManager`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::error::UpdaterError;
use crate::ota::slots::{OtaSlotManager, ResolvedBootSlot};
use crate::ota::state::{BootToken, SlotId, StateFileLock, persist_state_atomic};
use crate::policy::MAX_BOOT_ATTEMPTS;
use crate::spec::ActiveSlotInfo;

/// Process-global boot binding recorded when a slot is resolved for launch or hot-swap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessBootBinding {
    /// Canonical updater root directory (`.../nv_updater`).
    pub root: PathBuf,
    /// Application identifier recorded for this boot scope.
    pub app_id: String,
    /// Release channel recorded for this boot scope.
    pub channel: String,
    /// Native host semantic version recorded for this boot scope.
    pub native_version: String,
    /// Native host build fingerprint recorded for this boot scope.
    pub native_fingerprint: String,
    /// Authenticated SHA-256 hex digest of the booted slot's `app.wasm`, if an OTA slot booted.
    pub wasm_sha256: Option<String>,
    /// Authenticated SHA-256 hex digest of the booted slot's `assets.nvmanifest`, if present.
    pub assets_manifest_sha256: Option<String>,
    /// Exact generation-bound [`BootToken`] minted for this process boot.
    pub token: BootToken,
}

/// Complete read-only preview of the next boot resolution used for C-ABI buffer preflight checks
/// before mutating `boot_attempts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewBootSlot {
    /// Slot that would be selected (`None` for embedded).
    pub slot: Option<SlotId>,
    /// Path to `app.wasm`, if an OTA slot would be selected.
    pub wasm_path: Option<PathBuf>,
    /// Path to `assets/`, if present in the selected OTA slot.
    pub assets_dir: Option<PathBuf>,
    /// Update identifier of the selected slot (empty for embedded).
    pub update_id: String,
    /// Release tag (`"<slot>:<update_id>:<sequence>"`) for `Frame0Cache` invalidation.
    pub release_tag: String,
    /// Whether resolving this boot will trigger an automatic crash/integrity rollback.
    pub will_roll_back: bool,
}

#[derive(Default)]
struct ActiveBootRegistry {
    by_root: HashMap<PathBuf, ProcessBootBinding>,
    latest: Option<ProcessBootBinding>,
}

fn active_boot_registry() -> &'static Mutex<ActiveBootRegistry> {
    static REG: OnceLock<Mutex<ActiveBootRegistry>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(ActiveBootRegistry::default()))
}

fn normalize_root_key(root: &Path) -> PathBuf {
    std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf())
}

/// Records the active process-global [`ProcessBootBinding`] for `binding.root`.
pub fn bind_process_boot_token(binding: ProcessBootBinding) {
    let key = normalize_root_key(&binding.root);
    let mut reg = active_boot_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    reg.latest = Some(binding.clone());
    reg.by_root.insert(key, binding);
}

/// Returns the most recently bound process-global [`BootToken`], if any.
#[must_use]
pub fn active_process_boot_token() -> Option<BootToken> {
    active_boot_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .latest
        .as_ref()
        .map(|b| b.token.clone())
}

/// Returns the most recently bound [`ProcessBootBinding`], if any.
#[must_use]
pub fn latest_process_boot_binding() -> Option<ProcessBootBinding> {
    active_boot_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .latest
        .clone()
}

/// Returns the process-global [`BootToken`] bound for `root`, if this process resolved `root`.
#[must_use]
pub fn active_process_boot_token_for_root(root: &Path) -> Option<BootToken> {
    let key = normalize_root_key(root);
    active_boot_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .by_root
        .get(&key)
        .map(|b| b.token.clone())
}

/// Clears all process-global [`BootToken`] bindings (intended for isolated test harnesses).
pub fn clear_process_boot_tokens() {
    let mut reg = active_boot_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    reg.by_root.clear();
    reg.latest = None;
}

impl OtaSlotManager {
    /// Read-only dry-run of [`Self::resolve_boot_slot`] without mutating `boot_attempts`.
    #[must_use]
    pub fn preview_boot_slot(&self) -> (Option<SlotId>, Option<PathBuf>, Option<PathBuf>, bool) {
        let p = self.preview_boot_slot_full();
        (p.slot, p.wasm_path, p.assets_dir, p.will_roll_back)
    }

    /// Complete read-only dry-run of [`Self::resolve_boot_slot`] returning all output fields
    /// required to preflight C-ABI output buffers before mutating `boot_attempts`.
    #[must_use]
    pub fn preview_boot_slot_full(&self) -> PreviewBootSlot {
        let mut will_roll_back = false;
        if let Some(pending) = self.state.pending_slot {
            if self.state.boot_attempts >= MAX_BOOT_ATTEMPTS
                || self.verify_slot_integrity(pending).is_err()
            {
                will_roll_back = true;
            } else {
                let assets_dir = self.slot_assets_dir(pending);
                let (update_id, release_tag) = self
                    .state
                    .slot_meta(pending)
                    .map(|m| {
                        (
                            m.update_id.clone(),
                            format!("{}:{}:{}", pending.as_str(), m.update_id, m.sequence),
                        )
                    })
                    .unwrap_or_default();
                return PreviewBootSlot {
                    slot: Some(pending),
                    wasm_path: Some(self.slot_wasm_path(pending)),
                    assets_dir: assets_dir.exists().then_some(assets_dir),
                    update_id,
                    release_tag,
                    will_roll_back: false,
                };
            }
        }
        if let Some(active) = self.state.active_slot {
            if self.verify_slot_integrity(active).is_ok() {
                let assets_dir = self.slot_assets_dir(active);
                let (update_id, release_tag) = self
                    .state
                    .slot_meta(active)
                    .map(|m| {
                        (
                            m.update_id.clone(),
                            format!("{}:{}:{}", active.as_str(), m.update_id, m.sequence),
                        )
                    })
                    .unwrap_or_default();
                return PreviewBootSlot {
                    slot: Some(active),
                    wasm_path: Some(self.slot_wasm_path(active)),
                    assets_dir: assets_dir.exists().then_some(assets_dir),
                    update_id,
                    release_tag,
                    will_roll_back,
                };
            }
            will_roll_back = true;
        }
        PreviewBootSlot {
            slot: None,
            wasm_path: None,
            assets_dir: None,
            update_id: String::new(),
            release_tag: String::new(),
            will_roll_back,
        }
    }

    /// Resolves the boot slot AND binds its exact [`BootToken`] into the process-global
    /// `ACTIVE_BOOT_TOKEN` registry so `OtaSlotApplier::confirm_healthy` and
    /// `nv_updater_boot_mark_healthy` can prove this process actually booted the slot.
    pub fn resolve_boot_and_bind_process(&mut self) -> Result<ResolvedBootSlot, UpdaterError> {
        let resolved = self.resolve_boot_slot()?;
        self.bind_token_to_process(
            &resolved.boot_token,
            resolved.metadata.as_ref().map(|m| m.wasm_sha256.clone()),
            resolved
                .metadata
                .as_ref()
                .and_then(|m| m.assets_manifest_sha256.clone()),
        );
        Ok(resolved)
    }

    /// Atomically performs slot preview, caller output-buffer preflight, slot selection,
    /// `boot_attempts` mutation, and process boot-token binding inside ONE `StateFileLock`
    /// transaction — eliminating any TOCTOU window between buffer preflight and boot mutation.
    ///
    /// Returns `Ok(None)` without mutating `boot_attempts` or `state.json` when `preflight`
    /// returns `false`.
    pub fn resolve_boot_slot_with_preflight<F>(
        &mut self,
        mut preflight: F,
    ) -> Result<Option<ResolvedBootSlot>, UpdaterError>
    where
        F: FnMut(&PreviewBootSlot) -> bool,
    {
        let _lock = StateFileLock::acquire(&self.root)?;
        self.reload_locked()?;
        let preview = self.preview_boot_slot_full();
        if !preflight(&preview) {
            return Ok(None);
        }
        let resolved = self.resolve_boot_slot_locked()?;
        self.bind_token_to_process(
            &resolved.boot_token,
            resolved.metadata.as_ref().map(|m| m.wasm_sha256.clone()),
            resolved
                .metadata
                .as_ref()
                .and_then(|m| m.assets_manifest_sha256.clone()),
        );
        Ok(Some(resolved))
    }

    pub(crate) fn bind_token_to_process(
        &self,
        token: &BootToken,
        wasm_sha256: Option<String>,
        assets_manifest_sha256: Option<String>,
    ) {
        bind_process_boot_token(ProcessBootBinding {
            root: self.root.clone(),
            app_id: self.state.app_id.clone(),
            channel: self.state.channel.clone(),
            native_version: self.state.native_version.clone(),
            native_fingerprint: self.state.native_build_fingerprint.clone(),
            wasm_sha256,
            assets_manifest_sha256,
            token: token.clone(),
        });
    }

    /// Resolves which slot the host should boot under `state.lock`, incrementing `boot_attempts`
    /// *before* returning a `pending_slot` and returning a generation-bound [`BootToken`].
    pub fn resolve_boot_slot(&mut self) -> Result<ResolvedBootSlot, UpdaterError> {
        let _lock = StateFileLock::acquire(&self.root)?;
        self.reload_locked()?;
        self.resolve_boot_slot_locked()
    }

    fn resolve_boot_slot_locked(&mut self) -> Result<ResolvedBootSlot, UpdaterError> {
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
                self.state.generation = self.state.generation.saturating_add(1);
                self.state.sync_ota_version();
                persist_state_atomic(&self.root, &self.state)?;
            } else if let Err(err) = self.verify_slot_integrity(pending) {
                rolled_back_reason = Some(format!(
                    "pending slot `{}` failed integrity check: {err}",
                    pending.as_str()
                ));
                self.state.record_blacklist(&pending_id);
                self.state.pending_slot = None;
                self.state.boot_attempts = 0;
                self.state.generation = self.state.generation.saturating_add(1);
                self.state.sync_ota_version();
                persist_state_atomic(&self.root, &self.state)?;
            } else {
                self.state.boot_attempts = self.state.boot_attempts.saturating_add(1);
                self.state.generation = self.state.generation.saturating_add(1);
                self.state.sync_ota_version();
                persist_state_atomic(&self.root, &self.state)?;
                let meta = self.state.slot_meta(pending).cloned();
                let assets_dir = self.slot_assets_dir(pending);
                let boot_token = BootToken {
                    slot: Some(pending),
                    update_id: pending_id,
                    generation: self.state.generation,
                };
                self.bound_boot_token = Some(boot_token.clone());
                return Ok(ResolvedBootSlot {
                    slot: Some(pending),
                    wasm_path: Some(self.slot_wasm_path(pending)),
                    assets_dir: assets_dir.exists().then_some(assets_dir),
                    metadata: meta,
                    rolled_back_reason: None,
                    slot_info: self.state.active_slot_info(),
                    boot_token,
                });
            }
        }

        if let Some(active) = self.state.active_slot {
            if self.verify_slot_integrity(active).is_ok() {
                let meta = self.state.slot_meta(active).cloned();
                let update_id = meta
                    .as_ref()
                    .map(|m| m.update_id.clone())
                    .unwrap_or_default();
                let assets_dir = self.slot_assets_dir(active);
                let boot_token = BootToken {
                    slot: Some(active),
                    update_id,
                    generation: self.state.generation,
                };
                self.bound_boot_token = Some(boot_token.clone());
                return Ok(ResolvedBootSlot {
                    slot: Some(active),
                    wasm_path: Some(self.slot_wasm_path(active)),
                    assets_dir: assets_dir.exists().then_some(assets_dir),
                    metadata: meta,
                    rolled_back_reason,
                    slot_info: self.state.active_slot_info(),
                    boot_token,
                });
            }
            let active_id = self
                .state
                .slot_meta(active)
                .map(|m| m.update_id.clone())
                .unwrap_or_default();
            self.state.record_blacklist(&active_id);
            self.state.active_slot = None;
            self.state.generation = self.state.generation.saturating_add(1);
            self.state.sync_ota_version();
            persist_state_atomic(&self.root, &self.state)?;
            rolled_back_reason = Some(format!(
                "active slot `{}` corrupted; reverted to embedded bundle",
                active.as_str()
            ));
        }

        let boot_token = BootToken {
            slot: None,
            update_id: String::new(),
            generation: self.state.generation,
        };
        self.bound_boot_token = Some(boot_token.clone());
        Ok(ResolvedBootSlot {
            slot: None,
            wasm_path: None,
            assets_dir: None,
            metadata: None,
            rolled_back_reason,
            slot_info: self.state.active_slot_info(),
            boot_token,
        })
    }

    /// Atomically validates `(pending, expected_update_id, expected_generation)` under `state.lock`,
    /// increments `boot_attempts` and `generation`, and persists BEFORE publishing a live hot-swap.
    pub(crate) fn record_hot_swap_boot_checked(
        &mut self,
        pending: SlotId,
        expected_update_id: &str,
        expected_generation: u64,
    ) -> Result<BootToken, UpdaterError> {
        let _lock = StateFileLock::acquire(&self.root)?;
        self.reload_locked()?;
        if self.state.generation != expected_generation {
            return Err(UpdaterError::StateError(format!(
                "OTA state generation changed before hot-swap commit (expected {expected_generation}, got {})",
                self.state.generation
            )));
        }
        if self.state.pending_slot != Some(pending) {
            return Err(UpdaterError::StateError(format!(
                "pending slot changed before hot-swap commit (expected `{}`)",
                pending.as_str()
            )));
        }
        let update_id = self
            .state
            .slot_meta(pending)
            .map(|m| m.update_id.clone())
            .unwrap_or_default();
        if update_id != expected_update_id {
            return Err(UpdaterError::StateError(format!(
                "pending update_id changed before hot-swap commit (expected `{expected_update_id}`, got `{update_id}`)"
            )));
        }
        self.state.boot_attempts = self.state.boot_attempts.saturating_add(1);
        self.state.generation = self.state.generation.saturating_add(1);
        self.state.sync_ota_version();
        persist_state_atomic(&self.root, &self.state)?;
        let token = BootToken {
            slot: Some(pending),
            update_id,
            generation: self.state.generation,
        };
        let wasm_sha = self.state.slot_meta(pending).map(|m| m.wasm_sha256.clone());
        let assets_sha = self
            .state
            .slot_meta(pending)
            .and_then(|m| m.assets_manifest_sha256.clone());
        self.bound_boot_token = Some(token.clone());
        self.bind_token_to_process(&token, wasm_sha, assets_sha);
        Ok(token)
    }

    /// Transaction-checked rollback under `state.lock`: ONLY rolls back and blacklists `slot`
    /// when `self.state.generation == expected_generation` AND `slot` still carries
    /// `expected_update_id`, ensuring a failing hot-swap or guest init NEVER blacklists or
    /// undoes a concurrent update!
    pub fn rollback_transaction(
        &mut self,
        slot: SlotId,
        expected_update_id: &str,
        expected_generation: u64,
    ) -> Result<ActiveSlotInfo, UpdaterError> {
        let _lock = StateFileLock::acquire(&self.root)?;
        self.reload_locked()?;

        if self.state.generation != expected_generation {
            return Err(UpdaterError::StateError(format!(
                "concurrent OTA update superseded rollback transaction (expected gen {expected_generation}, actual {})",
                self.state.generation
            )));
        }
        let actual_id = self
            .state
            .slot_meta(slot)
            .map(|m| m.update_id.as_str())
            .unwrap_or("");
        if actual_id != expected_update_id {
            return Err(UpdaterError::StateError(format!(
                "slot `{}` update_id changed before rollback transaction (expected `{expected_update_id}`, actual `{actual_id}`)",
                slot.as_str()
            )));
        }

        if self.state.pending_slot == Some(slot) {
            self.state.pending_slot = None;
            self.state.record_blacklist(expected_update_id);
            self.state.boot_attempts = 0;
            self.state.generation = self.state.generation.saturating_add(1);
            self.state.sync_ota_version();
            persist_state_atomic(&self.root, &self.state)?;
            return Ok(self.state.active_slot_info());
        }

        if self.state.active_slot == Some(slot) {
            self.state.record_blacklist(expected_update_id);
            let fallback = slot.other();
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
            self.state.generation = self.state.generation.saturating_add(1);
            self.state.sync_ota_version();
            persist_state_atomic(&self.root, &self.state)?;
            return Ok(self.state.active_slot_info());
        }

        Err(UpdaterError::StateError(format!(
            "slot `{}` is neither pending nor active for rollback transaction",
            slot.as_str()
        )))
    }

    /// Promotes a booted pending slot to `active_slot` strictly using the active [`BootToken`]
    /// bound to this manager or process (eliminating tokenless cross-process promotion of
    /// unbooted slots!).
    pub fn mark_healthy(&mut self) -> Result<ActiveSlotInfo, UpdaterError> {
        let token = self
            .bound_boot_token
            .clone()
            .or_else(|| active_process_boot_token_for_root(&self.root));
        if let Some(tok) = token {
            return self.mark_healthy_with_token(&tok);
        }
        let _lock = StateFileLock::acquire(&self.root)?;
        self.reload_locked()?;
        if let Some(pending) = self.state.pending_slot {
            return Err(UpdaterError::StateError(format!(
                "cannot mark pending slot `{}` healthy without an active BootToken from this process boot",
                pending.as_str()
            )));
        }
        Ok(self.state.active_slot_info())
    }

    /// Promotes the booted pending slot strictly when `token` matches `(slot, update_id, generation)`
    /// and `boot_attempts >= 1`.
    pub fn mark_healthy_with_token(
        &mut self,
        token: &BootToken,
    ) -> Result<ActiveSlotInfo, UpdaterError> {
        let _lock = StateFileLock::acquire(&self.root)?;
        self.reload_locked()?;

        if token.generation != self.state.generation {
            return Err(UpdaterError::StateError(format!(
                "stale boot token generation: token has {}, state is {}",
                token.generation, self.state.generation
            )));
        }

        if let Some(pending) = self.state.pending_slot {
            if self.state.boot_attempts < 1 {
                return Err(UpdaterError::StateError(format!(
                    "cannot mark pending slot `{}` healthy before it has been booted (boot_attempts == 0)",
                    pending.as_str()
                )));
            }
            if token.slot != Some(pending) {
                return Err(UpdaterError::StateError(format!(
                    "boot token slot {:?} does not match pending slot `{}`",
                    token.slot,
                    pending.as_str()
                )));
            }
            let expected_id = self
                .state
                .slot_meta(pending)
                .map(|m| m.update_id.as_str())
                .unwrap_or("");
            if token.update_id != expected_id {
                return Err(UpdaterError::StateError(format!(
                    "boot token update_id `{}` does not match pending `{expected_id}`",
                    token.update_id
                )));
            }
            self.verify_slot_integrity(pending)?;
            self.state.pending_slot = None;
            self.state.active_slot = Some(pending);
            self.state.boot_attempts = 0;
            self.state.generation = self.state.generation.saturating_add(1);
            self.state.sync_ota_version();
            persist_state_atomic(&self.root, &self.state)?;
            let promoted_token = BootToken {
                slot: Some(pending),
                update_id: token.update_id.clone(),
                generation: self.state.generation,
            };
            let wasm_sha = self.state.slot_meta(pending).map(|m| m.wasm_sha256.clone());
            let assets_sha = self
                .state
                .slot_meta(pending)
                .and_then(|m| m.assets_manifest_sha256.clone());
            self.bound_boot_token = Some(promoted_token.clone());
            self.bind_token_to_process(&promoted_token, wasm_sha, assets_sha);
            return Ok(self.state.active_slot_info());
        }

        if token.slot != self.state.active_slot {
            return Err(UpdaterError::StateError(format!(
                "boot token slot {:?} does not match active slot {:?}",
                token.slot, self.state.active_slot
            )));
        }
        let expected_id = self
            .state
            .active_slot
            .and_then(|s| self.state.slot_meta(s))
            .map(|m| m.update_id.as_str())
            .unwrap_or("");
        if token.update_id != expected_id {
            return Err(UpdaterError::StateError(format!(
                "boot token update_id `{}` does not match active `{expected_id}`",
                token.update_id
            )));
        }
        Ok(self.state.active_slot_info())
    }

    /// Explicitly rolls back the pending or active slot and blacklists the rolled-back release.
    pub fn rollback(&mut self, _reason: Option<&str>) -> Result<ActiveSlotInfo, UpdaterError> {
        let _lock = StateFileLock::acquire(&self.root)?;
        self.reload_locked()?;

        if let Some(pending) = self.state.pending_slot.take() {
            if let Some(meta) = self.state.slot_meta(pending) {
                let id = meta.update_id.clone();
                self.state.record_blacklist(&id);
            }
            self.state.boot_attempts = 0;
            self.state.generation = self.state.generation.saturating_add(1);
            self.state.sync_ota_version();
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
            self.state.generation = self.state.generation.saturating_add(1);
            self.state.sync_ota_version();
            persist_state_atomic(&self.root, &self.state)?;
        }

        Ok(self.state.active_slot_info())
    }
}
