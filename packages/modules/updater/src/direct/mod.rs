//! Direct-FFI [`DirectUpdaterEngine`] (`impl = "rust"`), zero-allocation [`ProgressThrottle`],
//! independent [`NativeReleaseIdentity`], per-operation `op_gen` isolation, non-blocking async
//! dispatch, and `UPDATER_POLICY` event/cooldown coordination.

mod hybrid_impl;
mod ops;
mod throttle;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use nativeview_abi::NvModStatus;

use crate::error::{UpdaterError, updater_error_to_status};
#[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
use crate::ota::slots::OtaSlotManager;
use crate::policy::MIN_CHECK_INTERVAL_MS;
use crate::spec::{
    ActiveSlotInfo, UpdateInfo, UpdatePhase, UpdateProgress, UpdateStateEvent,
    push_updater_update_progress, push_updater_update_state_changed,
};
use crate::spi::{StagedPayload, UpdaterRouter};

pub use throttle::{NativeReleaseIdentity, ProgressThrottle};

pub(super) struct ActiveDownload {
    pub op_gen: u64,
    pub cancel: Arc<AtomicBool>,
}

pub(super) struct EngineState {
    pub available: Option<UpdateInfo>,
    pub staged: HashMap<String, StagedPayload>,
    pub active_downloads: HashMap<String, ActiveDownload>,
    pub active_slot: ActiveSlotInfo,
    /// Active OTA semantic version (`None` before first OTA — never inherited from `native_version`).
    pub ota_version: Option<String>,
    pub native_identity: NativeReleaseIdentity,
    pub error_message: Option<String>,
}

pub(super) struct EngineInner {
    pub router: Arc<UpdaterRouter>,
    pub staging_dir: PathBuf,
    pub data_dir: Option<PathBuf>,
    pub epoch: Instant,
    pub phase: AtomicU8,
    pub last_check_ms: AtomicU64,
    pub has_checked: AtomicBool,
    pub has_active_downloads: AtomicBool,
    pub next_op_gen: AtomicU64,
    pub latest_phase_gen: AtomicU64,
    pub store_apply_active: AtomicBool,
    pub throttle: Mutex<ProgressThrottle>,
    pub config_error: Option<UpdaterError>,
    #[cfg(not(target_arch = "wasm32"))]
    pub platform_completion_guard:
        Mutex<Option<crate::native::bridge::PlatformCompletionListenerGuard>>,
    #[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
    pub slot_manager: Option<Arc<Mutex<OtaSlotManager>>>,
    pub state: Mutex<EngineState>,
}

