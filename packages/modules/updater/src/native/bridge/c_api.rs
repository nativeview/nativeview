//! C ABI entry points for platform store/signature bridge registration, forced-check cache
//! invalidation, throttled download progress, and terminal completion reporting + live
//! `DirectUpdaterEngine` completion listener dispatch.

#[cfg(feature = "cabi")]
use core::ffi::c_void;
#[cfg(feature = "cabi")]
use core::slice;
#[cfg(feature = "cabi")]
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
#[cfg(feature = "cabi")]
use std::time::Instant;

#[cfg(feature = "cabi")]
use nativeview_abi::NvModStatus;

#[cfg(feature = "cabi")]
use crate::error::UpdaterError;
use crate::native::origin::detect_current_origin;
#[cfg(feature = "cabi")]
use crate::spec::{UpdateProgress, push_updater_update_progress};
use crate::spec::{
    ActiveSlotInfo, UpdatePhase, UpdateStateEvent, push_updater_update_state_changed,
};

#[cfg(feature = "cabi")]
use super::{
    NvUpdatePlatformBridge, RawCacheInvalidator, STORE_CACHE_INVALIDATOR, StoreCacheInvalidateFn,
    platform_bridge_check_store_update_with_force, platform_bridge_invalidate_store_cache,
    platform_bridge_present_store_sheet, platform_bridge_verify_os_signature,
    progress_throttle_state, register_platform_bridge, register_platform_bridge_with_destructor,
    unregister_platform_bridge, unregister_platform_bridge_gen,
};

/// Terminal status code for platform store completion: install succeeded.
pub const NV_UPDATER_PLATFORM_COMPLETION_OK: i32 = 0;
/// Terminal status code for platform store completion: user/host cancelled.
pub const NV_UPDATER_PLATFORM_COMPLETION_CANCELLED: i32 = 1;
/// Terminal status code for platform store completion: install failed.
pub const NV_UPDATER_PLATFORM_COMPLETION_FAILED: i32 = -1;

/// Latest terminal completion reported by a platform store leaf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformCompletionRecord {
    /// Update identifier reported by the platform leaf (e.g. `"ms-store"`, `"msix"`).
    pub update_id: String,
    /// Terminal completion status (`OK`, `CANCELLED`, or `< 0` failure).
    pub status: i32,
    /// Resulting updater lifecycle phase (`Idle` or `Failed`).
    pub phase: UpdatePhase,
    /// Optional diagnostic message from the platform leaf.
    pub error_message: Option<String>,
}

/// Callback invoked when a platform store leaf reports a terminal completion; returns `true`
/// if the listener consumed the event and emitted its own `UpdateStateEvent`.
pub type PlatformCompletionListenerFn =
    Arc<dyn Fn(&PlatformCompletionRecord) -> bool + Send + Sync>;

static PLATFORM_COMPLETION_SEQ: AtomicU64 = AtomicU64::new(0);
static NEXT_LISTENER_ID: AtomicU64 = AtomicU64::new(1);
static LAST_PLATFORM_COMPLETION: OnceLock<Mutex<Option<(u64, PlatformCompletionRecord)>>> =
    OnceLock::new();
static PLATFORM_COMPLETION_LISTENERS: OnceLock<
    Mutex<Vec<(u64, PlatformCompletionListenerFn)>>,
> = OnceLock::new();

/// RAII guard unregistering a [`DirectUpdaterEngine`](crate::DirectUpdaterEngine) platform
/// completion listener when dropped.
pub struct PlatformCompletionListenerGuard {
    id: u64,
}

impl Drop for PlatformCompletionListenerGuard {
    fn drop(&mut self) {
        if let Some(listeners) = PLATFORM_COMPLETION_LISTENERS.get() {
            listeners
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|(lid, _)| *lid != self.id);
        }
    }
}

