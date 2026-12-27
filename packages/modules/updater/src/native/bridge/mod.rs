//! Sound, deadlock-free global registration for OS platform store/signature bridges
//! ([`UpdatePlatformBridge`] / [`NvUpdatePlatformBridge`] and safe [`PlatformBridgeHandler`]),
//! store cache invalidation hooks, throttled progress reporting, and terminal completion reporting.

mod c_api;

use core::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(feature = "cabi")]
use std::sync::{Mutex, OnceLock};
use std::sync::{Arc, RwLock};

use crate::error::UpdaterError;
use crate::native::swap::UpdatePlatformBridge;
use crate::spec::{
    ActiveSlotInfo, ApplyMode, InstallOrigin, UpdateKind, UpdatePhase,
};
use crate::spi::{ApplyOutcome, StagedPayload, UpdateApplier};

pub use c_api::{
    NV_UPDATER_PLATFORM_COMPLETION_CANCELLED, NV_UPDATER_PLATFORM_COMPLETION_FAILED,
    NV_UPDATER_PLATFORM_COMPLETION_OK, PlatformCompletionListenerFn,
    PlatformCompletionListenerGuard, PlatformCompletionRecord, last_platform_completion,
    platform_completion_seq, platform_completion_snapshot, register_platform_completion_listener,
    report_platform_completion,
};
#[cfg(feature = "cabi")]
pub use c_api::{
    nv_updater_check_store_update, nv_updater_check_store_update_ex,
    nv_updater_detect_install_origin, nv_updater_invalidate_store_cache,
    nv_updater_present_store_sheet, nv_updater_register_platform_bridge,
    nv_updater_register_platform_bridge_with_destructor,
    nv_updater_register_store_cache_invalidator, nv_updater_report_platform_completion,
    nv_updater_report_platform_progress, nv_updater_unregister_platform_bridge,
    nv_updater_unregister_platform_bridge_gen, nv_updater_verify_os_signature,
};

/// C-ABI alias for [`UpdatePlatformBridge`].
pub type NvUpdatePlatformBridge = UpdatePlatformBridge;

/// Optional C-ABI callback invalidating a platform store leaf's version lookup cache.
pub type StoreCacheInvalidateFn = unsafe extern "C" fn(ctx: *mut c_void);

/// Safe Rust trait for registering an owned platform bridge without raw pointers or `unsafe`.
pub trait PlatformBridgeHandler: Send + Sync {
    /// Probes the platform store for an update (`Ok(true)` = available, `Ok(false)` = none).
    fn check_store_update(&self) -> Result<bool, UpdaterError> {
        Err(UpdaterError::Unsupported(
            "platform bridge does not implement check_store_update".into(),
        ))
    }

    /// Invalidates any cached store lookup result prior to a forced check.
    fn invalidate_store_cache(&self) {}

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

#[derive(Clone, Copy)]
pub(super) struct RawCacheInvalidator {
    pub ctx: *mut c_void,
    pub invalidate: StoreCacheInvalidateFn,
}
// SAFETY: Registered C callback and context pointer follow the same thread-safety contract as `UpdatePlatformBridge`.
unsafe impl Send for RawCacheInvalidator {}
// SAFETY: Same thread-safety contract as `Send` above.
unsafe impl Sync for RawCacheInvalidator {}

static NEXT_BRIDGE_GEN: AtomicU64 = AtomicU64::new(1);
static PLATFORM_BRIDGE: RwLock<Option<Arc<RegisteredBridge>>> = RwLock::new(None);
pub(super) static STORE_CACHE_INVALIDATOR: RwLock<Option<RawCacheInvalidator>> = RwLock::new(None);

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

/// Registers an OS-native raw [`NvUpdatePlatformBridge`] vtable, returning its monotonic
/// generation ID (`>= 1`).
///
/// # Safety
/// - Every non-`None` function pointer in `bridge` must be safe to invoke concurrently from any
///   thread with `bridge.ctx` until unregistered and all in-flight calls have returned.
/// - `bridge.ctx` must remain valid for the entire duration of every in-flight callback.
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

/// Unregisters the active platform bridge ONLY if its generation matches `generation`.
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

/// Unconditionally clears any registered platform bridge and store cache invalidator.
pub fn unregister_platform_bridge() {
    let old = {
        let mut guard = PLATFORM_BRIDGE.write().unwrap_or_else(|e| e.into_inner());
        guard.take()
    };
    *STORE_CACHE_INVALIDATOR
        .write()
        .unwrap_or_else(|e| e.into_inner()) = None;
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

/// Invalidates any platform store leaf lookup cache (used before forced update checks).
pub fn platform_bridge_invalidate_store_cache() {
    if let Some(bridge) = clone_active_bridge()
        && let BridgeBackend::Owned(ref handler) = bridge.backend
    {
        handler.invalidate_store_cache();
    }
    let inv = *STORE_CACHE_INVALIDATOR
        .read()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(raw) = inv {
        // SAFETY: Registered thread-safe C callback invoked outside the registry lock.
        unsafe {
            (raw.invalidate)(raw.ctx);
        }
    }
}

/// Queries the registered platform bridge for a store update, invalidating any platform store
/// cache first when `force == true`.
pub fn platform_bridge_check_store_update_with_force(force: bool) -> Result<bool, UpdaterError> {
    if force {
        platform_bridge_invalidate_store_cache();
    }
    platform_bridge_check_store_update()
}

/// Queries the registered platform bridge for a store update (`Ok(true)` = available).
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
            // SAFETY: Caller registered a valid thread-safe callback + `ctx`.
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
            // SAFETY: Caller registered a valid thread-safe callback + `ctx`.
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
            // SAFETY: Valid UTF-8 slice for the duration of the synchronous call.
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

#[cfg(feature = "cabi")]
pub(super) fn progress_throttle_state() -> &'static Mutex<(String, crate::direct::ProgressThrottle)> {
    static THROTTLE: OnceLock<Mutex<(String, crate::direct::ProgressThrottle)>> = OnceLock::new();
    THROTTLE.get_or_init(|| Mutex::new((String::new(), crate::direct::ProgressThrottle::new(0))))
}