/// Core Direct-FFI updater engine (`impl = "rust"`) coordinating [`UpdaterRouter`], optional
/// [`OtaSlotManager`], independent native vs OTA release identity, per-operation throttled
/// progress events, cooperative download cancellation, and non-blocking async execution.
#[derive(Clone)]
pub struct DirectUpdaterEngine {
    pub(super) inner: Arc<EngineInner>,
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
        let channel = router.default_channel().to_owned();
        let active_slot = ActiveSlotInfo {
            slot_name: "embedded".to_owned(),
            version: native_version.clone(),
            sequence: 0,
            healthy: true,
            boot_attempts: 0,
            pending_slot: None,
            native_version: native_version.clone(),
        };
        let native_identity = NativeReleaseIdentity {
            app_id: String::new(),
            channel,
            ota_channel: None,
            native_version,
            native_sequence: 0,
            native_artifact_sha256: None,
        };
        let inner = Arc::new(EngineInner {
            router,
            staging_dir: staging_dir.into(),
            data_dir: None,
            epoch: Instant::now(),
            phase: AtomicU8::new(UpdatePhase::Idle as u8),
            last_check_ms: AtomicU64::new(0),
            has_checked: AtomicBool::new(false),
            has_active_downloads: AtomicBool::new(false),
            next_op_gen: AtomicU64::new(1),
            latest_phase_gen: AtomicU64::new(0),
            store_apply_active: AtomicBool::new(false),
            throttle: Mutex::new(ProgressThrottle::new(0)),
            config_error: None,
            #[cfg(not(target_arch = "wasm32"))]
            platform_completion_guard: Mutex::new(None),
            #[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
            slot_manager: None,
            state: Mutex::new(EngineState {
                available: None,
                staged: HashMap::new(),
                active_downloads: HashMap::new(),
                active_slot,
                ota_version: None,
                native_identity,
                error_message: None,
            }),
        });
        Self::attach_completion_hook(&inner);
        Self { inner }
    }

    /// Creates a [`DirectUpdaterEngine`] that surfaces `err` explicitly on `check` / `current_state`
    /// instead of silently reporting `UpToDate` when production configuration is invalid.
    #[must_use]
    pub fn from_config_error(router: Arc<UpdaterRouter>, err: UpdaterError) -> Self {
        let msg = err.to_string();
        let channel = router.default_channel().to_owned();
        let active_slot = ActiveSlotInfo {
            slot_name: "embedded".to_owned(),
            version: "0.0.0".to_owned(),
            sequence: 0,
            healthy: true,
            boot_attempts: 0,
            pending_slot: None,
            native_version: "0.0.0".to_owned(),
        };
        let native_identity = NativeReleaseIdentity {
            app_id: String::new(),
            channel,
            ota_channel: None,
            native_version: "0.0.0".to_owned(),
            native_sequence: 0,
            native_artifact_sha256: None,
        };
        Self {
            inner: Arc::new(EngineInner {
                router,
                staging_dir: std::env::temp_dir().join("nv_updater_staging"),
                data_dir: None,
                epoch: Instant::now(),
                phase: AtomicU8::new(UpdatePhase::Failed as u8),
                last_check_ms: AtomicU64::new(0),
                has_checked: AtomicBool::new(false),
                has_active_downloads: AtomicBool::new(false),
                next_op_gen: AtomicU64::new(1),
                latest_phase_gen: AtomicU64::new(0),
                store_apply_active: AtomicBool::new(false),
                throttle: Mutex::new(ProgressThrottle::new(0)),
                config_error: Some(err),
                #[cfg(not(target_arch = "wasm32"))]
                platform_completion_guard: Mutex::new(None),
                #[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
                slot_manager: None,
                state: Mutex::new(EngineState {
                    available: None,
                    staged: HashMap::new(),
                    active_downloads: HashMap::new(),
                    active_slot,
                    ota_version: None,
                    native_identity,
                    error_message: Some(msg),
                }),
            }),
        }
    }

    /// Configures `<data_dir>` for independent confirmed native state persistence
    /// (`<data_dir>/native_state.json`).
    #[must_use]
    pub fn with_data_dir(self, data_dir: impl Into<PathBuf>) -> Self {
        let dir = data_dir.into();
        let mut inner = Arc::try_unwrap(self.inner).unwrap_or_else(|arc| {
            let st = arc.state.lock().unwrap_or_else(|e| e.into_inner());
            EngineInner {
                router: Arc::clone(&arc.router),
                staging_dir: arc.staging_dir.clone(),
                data_dir: arc.data_dir.clone(),
                epoch: arc.epoch,
                phase: AtomicU8::new(arc.phase.load(Ordering::Acquire)),
                last_check_ms: AtomicU64::new(arc.last_check_ms.load(Ordering::Acquire)),
                has_checked: AtomicBool::new(arc.has_checked.load(Ordering::Acquire)),
                has_active_downloads: AtomicBool::new(
                    arc.has_active_downloads.load(Ordering::Acquire),
                ),
                next_op_gen: AtomicU64::new(arc.next_op_gen.load(Ordering::Acquire)),
                latest_phase_gen: AtomicU64::new(arc.latest_phase_gen.load(Ordering::Acquire)),
                store_apply_active: AtomicBool::new(arc.store_apply_active.load(Ordering::Acquire)),
                throttle: Mutex::new(ProgressThrottle::new(0)),
                config_error: arc.config_error.clone(),
                #[cfg(not(target_arch = "wasm32"))]
                platform_completion_guard: Mutex::new(None),
                #[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
                slot_manager: arc.slot_manager.clone(),
                state: Mutex::new(EngineState {
                    available: st.available.clone(),
                    staged: st.staged.clone(),
                    active_downloads: HashMap::new(),
                    active_slot: st.active_slot.clone(),
                    ota_version: st.ota_version.clone(),
                    native_identity: st.native_identity.clone(),
                    error_message: st.error_message.clone(),
                }),
            }
        });
        inner.data_dir = Some(dir);
        let inner = Arc::new(inner);
        Self::attach_completion_hook(&inner);
        Self { inner }
    }

    /// Sets the independent [`NativeReleaseIdentity`] used when evaluating native updates and
    /// selecting native `.nvdelta` patches.
    #[must_use]
    pub fn with_native_identity(self, identity: NativeReleaseIdentity) -> Self {
        {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            st.active_slot.native_version = identity.native_version.clone();
            if st.active_slot.slot_name == "embedded" {
                st.active_slot.version = identity.native_version.clone();
            }
            st.native_identity = identity;
        }
        self
    }

    /// Returns a snapshot of the current independent [`NativeReleaseIdentity`].
    #[must_use]
    pub fn native_identity(&self) -> NativeReleaseIdentity {
        self.inner
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .native_identity
            .clone()
    }

    /// Borrows the underlying [`UpdaterRouter`].
    #[must_use]
    pub fn router(&self) -> &UpdaterRouter {
        &self.inner.router
    }

    /// Attaches an [`OtaSlotManager`] for persistent A/B slot resolution, `mark_healthy`, and
    /// `rollback`.
    #[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
    #[must_use]
    pub fn with_ota_slot_manager(self, manager: OtaSlotManager) -> Self {
        self.with_shared_ota_slot_manager(Arc::new(Mutex::new(manager)))
    }

    /// Attaches a shared `Arc<Mutex<OtaSlotManager>>` so `OtaSlotApplier` and
    /// `DirectUpdaterEngine` share one synchronized slot manager.
    #[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
    #[must_use]
    pub fn with_shared_ota_slot_manager(self, manager: Arc<Mutex<OtaSlotManager>>) -> Self {
        let (slot_info, ota_ver, native_id) = {
            let mgr = manager.lock().unwrap_or_else(|e| e.into_inner());
            let st = mgr.state();
            let prev_native_channel = self
                .inner
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .native_identity
                .channel
                .clone();
            let ota_ch = if !st.channel.is_empty() {
                Some(st.channel.clone())
            } else {
                None
            };
            (
                mgr.active_slot_info(),
                st.active_ota_version().map(str::to_owned),
                NativeReleaseIdentity {
                    app_id: st.app_id.clone(),
                    channel: if !prev_native_channel.is_empty() {
                        prev_native_channel
                    } else {
                        st.channel.clone()
                    },
                    ota_channel: ota_ch,
                    native_version: st.native_version.clone(),
                    native_sequence: st.native_sequence,
                    native_artifact_sha256: st.native_artifact_sha256.clone(),
                },
            )
        };
        let mut inner = Arc::try_unwrap(self.inner).unwrap_or_else(|arc| {
            let st = arc.state.lock().unwrap_or_else(|e| e.into_inner());
            EngineInner {
                router: Arc::clone(&arc.router),
                staging_dir: arc.staging_dir.clone(),
                data_dir: arc.data_dir.clone(),
                epoch: arc.epoch,
                phase: AtomicU8::new(arc.phase.load(Ordering::Acquire)),
                last_check_ms: AtomicU64::new(arc.last_check_ms.load(Ordering::Acquire)),
                has_checked: AtomicBool::new(arc.has_checked.load(Ordering::Acquire)),
                has_active_downloads: AtomicBool::new(
                    arc.has_active_downloads.load(Ordering::Acquire),
                ),
                next_op_gen: AtomicU64::new(arc.next_op_gen.load(Ordering::Acquire)),
                latest_phase_gen: AtomicU64::new(arc.latest_phase_gen.load(Ordering::Acquire)),
                store_apply_active: AtomicBool::new(arc.store_apply_active.load(Ordering::Acquire)),
                throttle: Mutex::new(ProgressThrottle::new(0)),
                config_error: arc.config_error.clone(),
                #[cfg(not(target_arch = "wasm32"))]
                platform_completion_guard: Mutex::new(None),
                slot_manager: None,
                state: Mutex::new(EngineState {
                    available: st.available.clone(),
                    staged: st.staged.clone(),
                    active_downloads: HashMap::new(),
                    active_slot: st.active_slot.clone(),
                    ota_version: st.ota_version.clone(),
                    native_identity: st.native_identity.clone(),
                    error_message: st.error_message.clone(),
                }),
            }
        });
        {
            let mut st = inner.state.lock().unwrap_or_else(|e| e.into_inner());
            st.active_slot = slot_info;
            st.ota_version = ota_ver;
            st.native_identity = native_id;
        }
        inner.slot_manager = Some(manager);
        let inner = Arc::new(inner);
        Self::attach_completion_hook(&inner);
        Self { inner }
    }

    /// Returns the current [`UpdatePhase`] lock-free with zero allocations.
    #[must_use]
    #[inline]
    pub fn current_phase(&self) -> UpdatePhase {
        UpdatePhase::try_from_u8(self.inner.phase.load(Ordering::Acquire))
            .unwrap_or(UpdatePhase::Idle)
    }

    /// Returns elapsed monotonic milliseconds since engine creation (zero allocations).
    #[must_use]
    #[inline]
    pub fn monotonic_ms(&self) -> u64 {
        u64::try_from(self.inner.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Returns `true` when an unforced check at `now_ms` falls within `MIN_CHECK_INTERVAL_MS`
    /// of the last completed check (zero allocations).
    #[must_use]
    #[inline]
    pub fn is_check_cooled_down(&self, now_ms: u64, force: bool) -> bool {
        if force || !self.inner.has_checked.load(Ordering::Acquire) {
            return false;
        }
        let prev = self.inner.last_check_ms.load(Ordering::Acquire);
        now_ms.saturating_sub(prev) < u64::from(MIN_CHECK_INTERVAL_MS)
    }

    /// Records the check completion timestamp at `now_ms` (zero allocations).
    #[inline]
    pub fn mark_checked_at(&self, now_ms: u64) {
        self.inner.last_check_ms.store(now_ms, Ordering::Release);
        self.inner.has_checked.store(true, Ordering::Release);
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
            let mut throttle = self
                .inner
                .throttle
                .lock()
                .unwrap_or_else(|e| e.into_inner());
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
        let st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        UpdateStateEvent {
            phase: self.current_phase(),
            origin: self.inner.router.origin(),
            active_slot: st.active_slot.clone(),
            available: st.available.clone(),
            error_message: st.error_message.clone(),
        }
    }

    pub(super) fn alloc_op_gen(&self) -> u64 {
        self.inner.next_op_gen.fetch_add(1, Ordering::AcqRel)
    }

    pub(super) fn set_phase_for_gen(
        &self,
        op_gen: u64,
        phase: UpdatePhase,
        error_message: Option<String>,
    ) {
        let mut cur = self.inner.latest_phase_gen.load(Ordering::Acquire);
        loop {
            if op_gen < cur {
                return;
            }
            match self.inner.latest_phase_gen.compare_exchange_weak(
                cur,
                op_gen,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(next) => cur = next,
            }
        }
        self.set_phase(phase, error_message);
    }

    pub(super) fn set_phase(&self, phase: UpdatePhase, error_message: Option<String>) {
        self.inner.phase.store(phase as u8, Ordering::Release);
        let event = {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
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
                origin: self.inner.router.origin(),
                active_slot: st.active_slot.clone(),
                available: st.available.clone(),
                error_message: st.error_message.clone(),
            }
        };
        let _ = push_updater_update_state_changed(event);
    }

    #[cfg(target_arch = "wasm32")]
    fn attach_completion_hook(_inner: &Arc<EngineInner>) {}

    #[cfg(not(target_arch = "wasm32"))]
    fn attach_completion_hook(inner: &Arc<EngineInner>) {
        let weak = Arc::downgrade(inner);
        let guard = crate::native::bridge::register_platform_completion_listener(Arc::new(
            move |rec| {
                let Some(strong) = weak.upgrade() else {
                    return false;
                };
                DirectUpdaterEngine { inner: strong }.handle_platform_completion(rec)
            },
        ));
        *inner
            .platform_completion_guard
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(guard);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn handle_platform_completion(
        &self,
        rec: &crate::native::bridge::PlatformCompletionRecord,
    ) -> bool {
        let was_active = self.inner.store_apply_active.swap(false, Ordering::AcqRel);
        if !was_active && self.current_phase() != UpdatePhase::Applying {
            return false;
        }
        let (next_phase, next_msg) = match rec.status {
            crate::native::bridge::NV_UPDATER_PLATFORM_COMPLETION_OK => {
                let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
                st.available = None;
                (UpdatePhase::UpToDate, None)
            }
            crate::native::bridge::NV_UPDATER_PLATFORM_COMPLETION_CANCELLED => {
                (UpdatePhase::Idle, rec.error_message.clone())
            }
            _ => (UpdatePhase::Failed, rec.error_message.clone()),
        };
        self.set_phase(next_phase, next_msg);
        true
    }

    pub(super) fn map_result<T>(res: Result<T, UpdaterError>) -> Result<T, NvModStatus> {
        res.map_err(|e| updater_error_to_status(&e))
    }
}
