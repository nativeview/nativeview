//! Synchronous and isolated per-operation execution paths for [`DirectUpdaterEngine`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::error::UpdaterError;
#[cfg(not(target_arch = "wasm32"))]
use crate::native::state::load_native_state;
#[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
use crate::ota::slots::BootToken;
use crate::spec::{
    ActiveSlotInfo, ApplyMode, UpdateCheckOptions, UpdateInfo, UpdateKind, UpdatePhase,
    UpdateProgress, UpdateStateEvent, push_updater_slot_rolled_back, push_updater_update_progress,
};
use crate::spi::CheckContext;

use super::{ActiveDownload, DirectUpdaterEngine, EngineInner, ProgressThrottle};

impl DirectUpdaterEngine {
    /// Synchronously executes an update check against the router.
    ///
    /// When `options.force == false` and the cooldown has not elapsed, returns `Ok(None)` without
    /// hitting any provider or allocating!
    pub fn check_sync(
        &self,
        options: &UpdateCheckOptions,
    ) -> Result<Option<UpdateInfo>, UpdaterError> {
        if let Some(ref cfg_err) = self.inner.config_error {
            self.set_phase(UpdatePhase::Failed, Some(cfg_err.to_string()));
            return Err(cfg_err.clone());
        }
        let now_ms = self.monotonic_ms();
        if self.is_check_cooled_down(now_ms, options.force) {
            return Ok(None);
        }
        self.check_sync_at(options, now_ms, current_unix_s())
    }

    /// Deterministic check variant accepting explicit `now_ms` and `now_unix_s` timestamps.
    pub fn check_sync_at(
        &self,
        options: &UpdateCheckOptions,
        now_ms: u64,
        now_unix_s: u64,
    ) -> Result<Option<UpdateInfo>, UpdaterError> {
        if let Some(ref cfg_err) = self.inner.config_error {
            self.set_phase(UpdatePhase::Failed, Some(cfg_err.to_string()));
            return Err(cfg_err.clone());
        }
        if self.is_check_cooled_down(now_ms, options.force) {
            return Ok(None);
        }
        if self.inner.router.providers().is_empty() {
            self.mark_checked_at(now_ms);
            self.inner
                .phase
                .store(UpdatePhase::UpToDate as u8, Ordering::Release);
            return Ok(None);
        }

        let op_gen = self.alloc_op_gen();
        self.set_phase_for_gen(op_gen, UpdatePhase::Checking, None);

        let (ota_version, ota_sequence, native_id) = {
            let st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            let ota_ver = st.ota_version.clone().unwrap_or_default();
            (
                ota_ver,
                if st.active_slot.slot_name == "embedded" {
                    0
                } else {
                    st.active_slot.sequence
                },
                st.native_identity.clone(),
            )
        };

        #[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
        let blacklisted_ids = self
            .inner
            .slot_manager
            .as_ref()
            .map(|mgr| {
                mgr.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .state()
                    .blacklisted_releases
                    .clone()
            })
            .unwrap_or_default();
        #[cfg(not(all(feature = "ota", not(target_arch = "wasm32"))))]
        let blacklisted_ids = Vec::new();

        let native_channel = options.channel.clone().unwrap_or_else(|| {
            if !native_id.channel.is_empty() {
                native_id.channel.clone()
            } else {
                self.inner.router.default_channel().to_owned()
            }
        });
        let ota_channel = options.channel.clone().unwrap_or_else(|| {
            native_id
                .ota_channel
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| native_channel.clone())
        });

        let ota_ctx = CheckContext {
            current_version: ota_version,
            current_sequence: ota_sequence,
            native_version: native_id.native_version.clone(),
            target_platform: self.inner.router.target_platform().to_owned(),
            channel: ota_channel,
            install_id: self.inner.router.install_id().to_owned(),
            origin: self.inner.router.origin(),
            now_unix_s,
            abi_info: self.inner.router.abi_info().clone(),
            options: options.clone(),
            blacklisted_ids: blacklisted_ids.clone(),
        };

