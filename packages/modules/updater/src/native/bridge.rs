//! Thread-safe global C ABI registration for thin platform store/signature leaves
//! ([`UpdatePlatformBridge`]) and throttled progress reporting into Rust `update_progress`.

use core::ffi::c_void;
use core::slice;
use std::path::Path;
use std::sync::{Mutex, OnceLock, RwLock};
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

#[derive(Clone, Copy)]
struct RegisteredBridge {
    ctx: *mut c_void,
    check_store_update: Option<unsafe extern "C" fn(ctx: *mut c_void) -> i32>,
    present_store_sheet: Option<unsafe extern "C" fn(ctx: *mut c_void) -> i32>,
    verify_os_signature:
        Option<unsafe extern "C" fn(ctx: *mut c_void, path_ptr: *const u8, path_len: usize) -> i32>,
}

// SAFETY: Registered native platform bridge callbacks and opaque context pointers are contractually
// thread-safe across FFI boundaries (matching `UpdatePlatformBridge` C ABI).
unsafe impl Send for RegisteredBridge {}
// SAFETY: Same thread-safety contract as `Send` above.
unsafe impl Sync for RegisteredBridge {}

static PLATFORM_BRIDGE: RwLock<Option<RegisteredBridge>> = RwLock::new(None);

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

/// Registers an OS-native [`UpdatePlatformBridge`] vtable for store updates and OS signature checks.
pub fn register_platform_bridge(bridge: UpdatePlatformBridge) {
    let entry = RegisteredBridge {
        ctx: bridge.ctx,
        check_store_update: bridge.check_store_update,
        present_store_sheet: bridge.present_store_sheet,
        verify_os_signature: bridge.verify_os_signature,
    };
    *PLATFORM_BRIDGE.write().unwrap_or_else(|e| e.into_inner()) = Some(entry);
}

/// Clears any registered [`UpdatePlatformBridge`].
pub fn unregister_platform_bridge() {
    *PLATFORM_BRIDGE.write().unwrap_or_else(|e| e.into_inner()) = None;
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
pub fn platform_bridge_check_store_update() -> Result<bool, UpdaterError> {
    let guard = PLATFORM_BRIDGE.read().unwrap_or_else(|e| e.into_inner());
    let Some(b) = *guard else {
        return Err(UpdaterError::Unsupported("no platform bridge registered".into()));
    };
    let Some(f) = b.check_store_update else {
        return Err(UpdaterError::Unsupported(
            "platform bridge does not implement check_store_update".into(),
        ));
    };
    // SAFETY: Caller registered a valid C callback and matching `ctx`; `guard` stays held so
    // `unregister_platform_bridge()` waits until this synchronous FFI call completes.
    let rc = unsafe { f(b.ctx) };
    drop(guard);
    if rc < 0 {
        Err(UpdaterError::Io(format!("platform store check failed ({rc})")))
    } else {
        Ok(rc > 0)
    }
}

/// Presents the native platform store update sheet via the registered bridge.
pub fn platform_bridge_present_store_sheet() -> Result<(), UpdaterError> {
    let guard = PLATFORM_BRIDGE.read().unwrap_or_else(|e| e.into_inner());
    let Some(b) = *guard else {
        return Err(UpdaterError::Unsupported("no platform bridge registered".into()));
    };
    let Some(f) = b.present_store_sheet else {
        return Err(UpdaterError::Unsupported(
            "platform bridge does not implement present_store_sheet".into(),
        ));
    };
    // SAFETY: Caller registered a valid C callback and matching `ctx`; `guard` stays held so
    // `unregister_platform_bridge()` waits until this synchronous FFI call completes.
    let rc = unsafe { f(b.ctx) };
    drop(guard);
    if rc == 0 {
        Ok(())
    } else {
        Err(UpdaterError::Io(format!("platform store sheet failed ({rc})")))
    }
}

/// Invokes the registered OS signature verifier (e.g. Windows Authenticode `WinVerifyTrust`) on `path`.
///
/// Returns `Ok(None)` when no platform verifier is registered.
pub fn platform_bridge_verify_os_signature(path: &Path) -> Result<Option<()>, UpdaterError> {
    let guard = PLATFORM_BRIDGE.read().unwrap_or_else(|e| e.into_inner());
    let Some(b) = *guard else {
        return Ok(None);
    };
    let Some(f) = b.verify_os_signature else {
        return Ok(None);
    };
    let path_utf8 = path.to_string_lossy();
    let bytes = path_utf8.as_bytes();
    // SAFETY: Valid UTF-8 slice for the duration of the synchronous FFI call; `guard` stays held
    // so `unregister_platform_bridge()` drains all in-flight calls before returning.
    let rc = unsafe { f(b.ctx, bytes.as_ptr(), bytes.len()) };
    drop(guard);
    if rc == 0 {
        Ok(Some(()))
    } else {
        Err(UpdaterError::InvalidSignature(format!(
            "OS signature verification rejected `{}` (status {rc})",
            path.display()
        )))
    }
}

/// [`UpdateApplier`] delegating [`UpdateKind::StoreNative`] updates to the registered
/// [`UpdatePlatformBridge`] (App Store, Google Play In-App Updates, Microsoft Store / MSIX).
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

/// C ABI entry point registering an OS leaf's [`UpdatePlatformBridge`] vtable.
///
/// # Safety
/// `bridge` must be a valid pointer to an initialized [`UpdatePlatformBridge`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_register_platform_bridge(
    bridge: *const UpdatePlatformBridge,
) -> i32 {
    if bridge.is_null() {
        return NvModStatus::InvalidArg as i32;
    }
    // SAFETY: Non-null caller-provided vtable copied by value into Rust global state.
    let copy = unsafe { core::ptr::read(bridge) };
    register_platform_bridge(copy);
    NvModStatus::Ok as i32
}

/// C ABI entry point clearing any registered [`UpdatePlatformBridge`].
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
