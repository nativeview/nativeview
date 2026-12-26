//! Boot slot resolution, [`BootToken`] health confirmation, and rollback operations for
//! [`OtaSlotManager`].

use std::path::PathBuf;

use crate::error::UpdaterError;
use crate::ota::slots::{OtaSlotManager, ResolvedBootSlot};
use crate::ota::state::{BootToken, SlotId, StateFileLock, persist_state_atomic};
use crate::policy::MAX_BOOT_ATTEMPTS;
use crate::spec::ActiveSlotInfo;

impl OtaSlotManager {
    /// Read-only dry-run of [`Self::resolve_boot_slot`] without mutating `boot_attempts`.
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

    /// Resolves which slot the host should boot under `state.lock`, incrementing `boot_attempts`
    /// *before* returning a `pending_slot` and returning a generation-bound [`BootToken`].
    pub fn resolve_boot_slot(&mut self) -> Result<ResolvedBootSlot, UpdaterError> {
        let _lock = StateFileLock::acquire(&self.root)?;
        self.reload_locked()?;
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
                persist_state_atomic(&self.root, &self.state)?;
            } else {
                self.state.boot_attempts = self.state.boot_attempts.saturating_add(1);
                self.state.generation = self.state.generation.saturating_add(1);
                persist_state_atomic(&self.root, &self.state)?;
                let meta = self.state.slot_meta(pending).cloned();
                let assets_dir = self.slot_assets_dir(pending);
                let boot_token = BootToken {
                    slot: Some(pending),
                    update_id: pending_id,
                    generation: self.state.generation,
                };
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

    pub(crate) fn record_hot_swap_boot(&mut self, pending: SlotId) -> Result<BootToken, UpdaterError> {
        let _lock = StateFileLock::acquire(&self.root)?;
        self.reload_locked()?;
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
        self.state.boot_attempts = self.state.boot_attempts.saturating_add(1);
        self.state.generation = self.state.generation.saturating_add(1);
        persist_state_atomic(&self.root, &self.state)?;
        Ok(BootToken {
            slot: Some(pending),
            update_id,
            generation: self.state.generation,
        })
    }

    /// Promotes a booted pending slot to `active_slot` and resets `boot_attempts` to `0`.
    ///
    /// Rejects freshly staged pending slots with `boot_attempts == 0`.
    pub fn mark_healthy(&mut self) -> Result<ActiveSlotInfo, UpdaterError> {
        let _lock = StateFileLock::acquire(&self.root)?;
        self.reload_locked()?;
        if let Some(pending) = self.state.pending_slot {
            if self.state.boot_attempts < 1 {
                return Err(UpdaterError::StateError(format!(
                    "cannot mark pending slot `{}` healthy before it has been booted (boot_attempts == 0)",
                    pending.as_str()
                )));
            }
            self.verify_slot_integrity(pending)?;
            self.state.pending_slot = None;
            self.state.active_slot = Some(pending);
            self.state.boot_attempts = 0;
            self.state.generation = self.state.generation.saturating_add(1);
            persist_state_atomic(&self.root, &self.state)?;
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
            persist_state_atomic(&self.root, &self.state)?;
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
            persist_state_atomic(&self.root, &self.state)?;
        }

        Ok(self.state.active_slot_info())
    }
}
