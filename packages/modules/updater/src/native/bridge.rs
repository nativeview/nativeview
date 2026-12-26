//! Sound, deadlock-free global registration for OS platform store/signature bridges
//! ([`UpdatePlatformBridge`] / [`NvUpdatePlatformBridge`] and safe [`PlatformBridgeHandler`])
//! plus throttled progress reporting into Rust `update_progress`.
//!
//! Registrations are reference-counted (`Arc<RegisteredBridge>`) with monotonic `u64` generation
//! IDs. Every foreign dispatch clones the `Arc` under the registry lock and **drops the lock
//! before invoking any foreign callback**, eliminating callback-reentrancy and UI-thread
//! deadlocks while deferring any `destroy_ctx` callback strictly until the last in-flight call
//! completes.

use core::ffi::c_void;
use core::slice;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Instant;

use nativeview_abi::NvModStatus;

use crate::direct::ProgressThrottle;
use crate::error::UpdaterError;
use crate::native::origin::detect_current_origin;
use crate::native::swap::UpdatePlatformBridge;
use crate::spec::{
    ActiveSlotInfo, ApplyMode, InstallOrigin, UpdateKind, UpdatePhase, UpdateProgress,
    push_updater_update_progress,
};
use crate::spi::{ApplyOutcome, StagedPayload, UpdateApplier};

/// C-ABI alias for [`UpdatePlatformBridge`].
pub type NvUpdatePlatformBridge = UpdatePlatformBridge;

/// Safe Rust trait for registering an owned platform bridge without raw pointers or `unsafe`.
pub trait PlatformBridgeHandler: Send + Sync {
    /// Probes the platform store for an update (`Ok(true)` = available, `Ok(false)` = none).
    fn check_store_update(&self) -> Result<bool, UpdaterError> {
        Err(UpdaterError::Unsupported(
            "platform bridge does not implement check_store_update".into(),
        ))
    }

    /// Presents the native platform store update UI sheet.
    fn present_store_sheet(&self) -> Result<(), UpdaterError> {
        Err(UpdaterError::Unsupported(
            "platform bridge does not implement present_store_sheet".into(),
        ))
    }

    /// Verifies OS-native code signature at `path`, returning `Ok(None)` if not implemented.
    fn verify_os_signature(&self, _path: &Path) -> Result<Option<()>, UpdaterError> {
        Ok(None)
    }
}

enum BridgeBackend {
    Raw {
        ctx: *mut c_void,
        check_store_update: Option<unsafe extern "C" fn(ctx: *mut c_void) -> i32>,
        present_store_sheet: Option<unsafe extern "C" fn(ctx: *mut c_void) -> i32>,
        verify_os_signature: Option<
            unsafe extern "C" fn(ctx: *mut c_void, path_ptr: *const u8, path_len: usize) -> i32,
        >,
        destroy_ctx: Option<unsafe extern "C" fn(ctx: *mut c_void)>,
    },
    Owned(Arc<dyn PlatformBridgeHandler>),
}

struct RegisteredBridge {
    generation: u64,
    backend: BridgeBackend,
}

impl Drop for RegisteredBridge {
    fn drop(&mut self) {
        if let BridgeBackend::Raw {
            ctx,
            destroy_ctx: Some(destroy),
            ..
        } = self.backend
        {
            // SAFETY: `RegisteredBridge` is owned by `Arc`; `Drop` runs strictly once after the
            // bridge has been unregistered/replaced AND the last in-flight foreign call finished.
            unsafe {
                destroy(ctx);
            }
        }
    }
}

// SAFETY: Registered native platform bridge callbacks, `destroy_ctx`, and opaque context pointers
// are contractually thread-safe across FFI boundaries (matching `UpdatePlatformBridge` C ABI).
unsafe impl Send for RegisteredBridge {}
// SAFETY: Same thread-safety contract as `Send` above.
unsafe impl Sync for RegisteredBridge {}

static NEXT_BRIDGE_GEN: AtomicU64 = AtomicU64::new(1);
static PLATFORM_BRIDGE: RwLock<Option<Arc<RegisteredBridge>>> = RwLock::new(None);

fn next_generation() -> u64 {
    NEXT_BRIDGE_GEN.fetch_add(1, Ordering::Relaxed)
}