        let native_ctx = CheckContext {
            current_version: native_id.native_version.clone(),
            current_sequence: native_id.native_sequence,
            native_version: native_id.native_version,
            target_platform: self.inner.router.target_platform().to_owned(),
            channel: native_channel,
            install_id: self.inner.router.install_id().to_owned(),
            origin: self.inner.router.origin(),
            now_unix_s,
            abi_info: self.inner.router.abi_info().clone(),
            options: options.clone(),
            blacklisted_ids,
        };

        let result = self.inner.router.check_with_native(&ota_ctx, &native_ctx);
        self.mark_checked_at(now_ms);

        match result {
            Ok(Some(info)) => {
                {
                    let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.available = Some(info.clone());
                    st.error_message = None;
                }
                self.set_phase_for_gen(op_gen, UpdatePhase::Available, None);
                Ok(Some(info))
            }
            Ok(None) => {
                {
                    let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.available = None;
                    st.error_message = None;
                }
                self.set_phase_for_gen(op_gen, UpdatePhase::UpToDate, None);
                Ok(None)
            }
            Err(err) => {
                self.set_phase_for_gen(op_gen, UpdatePhase::Failed, Some(err.to_string()));
                Err(err)
            }
        }
    }

    /// Synchronously downloads and stages `update_id` with its own isolated `ProgressThrottle`,
    /// monotonic `op_gen`, and `Arc<AtomicBool>` cancel flag.
    ///
    /// Rejects duplicate in-flight downloads for the same `update_id` and NEVER holds the engine
    /// state mutex while invoking the [`PayloadStager`](crate::spi::PayloadStager).
    pub fn download_sync(&self, update_id: &str) -> Result<String, UpdaterError> {
        let op_gen = self.alloc_op_gen();
        let cancel = Arc::new(AtomicBool::new(false));
        let info = {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            let info = st
                .available
                .clone()
                .filter(|u| u.update_id == update_id)
                .ok_or_else(|| UpdaterError::NotFound(format!("unknown update_id `{update_id}`")))?;
            if st.active_downloads.contains_key(update_id) {
                return Err(UpdaterError::StateError(format!(
                    "download already in progress for `{update_id}`"
                )));
            }
            st.active_downloads.insert(
                update_id.to_owned(),
                ActiveDownload {
                    op_gen,
                    cancel: Arc::clone(&cancel),
                },
            );
            self.inner
                .has_active_downloads
                .store(true, Ordering::Release);
            info
        };

        struct ActiveDownloadGuard<'a> {
            inner: &'a EngineInner,
            update_id: String,
            op_gen: u64,
        }
        impl Drop for ActiveDownloadGuard<'_> {
            fn drop(&mut self) {
                let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
                if st
                    .active_downloads
                    .get(&self.update_id)
                    .is_some_and(|active| active.op_gen == self.op_gen)
                {
                    st.active_downloads.remove(&self.update_id);
                }
                if st.active_downloads.is_empty() {
                    self.inner
                        .has_active_downloads
                        .store(false, Ordering::Release);
                }
            }
        }
        let _active_guard = ActiveDownloadGuard {
            inner: &self.inner,
            update_id: update_id.to_owned(),
            op_gen,
        };

        let local_throttle = Mutex::new(ProgressThrottle::new(0));
        self.set_phase_for_gen(op_gen, UpdatePhase::Downloading, None);

        let result = self.inner.router.stage(
            &info,
            &self.inner.staging_dir,
            &cancel,
            &|bytes, total, is_delta| {
                let now_ms = self.monotonic_ms();
                let force = total.is_some_and(|t| bytes >= t);
                let emit = {
                    let mut th = local_throttle.lock().unwrap_or_else(|e| e.into_inner());
                    th.should_emit_at(now_ms, bytes, force)
                };
                if emit {
                    let _ = push_updater_update_progress(UpdateProgress {
                        update_id: update_id.to_owned(),
                        phase: UpdatePhase::Downloading,
                        bytes_downloaded: bytes,
                        total_bytes: total,
                        is_delta,
                    });
                }
            },
        );

        drop(_active_guard);

        match result {
            Ok(staged) => {
                let path_str = staged.staged_path.to_string_lossy().into_owned();
                {
                    let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.staged.insert(update_id.to_owned(), staged);
                    st.error_message = None;
                }
                self.set_phase_for_gen(op_gen, UpdatePhase::ReadyToApply, None);
                Ok(path_str)
            }
            Err(err) => {
                let next_phase = if matches!(err, UpdaterError::Cancelled) {
                    UpdatePhase::Idle
                } else {
                    UpdatePhase::Failed
                };
                self.set_phase_for_gen(op_gen, next_phase, Some(err.to_string()));
                Err(err)
            }
        }
    }

    /// Requests cooperative cancellation of an active download for `update_id`.
    ///
    /// Allocates zero bytes when no downloads are active.
    pub fn cancel_download_sync(&self, update_id: &str) -> Result<(), UpdaterError> {
        if !self.inner.has_active_downloads.load(Ordering::Acquire) {
            return Ok(());
        }
        let st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(active) = st.active_downloads.get(update_id) {
            active.cancel.store(true, Ordering::Release);
        }
        Ok(())
    }

    /// Applies a previously staged `update_id` according to `mode`.
    ///
    /// Never holds the engine state mutex while invoking [`UpdateApplier`](crate::spi::UpdateApplier).
    pub fn apply_sync(
        &self,
        update_id: &str,
        mode: ApplyMode,
    ) -> Result<UpdateStateEvent, UpdaterError> {
        let op_gen = self.alloc_op_gen();
        let staged = {
            let st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            st.staged
                .get(update_id)
                .cloned()
                .ok_or_else(|| UpdaterError::NotFound(format!("update `{update_id}` is not staged")))?
        };
        self.set_phase_for_gen(op_gen, UpdatePhase::Applying, None);
        let is_store_native = staged.kind == UpdateKind::StoreNative;
        #[cfg(not(target_arch = "wasm32"))]
        let pre_completion_seq = crate::native::bridge::platform_completion_seq();
        if is_store_native {
            self.inner.store_apply_active.store(true, Ordering::Release);
        }

        match self.inner.router.apply(&staged, mode) {
            Ok(outcome) => {
                #[cfg(not(target_arch = "wasm32"))]
                if is_store_native && outcome.phase == UpdatePhase::Applying {
                    let (post_seq, post_rec) = crate::native::bridge::platform_completion_snapshot();
                    if post_seq > pre_completion_seq {
                        if let Some(rec) = post_rec {
                            let _ = self.handle_platform_completion(&rec);
                        }
                        return Ok(self.current_state_snapshot());
                    }
                }
                if !is_store_native || outcome.phase != UpdatePhase::Applying {
                    self.inner.store_apply_active.store(false, Ordering::Release);
                }
                if matches!(staged.kind, UpdateKind::NativeFull | UpdateKind::NativeDelta) {
                    // ONLY advance in-memory / OTA native identity when apply confirmed the new
                    // native release. DesktopSwapApplier is the SOLE persistent writer of
                    // `native_state.json` (P1.2) — never overwrite its confirmed archive digest!
                    let confirmed_applied = matches!(
                        outcome.phase,
                        UpdatePhase::Idle | UpdatePhase::UpToDate
                    );
                    if confirmed_applied {
                        let confirmed_id = self.inner.router.last_confirmed_native_identity();
                        let (next_ver, next_seq, next_sha) = if let Some(ref cid) = confirmed_id {
                            (
                                cid.native_version.clone(),
                                cid.native_sequence,
                                cid.native_artifact_sha256.clone(),
                            )
                        } else {
                            let saved_sha = {
                                #[cfg(not(target_arch = "wasm32"))]
                                {
                                    self.inner
                                        .data_dir
                                        .as_deref()
                                        .map(load_native_state)
                                        .transpose()?
                                        .flatten()
                                        .filter(|s| s.native_version == staged.version)
                                        .and_then(|s| s.native_artifact_sha256)
                                }
                                #[cfg(target_arch = "wasm32")]
                                {
                                    None
                                }
                            };
                            (
                                staged.version.clone(),
                                staged.sequence,
                                saved_sha.or_else(|| {
                                    (!staged.sha256_hex.is_empty())
                                        .then(|| staged.sha256_hex.clone())
                                }),
                            )
                        };
                        #[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
                        if let Some(ref mgr) = self.inner.slot_manager {
                            let mut m = mgr.lock().unwrap_or_else(|e| e.into_inner());
                            m.record_native_identity(&next_ver, next_seq, next_sha.clone())?;
                        }
                        let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
                        st.native_identity.native_version = next_ver;
                        st.native_identity.native_sequence = next_seq;
                        if next_sha.is_some() {
                            st.native_identity.native_artifact_sha256 = next_sha;
                        }
                    }
                    // Never overwrite `active_slot` on native apply: the currently running binary
                    // and any active OTA slot remain unchanged until the new native binary boots.
                } else if let Some(slot) = outcome.active_slot {
                    let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
                    if slot.slot_name != "embedded" {
                        st.ota_version = Some(slot.version.clone());
                    }
                    st.active_slot = slot;
                }
                self.set_phase_for_gen(op_gen, outcome.phase, outcome.message);
                Ok(self.current_state_snapshot())
            }
            Err(err) => {
                if is_store_native {
                    self.inner.store_apply_active.store(false, Ordering::Release);
                }
                self.set_phase_for_gen(op_gen, UpdatePhase::Failed, Some(err.to_string()));
                Err(err)
            }
        }
    }

    /// Promotes BOTH any booted pending OTA slot (strictly via its bound `BootToken`) AND any
    /// pending desktop native swap (`healthy.marker`) independently — never early-returning after
    /// OTA confirmation skips native confirmation.
    ///
    /// Never holds the engine state mutex across `OtaSlotManager` or `UpdaterRouter::confirm_healthy`
    /// calls, eliminating reentrancy deadlocks.
    pub fn mark_healthy_sync(&self) -> Result<ActiveSlotInfo, UpdaterError> {
        #[cfg_attr(not(all(feature = "ota", not(target_arch = "wasm32"))), allow(unused_mut))]
        let mut ota_slot: Option<ActiveSlotInfo> = None;
        #[cfg_attr(not(all(feature = "ota", not(target_arch = "wasm32"))), allow(unused_mut))]
        let mut ota_err: Option<UpdaterError> = None;

        #[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
        if let Some(ref mgr) = self.inner.slot_manager {
            let res = {
                let mut m = mgr.lock().unwrap_or_else(|e| e.into_inner());
                m.mark_healthy()
            };
            match res {
                Ok(slot) => {
                    ota_slot = Some(slot);
                }
                Err(err) => {
                    ota_err = Some(err);
                }
            }
        }

        // Always confirm non-OTA appliers (e.g. DesktopSwapApplier) independently so a healthy
        // or absent OTA slot never masks a pending native swap health marker!
        let router_res = if ota_slot.is_some() || ota_err.is_some() {
            self.inner
                .router
                .confirm_healthy_filtered(|applier| applier.id() != "ota-slot-applier")
        } else {
            self.inner.router.confirm_healthy()
        };

        let native_slot = match router_res {
            Ok(s) => Some(s),
            Err(UpdaterError::Unsupported(_)) => None,
            Err(err) => return Err(err),
        };

        if let Some(err) = ota_err {
            return Err(err);
        }

        let mut confirmed_native_sha: Option<String> = None;
        let mut confirmed_native_seq: u64 = 0;
        let mut confirmed_native_ver: Option<String> = None;
        if let Some(ref ns) = native_slot {
            // DesktopSwapApplier::confirm_healthy is the SOLE persistent writer of
            // `native_state.json`; read its returned NativeReleaseIdentity (or propagated disk
            // record) without writing a second time or swallowing errors!
            let confirmed_id = self.inner.router.last_confirmed_native_identity();
            #[cfg(not(target_arch = "wasm32"))]
            let (ver, seq, sha) = if let Some(cid) = confirmed_id {
                (cid.native_version, cid.native_sequence, cid.native_artifact_sha256)
            } else {
                let saved = self
                    .inner
                    .data_dir
                    .as_deref()
                    .map(load_native_state)
                    .transpose()?
                    .flatten();
                match saved {
                    Some(rec) if rec.native_version == ns.native_version => (
                        rec.native_version,
                        rec.native_sequence.max(ns.sequence),
                        rec.native_artifact_sha256,
                    ),
                    _ => (ns.native_version.clone(), ns.sequence, None),
                }
            };
            #[cfg(target_arch = "wasm32")]
            let (ver, seq, sha) = match confirmed_id {
                Some(cid) => (
                    cid.native_version,
                    cid.native_sequence,
                    cid.native_artifact_sha256,
                ),
                None => (ns.native_version.clone(), ns.sequence, None),
            };
            #[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
            if let Some(ref mgr) = self.inner.slot_manager {
                let mut m = mgr.lock().unwrap_or_else(|e| e.into_inner());
                m.record_native_identity(&ver, seq, sha.clone())?;
            }
            confirmed_native_ver = Some(ver);
            confirmed_native_seq = seq;
            confirmed_native_sha = sha;
        }

        let final_slot = {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ver) = confirmed_native_ver {
                st.native_identity.native_version = ver;
                if confirmed_native_seq > 0 {
                    st.native_identity.native_sequence = confirmed_native_seq;
                }
                if confirmed_native_sha.is_some() {
                    st.native_identity.native_artifact_sha256 = confirmed_native_sha;
                }
            }
            if let Some(s) = ota_slot {
                st.ota_version = if s.slot_name == "embedded" {
                    None
                } else {
                    Some(s.version.clone())
                };
                st.active_slot = s;
                if let Some(ns) = native_slot {
                    st.active_slot.native_version = ns.native_version;
                }
            } else if let Some(ns) = native_slot {
                st.active_slot = ns;
            } else {
                st.active_slot.healthy = true;
                st.active_slot.boot_attempts = 0;
                st.active_slot.pending_slot = None;
            }
            st.active_slot.clone()
        };
        self.set_phase(UpdatePhase::Idle, None);
        Ok(final_slot)
    }

    /// Promotes the pending OTA slot strictly when `token` matches `(slot, update_id, generation)`
    /// and `boot_attempts >= 1`.
    #[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
    pub fn mark_healthy_with_token(&self, token: &BootToken) -> Result<ActiveSlotInfo, UpdaterError> {
        let Some(ref mgr) = self.inner.slot_manager else {
            return Err(UpdaterError::Unsupported(
                "no OtaSlotManager attached to engine".into(),
            ));
        };
        let slot = {
            let mut m = mgr.lock().unwrap_or_else(|e| e.into_inner());
            m.mark_healthy_with_token(token)?
        };
        {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            st.active_slot = slot.clone();
        }
        self.set_phase(UpdatePhase::Idle, None);
        Ok(slot)
    }

    /// Explicitly rolls back the pending or active slot and emits `slot_rolled_back`.
    ///
    /// Never holds the engine state mutex across `OtaSlotManager::rollback`.
    pub fn rollback_sync(&self, reason: Option<&str>) -> Result<ActiveSlotInfo, UpdaterError> {
        let reason_text = reason.unwrap_or("explicit rollback").to_owned();

        #[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
        let slot = if let Some(ref mgr) = self.inner.slot_manager {
            let res = {
                let mut m = mgr.lock().unwrap_or_else(|e| e.into_inner());
                m.rollback(reason)?
            };
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            st.ota_version = if res.slot_name == "embedded" {
                None
            } else {
                Some(res.version.clone())
            };
            st.active_slot = res.clone();
            res
        } else {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            st.ota_version = None;
            st.active_slot.slot_name = "embedded".to_owned();
            st.active_slot.sequence = 0;
            st.active_slot.pending_slot = None;
            st.active_slot.boot_attempts = 0;
            st.active_slot.clone()
        };

        #[cfg(not(all(feature = "ota", not(target_arch = "wasm32"))))]
        let slot = {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            st.ota_version = None;
            st.active_slot.slot_name = "embedded".to_owned();
            st.active_slot.sequence = 0;
            st.active_slot.pending_slot = None;
            st.active_slot.boot_attempts = 0;
            st.active_slot.clone()
        };

        self.set_phase(UpdatePhase::RolledBack, Some(reason_text.clone()));
        let _ = push_updater_slot_rolled_back(slot.clone(), &reason_text);
        Ok(slot)
    }
}

fn current_unix_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs()
}