/// Registers a process-global listener invoked whenever [`report_platform_completion`] fires.
#[must_use]
pub fn register_platform_completion_listener(
    listener: PlatformCompletionListenerFn,
) -> PlatformCompletionListenerGuard {
    let id = NEXT_LISTENER_ID.fetch_add(1, Ordering::Relaxed);
    PLATFORM_COMPLETION_LISTENERS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((id, listener));
    PlatformCompletionListenerGuard { id }
}

/// Returns the monotonic sequence number of the latest terminal platform completion.
#[must_use]
pub fn platform_completion_seq() -> u64 {
    PLATFORM_COMPLETION_SEQ.load(Ordering::Acquire)
}

/// Returns `(seq, latest_record)` for synchronous completion-latch checks during `apply_sync`.
#[must_use]
pub fn platform_completion_snapshot() -> (u64, Option<PlatformCompletionRecord>) {
    let guard = LAST_PLATFORM_COMPLETION
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    match guard.as_ref() {
        Some((seq, rec)) => (*seq, Some(rec.clone())),
        None => (PLATFORM_COMPLETION_SEQ.load(Ordering::Acquire), None),
    }
}

/// Returns the most recent terminal platform completion record reported via
/// [`report_platform_completion`], if any.
#[must_use]
pub fn last_platform_completion() -> Option<PlatformCompletionRecord> {
    platform_completion_snapshot().1
}

/// Records a terminal platform store completion and notifies every attached
/// [`DirectUpdaterEngine`](crate::DirectUpdaterEngine) listener (falling back to a standalone
/// `update_state_changed` event if no live engine consumed the completion).
pub fn report_platform_completion(
    update_id: &str,
    status: i32,
    error_msg: Option<String>,
) -> PlatformCompletionRecord {
    let (phase, msg) = match status {
        NV_UPDATER_PLATFORM_COMPLETION_OK => (UpdatePhase::Idle, None),
        NV_UPDATER_PLATFORM_COMPLETION_CANCELLED => (
            UpdatePhase::Idle,
            Some(error_msg.unwrap_or_else(|| "platform store update cancelled".to_owned())),
        ),
        _ => (
            UpdatePhase::Failed,
            Some(error_msg.unwrap_or_else(|| format!("platform store update failed ({status})"))),
        ),
    };
    let rec = PlatformCompletionRecord {
        update_id: update_id.to_owned(),
        status,
        phase,
        error_message: msg.clone(),
    };
    let seq = PLATFORM_COMPLETION_SEQ.fetch_add(1, Ordering::AcqRel) + 1;
    *LAST_PLATFORM_COMPLETION
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some((seq, rec.clone()));

    let hooks: Vec<PlatformCompletionListenerFn> = PLATFORM_COMPLETION_LISTENERS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(_, f)| Arc::clone(f))
        .collect();
    let mut handled_by_engine = false;
    for hook in hooks {
        if hook(&rec) {
            handled_by_engine = true;
        }
    }
    if !handled_by_engine {
        let _ = push_updater_update_state_changed(UpdateStateEvent {
            phase,
            origin: detect_current_origin(),
            active_slot: ActiveSlotInfo {
                slot_name: "embedded".to_owned(),
                version: String::new(),
                sequence: 0,
                healthy: true,
                boot_attempts: 0,
                pending_slot: None,
                native_version: String::new(),
            },
            available: None,
            error_message: msg,
        });
    }
    rec
}

#[cfg(feature = "cabi")]
fn progress_epoch() -> &'static Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now)
}

/// C ABI entry point registering an OS leaf's [`NvUpdatePlatformBridge`] vtable, returning a
/// monotonic generation ID (`>= 1`) or `0` on null pointer.
///
/// # Safety
/// `bridge` must be a valid pointer to an initialized [`NvUpdatePlatformBridge`].
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_register_platform_bridge(
    bridge: *const NvUpdatePlatformBridge,
) -> u64 {
    if bridge.is_null() {
        return 0;
    }
    // SAFETY: Non-null caller-provided vtable copied by value into Rust global state.
    let copy = unsafe { core::ptr::read(bridge) };
    // SAFETY: Caller upholds the `register_platform_bridge` C-ABI contract.
    unsafe { register_platform_bridge(copy) }
}