fn clone_active_bridge() -> Option<Arc<RegisteredBridge>> {
    PLATFORM_BRIDGE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(Arc::clone)
}

/// RAII guard returned by [`register_owned_platform_bridge`] that unregisters only its own
/// generation when dropped.
#[derive(Debug)]
pub struct BridgeRegistrationGuard {
    generation: u64,
    active: bool,
}

impl BridgeRegistrationGuard {
    /// Returns the monotonic registration generation ID owned by this guard.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Explicitly unregisters this guard's bridge if it is still the active registration.
    pub fn unregister(mut self) -> bool {
        self.active = false;
        unregister_platform_bridge_gen(self.generation)
    }
}

impl Drop for BridgeRegistrationGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = unregister_platform_bridge_gen(self.generation);
        }
    }
}

fn progress_epoch() -> &'static Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now)
}

struct PlatformProgressState {
    last_update_id: String,
    throttle: ProgressThrottle,
}

fn platform_progress_throttle() -> &'static Mutex<PlatformProgressState> {
    static THROTTLE: OnceLock<Mutex<PlatformProgressState>> = OnceLock::new();
    THROTTLE.get_or_init(|| {
        Mutex::new(PlatformProgressState {
            last_update_id: String::new(),
            throttle: ProgressThrottle::new(0),
        })
    })
}

/// Registers an OS-native raw [`NvUpdatePlatformBridge`] vtable, returning its monotonic
/// generation ID (`>= 1`).
///
/// # Safety
/// - Every non-`None` function pointer in `bridge` must be safe to invoke concurrently from any
///   thread with `bridge.ctx` until unregistered and all in-flight calls have returned.
/// - `bridge.ctx` must remain valid for the entire duration of every in-flight callback (use
///   [`register_platform_bridge_with_destructor`] to tie `ctx` cleanup to the final `Arc` drop).
pub unsafe fn register_platform_bridge(bridge: NvUpdatePlatformBridge) -> u64 {
    // SAFETY: Caller upholds the safety contract of `register_platform_bridge`.
    unsafe { register_platform_bridge_with_destructor(bridge, None) }
}

/// Registers a raw [`NvUpdatePlatformBridge`] vtable together with an optional `destroy_ctx`
/// destructor invoked strictly after unregistration AND completion of the last in-flight call.
///
/// # Safety
/// - Same thread-safety and pointer-validity requirements as [`register_platform_bridge`].
/// - If `destroy_ctx` is `Some(f)`, `f(bridge.ctx)` must be safe to call exactly once from any
///   thread when the last `Arc` reference to this registration drops.
pub unsafe fn register_platform_bridge_with_destructor(
    bridge: NvUpdatePlatformBridge,
    destroy_ctx: Option<unsafe extern "C" fn(ctx: *mut c_void)>,
) -> u64 {
    let generation = next_generation();
    let entry = Arc::new(RegisteredBridge {
        generation,
        backend: BridgeBackend::Raw {
            ctx: bridge.ctx,
            check_store_update: bridge.check_store_update,
            present_store_sheet: bridge.present_store_sheet,
            verify_os_signature: bridge.verify_os_signature,
            destroy_ctx,
        },
    });
    let old = {
        let mut guard = PLATFORM_BRIDGE.write().unwrap_or_else(|e| e.into_inner());
        guard.replace(entry)
    };
    // Drop any previous registration outside the registry lock so `destroy_ctx` never re-enters
    // while holding `PLATFORM_BRIDGE`.
    drop(old);
    generation
}

/// Safe owned Rust API registering a [`PlatformBridgeHandler`] and returning an RAII
/// [`BridgeRegistrationGuard`].
#[must_use]
pub fn register_owned_platform_bridge(
    handler: Arc<dyn PlatformBridgeHandler>,
) -> BridgeRegistrationGuard {
    let generation = next_generation();
    let entry = Arc::new(RegisteredBridge {
        generation,
        backend: BridgeBackend::Owned(handler),
    });
    let old = {
        let mut guard = PLATFORM_BRIDGE.write().unwrap_or_else(|e| e.into_inner());
        guard.replace(entry)
    };
    drop(old);
    BridgeRegistrationGuard {
        generation,
        active: true,
    }
}

