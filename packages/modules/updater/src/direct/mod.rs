//! Direct-FFI [`DirectUpdaterEngine`] (`impl = "rust"`), zero-allocation [`ProgressThrottle`],
//! and `UPDATER_POLICY` event/cooldown coordination.

mod hybrid_impl;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nativeview_abi::NvModStatus;

use crate::error::{UpdaterError, updater_error_to_status};
#[cfg(feature = "ota")]
use crate::ota::slots::OtaSlotManager;
use crate::policy::{MIN_CHECK_INTERVAL_MS, PROGRESS_MIN_BYTES_DELTA, PROGRESS_MIN_INTERVAL_MS};
use crate::spi::{CheckContext, StagedPayload, UpdaterRouter};
use crate::spec::{
    ActiveSlotInfo, ApplyMode, UpdateCheckOptions, UpdateInfo, UpdatePhase, UpdateProgress,
    UpdateStateEvent, push_updater_slot_rolled_back, push_updater_update_progress,
    push_updater_update_state_changed,
};

/// Zero-allocation progress event throttle governed by `UPDATER_POLICY::{PROGRESS_MIN_INTERVAL_MS,
/// PROGRESS_MIN_BYTES_DELTA}`.
#[derive(Debug, Clone, Copy)]
pub struct ProgressThrottle {
    last_emit_ms: Option<u64>,
    last_emit_bytes: u64,
    min_interval_ms: u64,
    min_bytes_delta: u64,
}

impl Default for ProgressThrottle {
    fn default() -> Self {
        Self::new(0)
    }
}

impl ProgressThrottle {
    /// Creates a new [`ProgressThrottle`] starting at `initial_bytes`.
    #[must_use]
    pub const fn new(initial_bytes: u64) -> Self {
        Self {
            last_emit_ms: None,
            last_emit_bytes: initial_bytes,
            min_interval_ms: PROGRESS_MIN_INTERVAL_MS as u64,
            min_bytes_delta: PROGRESS_MIN_BYTES_DELTA as u64,
        }
    }

    /// Returns the last emitted cumulative byte offset.
    #[must_use]
    #[inline]
    pub const fn last_emit_bytes(&self) -> u64 {
        self.last_emit_bytes
    }

    /// Resets the throttle state for a new or restarted download.
    #[inline]
    pub fn reset(&mut self, initial_bytes: u64) {
        self.last_emit_ms = None;
        self.last_emit_bytes = initial_bytes;
    }

    /// Evaluates whether a progress update at `(now_ms, current_bytes)` should be emitted.
    ///
    /// Performs pure integer comparisons with zero heap allocations.
    #[inline]
    pub fn should_emit_at(&mut self, now_ms: u64, current_bytes: u64, force: bool) -> bool {
        let elapsed_ok = self
            .last_emit_ms
            .is_none_or(|prev| now_ms.saturating_sub(prev) >= self.min_interval_ms);
        let bytes_ok = current_bytes.saturating_sub(self.last_emit_bytes) >= self.min_bytes_delta;
        if force || elapsed_ok || bytes_ok {
            self.last_emit_ms = Some(now_ms);
            self.last_emit_bytes = current_bytes;
            true
        } else {
            false
        }
    }
}

struct EngineState {
    available: Option<UpdateInfo>,
    staged: HashMap<String, StagedPayload>,
    active_cancels: HashMap<String, Arc<AtomicBool>>,
    active_slot: ActiveSlotInfo,
    error_message: Option<String>,
    #[cfg(feature = "ota")]
    slot_manager: Option<OtaSlotManager>,
}

/// Core Direct-FFI updater engine (`impl = "rust"`) coordinating [`UpdaterRouter`], optional
/// [`OtaSlotManager`], throttled progress events, and cooperative download cancellation.
pub struct DirectUpdaterEngine {
    router: Arc<UpdaterRouter>,
    staging_dir: PathBuf,
    epoch: Instant,
    phase: AtomicU8,
    last_check_ms: AtomicU64,
    has_checked: AtomicBool,
    has_active_downloads: AtomicBool,
    throttle: Mutex<ProgressThrottle>,
    state: Mutex<EngineState>,
}

impl Default for DirectUpdaterEngine {
    fn default() -> Self {
        Self::new(
            Arc::new(UpdaterRouter::builder().build()),
            std::env::temp_dir().join("nv_updater_staging"),
            "0.0.0",
        )
    }
}