/// C ABI entry point registering an OS leaf's [`NvUpdatePlatformBridge`] vtable with a
/// `destroy_ctx` destructor invoked strictly after the last in-flight call finishes.
///
/// # Safety
/// Same safety contract as [`register_platform_bridge_with_destructor`].
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_register_platform_bridge_with_destructor(
    bridge: *const NvUpdatePlatformBridge,
    destroy_ctx: Option<unsafe extern "C" fn(ctx: *mut c_void)>,
) -> u64 {
    if bridge.is_null() {
        return 0;
    }
    // SAFETY: Non-null caller-provided vtable copied by value.
    let copy = unsafe { core::ptr::read(bridge) };
    // SAFETY: Caller upholds `register_platform_bridge_with_destructor`.
    unsafe { register_platform_bridge_with_destructor(copy, destroy_ctx) }
}

/// C ABI entry point unregistering the active platform bridge only if its generation matches.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_unregister_platform_bridge_gen(generation: u64) -> bool {
    unregister_platform_bridge_gen(generation)
}

/// C ABI entry point unconditionally clearing any registered platform bridge.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_unregister_platform_bridge() -> i32 {
    unregister_platform_bridge();
    NvModStatus::Ok as i32
}

/// C ABI entry point returning the detected [`InstallOrigin`](crate::spec::InstallOrigin) discriminant (`u8`).
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_detect_install_origin() -> u8 {
    detect_current_origin() as u8
}

/// C ABI entry point probing the registered platform store (`0` = none, `1` = available, `< 0` = error).
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_check_store_update() -> i32 {
    nv_updater_check_store_update_ex(0)
}

/// C ABI entry point probing the registered platform store with optional forced cache invalidation.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_check_store_update_ex(force_refresh: u8) -> i32 {
    match platform_bridge_check_store_update_with_force(force_refresh != 0) {
        Ok(true) => 1,
        Ok(false) => 0,
        Err(UpdaterError::Unsupported(_)) => NvModStatus::Unsupported as i32,
        Err(_) => NvModStatus::IoError as i32,
    }
}

/// C ABI entry point invoking any registered platform store cache invalidation hook.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_invalidate_store_cache() -> i32 {
    platform_bridge_invalidate_store_cache();
    NvModStatus::Ok as i32
}

/// C ABI entry point registering (or clearing with `None`) a store lookup cache invalidator.
///
/// # Safety
/// If `invalidate` is `Some(f)`, `f(ctx)` must be safe to call from any thread until cleared.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_register_store_cache_invalidator(
    ctx: *mut c_void,
    invalidate: Option<StoreCacheInvalidateFn>,
) -> i32 {
    let mut guard = STORE_CACHE_INVALIDATOR
        .write()
        .unwrap_or_else(|e| e.into_inner());
    *guard = invalidate.map(|f| RawCacheInvalidator { ctx, invalidate: f });
    NvModStatus::Ok as i32
}

/// C ABI entry point presenting the registered platform store update sheet (`0` = ok, `< 0` = error).
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_present_store_sheet() -> i32 {
    match platform_bridge_present_store_sheet() {
        Ok(()) => NvModStatus::Ok as i32,
        Err(UpdaterError::Unsupported(_)) => NvModStatus::Unsupported as i32,
        Err(_) => NvModStatus::IoError as i32,
    }
}

/// C ABI entry point verifying an OS-native signature at `path_ptr..path_len` (`0` = ok, `< 0` = error).
///
/// # Safety
/// When `path_len > 0`, `path_ptr` must point to `path_len` readable UTF-8 bytes.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_verify_os_signature(
    path_ptr: *const u8,
    path_len: usize,
) -> i32 {
    if path_len == 0 || path_ptr.is_null() {
        return NvModStatus::InvalidArg as i32;
    }
    // SAFETY: Caller guarantees `path_ptr..path_len` is valid for reads.
    let bytes = unsafe { slice::from_raw_parts(path_ptr, path_len) };
    let Ok(path_str) = core::str::from_utf8(bytes) else {
        return NvModStatus::InvalidArg as i32;
    };
    match platform_bridge_verify_os_signature(Path::new(path_str)) {
        Ok(Some(())) => NvModStatus::Ok as i32,
        Ok(None) => NvModStatus::Unsupported as i32,
        Err(_) => NvModStatus::PermissionDenied as i32,
    }
}