/// Unregisters the active platform bridge ONLY if its generation matches `generation`, preventing an
/// older instance from removing a newer registration.
///
/// Returns `true` if the matching bridge was removed, `false` otherwise.
#[must_use]
pub fn unregister_platform_bridge_gen(generation: u64) -> bool {
    let removed = {
        let mut guard = PLATFORM_BRIDGE.write().unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().is_some_and(|b| b.generation == generation) {
            guard.take()
        } else {
            None
        }
    };
    let did_remove = removed.is_some();
    drop(removed);
    did_remove
}

/// Unconditionally clears any registered platform bridge.
pub fn unregister_platform_bridge() {
    let old = {
        let mut guard = PLATFORM_BRIDGE.write().unwrap_or_else(|e| e.into_inner());
        guard.take()
    };
    drop(old);
}

/// Returns `true` when a platform bridge is currently registered.
#[must_use]
pub fn has_platform_bridge() -> bool {
    PLATFORM_BRIDGE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .is_some()
}

/// Queries the registered platform bridge for a store update (`Ok(true)` = available).
///
/// Clones the bridge `Arc` and releases the registry lock before invoking any callback.
pub fn platform_bridge_check_store_update() -> Result<bool, UpdaterError> {
    let Some(bridge) = clone_active_bridge() else {
        return Err(UpdaterError::Unsupported("no platform bridge registered".into()));
    };
    match &bridge.backend {
        BridgeBackend::Owned(handler) => handler.check_store_update(),
        BridgeBackend::Raw {
            ctx,
            check_store_update,
            ..
        } => {
            let Some(f) = *check_store_update else {
                return Err(UpdaterError::Unsupported(
                    "platform bridge does not implement check_store_update".into(),
                ));
            };
            // SAFETY: Caller registered a valid thread-safe callback + `ctx`; `bridge` `Arc` keeps
            // `ctx` alive (deferring `destroy_ctx`) until this call returns.
            let rc = unsafe { f(*ctx) };
            if rc < 0 {
                Err(UpdaterError::Io(format!("platform store check failed ({rc})")))
            } else {
                Ok(rc > 0)
            }
        }
    }
}

/// Presents the native platform store update sheet via the registered bridge.
///
/// Clones the bridge `Arc` and releases the registry lock before invoking any callback.
pub fn platform_bridge_present_store_sheet() -> Result<(), UpdaterError> {
    let Some(bridge) = clone_active_bridge() else {
        return Err(UpdaterError::Unsupported("no platform bridge registered".into()));
    };
    match &bridge.backend {
        BridgeBackend::Owned(handler) => handler.present_store_sheet(),
        BridgeBackend::Raw {
            ctx,
            present_store_sheet,
            ..
        } => {
            let Some(f) = *present_store_sheet else {
                return Err(UpdaterError::Unsupported(
                    "platform bridge does not implement present_store_sheet".into(),
                ));
            };
            // SAFETY: Caller registered a valid thread-safe callback + `ctx`; `bridge` `Arc` keeps
            // `ctx` alive (deferring `destroy_ctx`) until this call returns.
            let rc = unsafe { f(*ctx) };
            if rc == 0 {
                Ok(())
            } else {
                Err(UpdaterError::Io(format!("platform store sheet failed ({rc})")))
            }
        }
    }
}

/// Invokes the registered OS signature verifier (e.g. Windows Authenticode `WinVerifyTrust`) on `path`.
///
/// Returns `Ok(None)` when no platform verifier is registered.
pub fn platform_bridge_verify_os_signature(path: &Path) -> Result<Option<()>, UpdaterError> {
    let Some(bridge) = clone_active_bridge() else {
        return Ok(None);
    };
    match &bridge.backend {
        BridgeBackend::Owned(handler) => handler.verify_os_signature(path),
        BridgeBackend::Raw {
            ctx,
            verify_os_signature,
            ..
        } => {
            let Some(f) = *verify_os_signature else {
                return Ok(None);
            };
            let path_utf8 = path.to_string_lossy();
            let bytes = path_utf8.as_bytes();
            // SAFETY: Valid UTF-8 slice for the duration of the synchronous call; `bridge` `Arc`
            // keeps `ctx` alive (deferring `destroy_ctx`) until this call returns.
            let rc = unsafe { f(*ctx, bytes.as_ptr(), bytes.len()) };
            if rc == 0 {
                Ok(Some(()))
            } else {
                Err(UpdaterError::InvalidSignature(format!(
                    "OS signature verification rejected `{}` (status {rc})",
                    path.display()
                )))
            }
        }
    }
}