impl DirectUpdaterEngine {
    /// Constructs a [`DirectUpdaterEngine`] backed by `router` and `staging_dir`.
    #[must_use]
    pub fn new(
        router: Arc<UpdaterRouter>,
        staging_dir: impl Into<PathBuf>,
        native_version: impl Into<String>,
    ) -> Self {
        let native_version = native_version.into();
        let active_slot = ActiveSlotInfo {
            slot_name: "embedded".to_owned(),
            version: native_version.clone(),
            sequence: 0,
            healthy: true,
            boot_attempts: 0,
            pending_slot: None,
            native_version,
        };
        Self {
            router,
            staging_dir: staging_dir.into(),
            epoch: Instant::now(),
            phase: AtomicU8::new(UpdatePhase::Idle as u8),
            last_check_ms: AtomicU64::new(0),
            has_checked: AtomicBool::new(false),
            has_active_downloads: AtomicBool::new(false),
            throttle: Mutex::new(ProgressThrottle::new(0)),
            state: Mutex::new(EngineState {
                available: None,
                staged: HashMap::new(),
                active_cancels: HashMap::new(),
                active_slot,
                error_message: None,
                #[cfg(feature = "ota")]
                slot_manager: None,
            }),
        }
    }

    /// Attaches an [`OtaSlotManager`] for persistent A/B slot resolution, `mark_healthy`, and
    /// `rollback`.
    #[cfg(feature = "ota")]
    #[must_use]
    pub fn with_ota_slot_manager(self, manager: OtaSlotManager) -> Self {
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.active_slot = manager.active_slot_info();
            st.slot_manager = Some(manager);
        }
        self
    }

    /// Returns the current [`UpdatePhase`] lock-free with zero allocations.
    #[must_use]
    #[inline]
    pub fn current_phase(&self) -> UpdatePhase {
        phase_from_u8(self.phase.load(Ordering::Acquire))
    }

    /// Returns elapsed monotonic milliseconds since engine creation (zero allocations).
    #[must_use]
    #[inline]
    pub fn monotonic_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Returns `true` when an unforced check at `now_ms` falls within `MIN_CHECK_INTERVAL_MS`
    /// of the last completed check (zero allocations).
    #[must_use]
    #[inline]
    pub fn is_check_cooled_down(&self, now_ms: u64, force: bool) -> bool {
        if force || !self.has_checked.load(Ordering::Acquire) {
            return false;
        }
        let prev = self.last_check_ms.load(Ordering::Acquire);
        now_ms.saturating_sub(prev) < u64::from(MIN_CHECK_INTERVAL_MS)
    }

    /// Records the check completion timestamp at `now_ms` (zero allocations).
    #[inline]
    pub fn mark_checked_at(&self, now_ms: u64) {
        self.last_check_ms.store(now_ms, Ordering::Release);
        self.has_checked.store(true, Ordering::Release);
    }

    /// Evaluates download progress against [`ProgressThrottle`] and emits `update_progress`
    /// only when the interval or byte-delta threshold is met.
    ///
    /// Returns `true` if an event was emitted, `false` if throttled (zero allocations when
    /// throttled!).
    pub fn record_download_progress_at(
        &self,
        update_id: &str,
        bytes_downloaded: u64,
        total_bytes: Option<u64>,
        is_delta: bool,
        now_ms: u64,
        force: bool,
    ) -> bool {
        let emit = {
            let mut throttle = self.throttle.lock().unwrap_or_else(|e| e.into_inner());
            throttle.should_emit_at(now_ms, bytes_downloaded, force)
        };
        if !emit {
            return false;
        }
        let _ = push_updater_update_progress(UpdateProgress {
            update_id: update_id.to_owned(),
            phase: UpdatePhase::Downloading,
            bytes_downloaded,
            total_bytes,
            is_delta,
        });
        true
    }

    /// Returns the full [`UpdateStateEvent`] snapshot.
    pub fn current_state_snapshot(&self) -> UpdateStateEvent {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        UpdateStateEvent {
            phase: self.current_phase(),
            origin: self.router.origin(),
            active_slot: st.active_slot.clone(),
            available: st.available.clone(),
            error_message: st.error_message.clone(),
        }
    }

    /// Synchronously executes an update check against the router.
    ///
    /// When `options.force == false` and the cooldown has not elapsed, returns `Ok(None)` without
    /// hitting any provider or allocating!
    pub fn check_sync(
        &self,
        options: &UpdateCheckOptions,
    ) -> Result<Option<UpdateInfo>, UpdaterError> {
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
        if self.is_check_cooled_down(now_ms, options.force) {
            return Ok(None);
        }
        if self.router.providers().is_empty() {
            self.mark_checked_at(now_ms);
            self.phase.store(UpdatePhase::UpToDate as u8, Ordering::Release);
            return Ok(None);
        }

        self.set_phase(UpdatePhase::Checking, None);

        let (current_version, current_sequence, native_version, blacklisted_ids) = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            #[cfg(feature = "ota")]
            let bl = st
                .slot_manager
                .as_ref()
                .map(|m| m.state().blacklisted_releases.clone())
                .unwrap_or_default();
            #[cfg(not(feature = "ota"))]
            let bl = Vec::new();
            (
                st.active_slot.version.clone(),
                st.active_slot.sequence,
                st.active_slot.native_version.clone(),
                bl,
            )
        };

        let channel = options
            .channel
            .clone()
            .unwrap_or_else(|| self.router.default_channel().to_owned());

        let ctx = CheckContext {
            current_version,
            current_sequence,
            native_version,
            target_platform: self.router.target_platform().to_owned(),
            channel,
            install_id: self.router.install_id().to_owned(),
            origin: self.router.origin(),
            now_unix_s,
            abi_info: self.router.abi_info().clone(),
            options: options.clone(),
            blacklisted_ids,
        };

        let result = self.router.check(&ctx);
        self.mark_checked_at(now_ms);

        match result {
            Ok(Some(info)) => {
                {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.available = Some(info.clone());
                    st.error_message = None;
                }
                self.set_phase(UpdatePhase::Available, None);
                Ok(Some(info))
            }
            Ok(None) => {
                {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.available = None;
                    st.error_message = None;
                }
                self.set_phase(UpdatePhase::UpToDate, None);
                Ok(None)
            }
            Err(err) => {
                self.set_phase(UpdatePhase::Failed, Some(err.to_string()));
                Err(err)
            }
        }
    }

    /// Synchronously downloads and stages `update_id`, emitting throttled `update_progress` events.
    pub fn download_sync(&self, update_id: &str) -> Result<String, UpdaterError> {
        let info = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.available
                .clone()
                .filter(|u| u.update_id == update_id)
                .ok_or_else(|| UpdaterError::NotFound(format!("unknown update_id `{update_id}`")))?
        };

        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.active_cancels
                .insert(update_id.to_owned(), Arc::clone(&cancel));
            self.has_active_downloads.store(true, Ordering::Release);
        }
        {
            let mut throttle = self.throttle.lock().unwrap_or_else(|e| e.into_inner());
            *throttle = ProgressThrottle::new(0);
        }
        self.set_phase(UpdatePhase::Downloading, None);

        let result = self.router.stage(
            &info,
            &self.staging_dir,
            &cancel,
            &|bytes, total, is_delta| {
                let now_ms = self.monotonic_ms();
                let force = total.is_some_and(|t| bytes >= t);
                let _ = self.record_download_progress_at(
                    update_id, bytes, total, is_delta, now_ms, force,
                );
            },
        );

        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.active_cancels.remove(update_id);
            if st.active_cancels.is_empty() {
                self.has_active_downloads.store(false, Ordering::Release);
            }
        }

        match result {
            Ok(staged) => {
                let path_str = staged.staged_path.to_string_lossy().into_owned();
                {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.staged.insert(update_id.to_owned(), staged);
                    st.error_message = None;
                }
                self.set_phase(UpdatePhase::ReadyToApply, None);
                Ok(path_str)
            }
            Err(err) => {
                let next_phase = if matches!(err, UpdaterError::Cancelled) {
                    UpdatePhase::Idle
                } else {
                    UpdatePhase::Failed
                };
                self.set_phase(next_phase, Some(err.to_string()));
                Err(err)
            }
        }
    }

    /// Requests cooperative cancellation of an active download for `update_id`.
    ///
    /// Allocates zero bytes when no downloads are active.
    pub fn cancel_download_sync(&self, update_id: &str) -> Result<(), UpdaterError> {
        if !self.has_active_downloads.load(Ordering::Acquire) {
            return Ok(());
        }
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(flag) = st.active_cancels.get(update_id) {
            flag.store(true, Ordering::Release);
        }
        Ok(())
    }

    /// Applies a previously staged `update_id` according to `mode`.
    pub fn apply_sync(
        &self,
        update_id: &str,
        mode: ApplyMode,
    ) -> Result<UpdateStateEvent, UpdaterError> {
        let staged = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.staged
                .get(update_id)
                .cloned()
                .ok_or_else(|| UpdaterError::NotFound(format!("update `{update_id}` is not staged")))?
        };
        self.set_phase(UpdatePhase::Applying, None);

        match self.router.apply(&staged, mode) {
            Ok(outcome) => {
                {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(slot) = outcome.active_slot {
                        st.active_slot = slot;
                    }
                }
                self.set_phase(outcome.phase, outcome.message);
                Ok(self.current_state_snapshot())
            }
            Err(err) => {
                self.set_phase(UpdatePhase::Failed, Some(err.to_string()));
                Err(err)
            }
        }
    }

    /// Promotes the pending OTA slot or native swap to healthy.
    pub fn mark_healthy_sync(&self) -> Result<ActiveSlotInfo, UpdaterError> {
        let slot = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            #[cfg(feature = "ota")]
            let res = if let Some(mgr) = st.slot_manager.as_mut() {
                mgr.mark_healthy()?
            } else {
                match self.router.confirm_healthy() {
                    Ok(s) => s,
                    Err(UpdaterError::Unsupported(_)) => {
                        st.active_slot.healthy = true;
                        st.active_slot.boot_attempts = 0;
                        st.active_slot.pending_slot = None;
                        st.active_slot.clone()
                    }
                    Err(e) => return Err(e),
                }
            };
            #[cfg(not(feature = "ota"))]
            let res = match self.router.confirm_healthy() {
                Ok(s) => s,
                Err(UpdaterError::Unsupported(_)) => {
                    st.active_slot.healthy = true;
                    st.active_slot.boot_attempts = 0;
                    st.active_slot.pending_slot = None;
                    st.active_slot.clone()
                }
                Err(e) => return Err(e),
            };
            st.active_slot = res.clone();
            res
        };
        self.set_phase(UpdatePhase::Idle, None);
        Ok(slot)
    }

    /// Explicitly rolls back the pending or active slot and emits `slot_rolled_back`.
    pub fn rollback_sync(&self, reason: Option<&str>) -> Result<ActiveSlotInfo, UpdaterError> {
        let reason_text = reason.unwrap_or("explicit rollback").to_owned();
        let slot = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            #[cfg(feature = "ota")]
            let res = if let Some(mgr) = st.slot_manager.as_mut() {
                mgr.rollback(reason)?
            } else {
                st.active_slot.pending_slot = None;
                st.active_slot.boot_attempts = 0;
                st.active_slot.clone()
            };
            #[cfg(not(feature = "ota"))]
            let res = {
                st.active_slot.pending_slot = None;
                st.active_slot.boot_attempts = 0;
                st.active_slot.clone()
            };
            st.active_slot = res.clone();
            res
        };
        self.set_phase(UpdatePhase::RolledBack, Some(reason_text.clone()));
        let _ = push_updater_slot_rolled_back(slot.clone(), &reason_text);
        Ok(slot)
    }

    fn set_phase(&self, phase: UpdatePhase, error_message: Option<String>) {
        self.phase.store(phase as u8, Ordering::Release);
        let event = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(msg) = error_message {
                st.error_message = Some(msg);
            } else if matches!(
                phase,
                UpdatePhase::Idle
                    | UpdatePhase::Checking
                    | UpdatePhase::Available
                    | UpdatePhase::Downloading
                    | UpdatePhase::Verifying
                    | UpdatePhase::ReadyToApply
                    | UpdatePhase::Applying
                    | UpdatePhase::UpToDate
            ) {
                st.error_message = None;
            }
            UpdateStateEvent {
                phase,
                origin: self.router.origin(),
                active_slot: st.active_slot.clone(),
                available: st.available.clone(),
                error_message: st.error_message.clone(),
            }
        };
        let _ = push_updater_update_state_changed(event);
    }

    pub(super) fn map_result<T>(res: Result<T, UpdaterError>) -> Result<T, NvModStatus> {
        res.map_err(|e| updater_error_to_status(&e))
    }
}

fn phase_from_u8(raw: u8) -> UpdatePhase {
    match raw {
        1 => UpdatePhase::Checking,
        2 => UpdatePhase::Available,
        3 => UpdatePhase::Downloading,
        4 => UpdatePhase::Verifying,
        5 => UpdatePhase::ReadyToApply,
        6 => UpdatePhase::Applying,
        7 => UpdatePhase::RestartRequired,
        8 => UpdatePhase::UpToDate,
        9 => UpdatePhase::RolledBack,
        10 => UpdatePhase::Failed,
        _ => UpdatePhase::Idle,
    }
}

fn current_unix_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs()
}