/// C ABI entry point streaming download progress from a native store leaf through
/// [`ProgressThrottle`](crate::direct::ProgressThrottle) into `update_progress`.
///
/// # Safety
/// When `update_id_len > 0`, `update_id_ptr` must point to `update_id_len` valid UTF-8 bytes.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_report_platform_progress(
    update_id_ptr: *const u8,
    update_id_len: usize,
    bytes_downloaded: u64,
    total_bytes: u64,
    has_total: u8,
    is_delta: u8,
) -> i32 {
    let update_id = if update_id_len == 0 {
        ""
    } else if update_id_ptr.is_null() {
        return NvModStatus::InvalidArg as i32;
    } else {
        // SAFETY: Caller guarantees `update_id_ptr..update_id_len` is readable UTF-8.
        let raw = unsafe { slice::from_raw_parts(update_id_ptr, update_id_len) };
        let Ok(s) = core::str::from_utf8(raw) else {
            return NvModStatus::InvalidArg as i32;
        };
        s
    };

    let now_ms = u64::try_from(progress_epoch().elapsed().as_millis()).unwrap_or(u64::MAX);
    let total = (has_total != 0).then_some(total_bytes);
    let force = total.is_some_and(|t| t > 0 && bytes_downloaded >= t);
    let emit = {
        let mut state = progress_throttle_state()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if state.0 != update_id || bytes_downloaded < state.1.last_emit_bytes() {
            state.0.clear();
            state.0.push_str(update_id);
            state.1.reset(0);
        }
        state.1.should_emit_at(now_ms, bytes_downloaded, force)
    };
    if emit {
        let _ = push_updater_update_progress(UpdateProgress {
            update_id: update_id.to_owned(),
            phase: UpdatePhase::Downloading,
            bytes_downloaded,
            total_bytes: total,
            is_delta: is_delta != 0,
        });
    }
    NvModStatus::Ok as i32
}

/// C ABI entry point reporting a terminal store update completion (`0` = ok, `1` = cancelled,
/// `< 0` = failed) with optional UTF-8 `error_msg`, updating live `DirectUpdaterEngine` instances
/// and emitting `update_state_changed`.
///
/// # Safety
/// Non-empty input byte slices must point to readable UTF-8 bytes for the call duration.
#[cfg(feature = "cabi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_report_platform_completion(
    update_id_ptr: *const u8,
    update_id_len: usize,
    status: i32,
    error_msg_ptr: *const u8,
    error_msg_len: usize,
) -> i32 {
    let update_id = if update_id_len == 0 {
        ""
    } else if update_id_ptr.is_null() {
        return NvModStatus::InvalidArg as i32;
    } else {
        // SAFETY: Caller guarantees `update_id_ptr..update_id_len` is valid UTF-8.
        let Ok(s) = core::str::from_utf8(unsafe { slice::from_raw_parts(update_id_ptr, update_id_len) }) else {
            return NvModStatus::InvalidArg as i32;
        };
        s
    };
    let error_msg = if error_msg_len == 0 {
        None
    } else if error_msg_ptr.is_null() {
        return NvModStatus::InvalidArg as i32;
    } else {
        // SAFETY: Caller guarantees `error_msg_ptr..error_msg_len` is valid UTF-8.
        let Ok(s) = core::str::from_utf8(unsafe { slice::from_raw_parts(error_msg_ptr, error_msg_len) }) else {
            return NvModStatus::InvalidArg as i32;
        };
        (!s.is_empty()).then(|| s.to_owned())
    };
    let _ = report_platform_completion(update_id, status, error_msg);
    NvModStatus::Ok as i32
}