/// [`UpdateApplier`] delegating [`UpdateKind::StoreNative`] updates to the registered
/// platform bridge (App Store, Google Play In-App Updates, Microsoft Store / MSIX).
#[derive(Debug, Default, Clone, Copy)]
pub struct PlatformBridgeApplier;

impl UpdateApplier for PlatformBridgeApplier {
    fn id(&self) -> &str {
        "platform-bridge-store"
    }

    fn can_apply(&self, kind: UpdateKind, origin: InstallOrigin) -> bool {
        kind == UpdateKind::StoreNative
            && matches!(
                origin,
                InstallOrigin::IosAppStore
                    | InstallOrigin::MacAppStore
                    | InstallOrigin::GooglePlay
                    | InstallOrigin::MicrosoftStore
                    | InstallOrigin::MsixSideload
            )
    }

    fn preflight_verify(&self, _staged: &StagedPayload) -> Result<(), UpdaterError> {
        if has_platform_bridge() {
            Ok(())
        } else {
            Err(UpdaterError::Unsupported(
                "no platform store bridge registered".into(),
            ))
        }
    }

    fn apply(&self, _staged: &StagedPayload, _mode: ApplyMode) -> Result<ApplyOutcome, UpdaterError> {
        platform_bridge_present_store_sheet()?;
        Ok(ApplyOutcome {
            phase: UpdatePhase::Applying,
            active_slot: None,
            message: Some("platform store update flow triggered".into()),
        })
    }

    fn confirm_healthy(&self) -> Result<ActiveSlotInfo, UpdaterError> {
        Err(UpdaterError::Unsupported(
            "store-managed updates do not track OTA slots".into(),
        ))
    }

    fn reconcile_on_boot(&self) -> Result<Option<ActiveSlotInfo>, UpdaterError> {
        Ok(None)
    }
}

/// C ABI entry point registering an OS leaf's [`NvUpdatePlatformBridge`] vtable, returning a
/// monotonic generation ID (`>= 1`) or `0` on null pointer.
///
/// # Safety
/// `bridge` must be a valid pointer to an initialized [`NvUpdatePlatformBridge`] whose callbacks
/// and `ctx` uphold the thread-safety and lifetime contract of [`register_platform_bridge`].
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
/// Returns a monotonic generation ID (`>= 1`) or `0` on null `bridge`.
///
/// # Safety
/// Same safety contract as [`register_platform_bridge_with_destructor`].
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

/// C ABI entry point unregistering the active platform bridge only if its generation matches
/// `generation`.
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_unregister_platform_bridge_gen(generation: u64) -> bool {
    unregister_platform_bridge_gen(generation)
}

/// C ABI entry point unconditionally clearing any registered platform bridge.
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_unregister_platform_bridge() -> i32 {
    unregister_platform_bridge();
    NvModStatus::Ok as i32
}

/// C ABI entry point returning the detected [`InstallOrigin`] discriminant (`u8`).
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_detect_install_origin() -> u8 {
    detect_current_origin() as u8
}

/// C ABI entry point probing the registered platform store (`0` = none, `1` = available, `< 0` = error).
#[unsafe(no_mangle)]
pub extern "C" fn nv_updater_check_store_update() -> i32 {
    match platform_bridge_check_store_update() {
        Ok(true) => 1,
        Ok(false) => 0,
        Err(UpdaterError::Unsupported(_)) => NvModStatus::Unsupported as i32,
        Err(_) => NvModStatus::IoError as i32,
    }
}

/// C ABI entry point presenting the registered platform store update sheet (`0` = ok, `< 0` = error).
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

/// C ABI entry point streaming download progress from a native store leaf (e.g. Google Play
/// `InstallStateUpdatedListener`) through [`ProgressThrottle`] into `update_progress`.
///
/// # Safety
/// When `update_id_len > 0`, `update_id_ptr` must point to `update_id_len` valid UTF-8 bytes.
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
        let mut state = platform_progress_throttle()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if state.last_update_id != update_id
            || bytes_downloaded < state.throttle.last_emit_bytes()
        {
            state.last_update_id.clear();
            state.last_update_id.push_str(update_id);
            state.throttle.reset(0);
        }
        state.throttle.should_emit_at(now_ms, bytes_downloaded, force)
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
