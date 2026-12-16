//! Panic-contained `nv_companion_*` C ABI exported for native OS Companion shells (Apple,
//! Android, Windows, Linux GTK4).
//!
//! Matching C header: `packages/framework/companion/include/nv/companion/api.h`.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

use nativeview_abi::{NvRuntimeHandle, NvRuntimeStatus, NvStrSlice};
use nativeview_engine::app::catch_unwind_into_slot;
use nv_runtime::SurfaceRuntimeRef;

use crate::controller::{CompanionConfig, CompanionController, CompanionError};

/// Opaque C ABI handle wrapping an [`Arc<CompanionController>`].
pub struct NvCompanionHandle {
    controller: Arc<CompanionController>,
}

thread_local! {
    static LAST_COMPANION_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

fn set_last_error(msg: impl Into<String>) {
    let s = msg.into();
    let _ = LAST_COMPANION_ERROR.try_with(|cell| {
        if let Ok(mut slot) = cell.try_borrow_mut() {
            *slot = s;
        }
    });
}

/// Records an error message in the calling thread's `LAST_COMPANION_ERROR` slot returned by
/// [`nv_companion_last_error`].
pub fn set_companion_last_error(msg: impl Into<String>) {
    set_last_error(msg);
}

#[inline]
fn companion_catch_unwind<T>(op: &'static str, fallback: T, f: impl FnOnce() -> T) -> T {
    catch_unwind_into_slot(&LAST_COMPANION_ERROR, op, fallback, f)
}

fn map_error_status(err: &CompanionError) -> NvRuntimeStatus {
    match err {
        CompanionError::Uri(_) | CompanionError::PrimaryNotAttached => NvRuntimeStatus::InvalidArg,
        CompanionError::NothingToReload => NvRuntimeStatus::NotFound,
        CompanionError::Runtime(e) => e.status(),
        CompanionError::Manifest(_) | CompanionError::GuestLoad(_) => NvRuntimeStatus::Io,
    }
}

unsafe fn borrow_handle<'a>(handle: *const NvCompanionHandle) -> Option<&'a NvCompanionHandle> {
    if handle.is_null() {
        return None;
    }
    // SAFETY: Caller passes a live handle created by `nv_companion_create` and not yet destroyed.
    Some(unsafe { &*handle })
}

/// Creates a new Companion controller handle.
///
/// # Safety
/// `data_root_utf8` must be a valid UTF-8 `NvStrSlice` when `data_root_utf8.len > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_companion_create(
    data_root_utf8: NvStrSlice,
    allow_local_dev: u32,
) -> *mut NvCompanionHandle {
    companion_catch_unwind("nv_companion_create", std::ptr::null_mut(), || {
        // SAFETY: Caller guarantees `data_root_utf8` is readable for `len` bytes.
        let root_str = match unsafe { data_root_utf8.as_str() } {
            Ok(s) => s,
            Err(_) => {
                set_last_error("data_root_utf8 is not valid UTF-8");
                return std::ptr::null_mut();
            }
        };
        let cfg = CompanionConfig {
            data_root: (!root_str.is_empty()).then(|| PathBuf::from(root_str)),
            allow_local_dev: allow_local_dev != 0,
            ..CompanionConfig::default()
        };
        let controller = CompanionController::new(cfg);
        Box::into_raw(Box::new(NvCompanionHandle { controller }))
    })
}

/// Destroys a handle created by [`nv_companion_create`] (null-safe).
///
/// # Safety
/// `companion` must be null or a live pointer returned by [`nv_companion_create`] not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_companion_destroy(companion: *mut NvCompanionHandle) {
    if companion.is_null() {
        return;
    }
    companion_catch_unwind("nv_companion_destroy", (), || {
        // SAFETY: `companion` was allocated by `Box::into_raw` in `nv_companion_create`.
        drop(unsafe { Box::from_raw(companion) });
    });
}

/// Attaches the primary host-owned `SurfaceRuntime` handle and mounts `CompanionLauncherApp`.
///
/// # Safety
/// `companion` must be a live [`NvCompanionHandle`] and `primary_runtime` must be a live
/// `NvRuntimeHandle` created by `NvRuntimeApi::create` on the calling owner thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_companion_attach_primary(
    companion: *mut NvCompanionHandle,
    primary_runtime: NvRuntimeHandle,
) -> i32 {
    companion_catch_unwind(
        "nv_companion_attach_primary",
        NvRuntimeStatus::Panic.as_i32(),
        || {
            // SAFETY: Validated non-null inside `borrow_handle`.
            let Some(h) = (unsafe { borrow_handle(companion) }) else {
                set_last_error("null NvCompanionHandle");
                return NvRuntimeStatus::InvalidArg.as_i32();
            };
            // SAFETY: Caller passes a live `NvRuntimeHandle` (or null, rejected here).
            let Some(rt_ref) = (unsafe { SurfaceRuntimeRef::from_raw_handle(primary_runtime) })
            else {
                set_last_error("null or destroyed primary NvRuntimeHandle");
                return NvRuntimeStatus::InvalidArg.as_i32();
            };
            match h.controller.attach_primary(rt_ref) {
                Ok(()) => NvRuntimeStatus::Ok.as_i32(),
                Err(e) => {
                    let status = map_error_status(&e);
                    set_last_error(e.to_string());
                    status.as_i32()
                }
            }
        },
    )
}

/// Attaches (or detaches when `dev_sheet_runtime` is null) the secondary host-owned Dev Sheet
/// `SurfaceRuntime` handle.
///
/// # Safety
/// `companion` must be a live [`NvCompanionHandle`]; if non-null, `dev_sheet_runtime` must be a
/// live `NvRuntimeHandle` on the calling owner thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_companion_attach_dev_sheet(
    companion: *mut NvCompanionHandle,
    dev_sheet_runtime: NvRuntimeHandle,
) -> i32 {
    companion_catch_unwind(
        "nv_companion_attach_dev_sheet",
        NvRuntimeStatus::Panic.as_i32(),
        || {
            // SAFETY: Validated non-null inside `borrow_handle`.
            let Some(h) = (unsafe { borrow_handle(companion) }) else {
                set_last_error("null NvCompanionHandle");
                return NvRuntimeStatus::InvalidArg.as_i32();
            };
            let rt_ref = if dev_sheet_runtime.is_null() {
                None
            } else {
                // SAFETY: Caller passes a live `NvRuntimeHandle`.
                let Some(r) = (unsafe { SurfaceRuntimeRef::from_raw_handle(dev_sheet_runtime) })
                else {
                    set_last_error("destroyed dev_sheet NvRuntimeHandle");
                    return NvRuntimeStatus::InvalidArg.as_i32();
                };
                Some(r)
            };
            match h.controller.attach_dev_sheet(rt_ref) {
                Ok(()) => NvRuntimeStatus::Ok.as_i32(),
                Err(e) => {
                    let status = map_error_status(&e);
                    set_last_error(e.to_string());
                    status.as_i32()
                }
            }
        },
    )
}

/// Routes a canonical Companion URI (`https://...`, `nv://open?url=...`, `nv://pair?...`,
/// `nv://home`) on the attached primary surface. Remote opens are accepted
/// asynchronously. Call `nv_companion_poll` on the owner thread to finish loading.
///
/// # Safety
/// `companion` must be a live [`NvCompanionHandle`] and `url_utf8` a readable UTF-8 slice.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_companion_open_url(
    companion: *mut NvCompanionHandle,
    url_utf8: NvStrSlice,
) -> i32 {
    companion_catch_unwind(
        "nv_companion_open_url",
        NvRuntimeStatus::Panic.as_i32(),
        || {
            // SAFETY: Validated non-null inside `borrow_handle`.
            let Some(h) = (unsafe { borrow_handle(companion) }) else {
                set_last_error("null NvCompanionHandle");
                return NvRuntimeStatus::InvalidArg.as_i32();
            };
            // SAFETY: Caller guarantees `url_utf8` is readable for `len` bytes.
            let url = match unsafe { url_utf8.as_str() } {
                Ok(s) => s,
                Err(_) => {
                    set_last_error("url_utf8 is not valid UTF-8");
                    return NvRuntimeStatus::InvalidArg.as_i32();
                }
            };
            match h.controller.open_url(url) {
                Ok(()) => NvRuntimeStatus::Ok.as_i32(),
                Err(e) => {
                    let status = map_error_status(&e);
                    set_last_error(e.to_string());
                    status.as_i32()
                }
            }
        },
    )
}

/// Detaches any active guest or paired session and returns the primary surface to the Launcher.
///
/// # Safety
/// `companion` must be a live [`NvCompanionHandle`] on the primary surface's owner thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_companion_go_home(companion: *mut NvCompanionHandle) -> i32 {
    companion_catch_unwind(
        "nv_companion_go_home",
        NvRuntimeStatus::Panic.as_i32(),
        || {
            // SAFETY: Validated non-null inside `borrow_handle`.
            let Some(h) = (unsafe { borrow_handle(companion) }) else {
                set_last_error("null NvCompanionHandle");
                return NvRuntimeStatus::InvalidArg.as_i32();
            };
            match h.controller.go_home() {
                Ok(()) => NvRuntimeStatus::Ok.as_i32(),
                Err(e) => {
                    let status = map_error_status(&e);
                    set_last_error(e.to_string());
                    status.as_i32()
                }
            }
        },
    )
}

/// Reloads the active WASM guest or reconnects the active `nv://pair` session.
///
/// # Safety
/// `companion` must be a live [`NvCompanionHandle`] on the primary surface's owner thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_companion_reload(companion: *mut NvCompanionHandle) -> i32 {
    companion_catch_unwind(
        "nv_companion_reload",
        NvRuntimeStatus::Panic.as_i32(),
        || {
            // SAFETY: Validated non-null inside `borrow_handle`.
            let Some(h) = (unsafe { borrow_handle(companion) }) else {
                set_last_error("null NvCompanionHandle");
                return NvRuntimeStatus::InvalidArg.as_i32();
            };
            match h.controller.reload() {
                Ok(()) => NvRuntimeStatus::Ok.as_i32(),
                Err(e) => {
                    let status = map_error_status(&e);
                    set_last_error(e.to_string());
                    status.as_i32()
                }
            }
        },
    )
}

/// Returns `1` when a WASM guest or `nv://pair` session is active (`0` on Launcher or null).
///
/// # Safety
/// `companion` must be null or a live [`NvCompanionHandle`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_companion_is_guest_active(
    companion: *const NvCompanionHandle,
) -> u32 {
    // Fast lock-free, zero-allocation path.
    if companion.is_null() {
        return 0;
    }
    // SAFETY: Caller passes a live handle created by `nv_companion_create`.
    let h = unsafe { &*companion };
    u32::from(h.controller.is_guest_active())
}

/// Drains queued UI-initiated navigation commands and syncs guest trap state on the owner thread.
/// Returns the number of commands executed (`>= 0`), or a negative `NvRuntimeStatus`.
///
/// # Safety
/// `companion` must be a live [`NvCompanionHandle`] on the primary surface's owner thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_companion_poll(companion: *mut NvCompanionHandle) -> i32 {
    companion_catch_unwind(
        "nv_companion_poll",
        NvRuntimeStatus::Panic.as_i32(),
        || {
            // SAFETY: Validated non-null inside `borrow_handle`.
            let Some(h) = (unsafe { borrow_handle(companion) }) else {
                set_last_error("null NvCompanionHandle");
                return NvRuntimeStatus::InvalidArg.as_i32();
            };
            let _ = h.controller.sync_trap_state();
            match h.controller.poll_commands() {
                Ok(n) => n.min(i32::MAX as usize) as i32,
                Err(e) => {
                    let status = map_error_status(&e);
                    set_last_error(e.to_string());
                    status.as_i32()
                }
            }
        },
    )
}

/// Registers (or clears when `callback` is null) a thread-safe host wake callback invoked when
/// background guest loads finish or UI commands are queued.
///
/// # Safety
/// `companion` must be a live [`NvCompanionHandle`]. When `callback` is non-null, `callback` and
/// `user_data` must remain valid until cleared via `nv_companion_set_wake_callback(companion, None, null)`
/// or `nv_companion_destroy(companion)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_companion_set_wake_callback(
    companion: *mut NvCompanionHandle,
    callback: Option<unsafe extern "C" fn(*mut core::ffi::c_void)>,
    user_data: *mut core::ffi::c_void,
) -> i32 {
    companion_catch_unwind(
        "nv_companion_set_wake_callback",
        NvRuntimeStatus::Panic.as_i32(),
        || {
            // SAFETY: Validated non-null inside `borrow_handle`.
            let Some(h) = (unsafe { borrow_handle(companion) }) else {
                set_last_error("null NvCompanionHandle");
                return NvRuntimeStatus::InvalidArg.as_i32();
            };
            let wrapped = callback.map(|cb| {
                let raw_data = user_data as usize;
                Arc::new(move || {
                    // SAFETY: Caller guarantees `cb` and `user_data` are thread-safe and live
                    // until cleared or destroyed.
                    unsafe { cb(raw_data as *mut core::ffi::c_void) };
                }) as Arc<dyn Fn() + Send + Sync>
            });
            h.controller.set_wake_callback(wrapped);
            NvRuntimeStatus::Ok.as_i32()
        },
    )
}

/// Copies the calling thread's last Companion error into `out_buf` (NUL-terminated) and returns
/// the full UTF-8 byte length.
///
/// # Safety
/// If `out_buf` is non-null and `cap > 0`, `out_buf` must be writable for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_companion_last_error(out_buf: *mut u8, cap: usize) -> usize {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        LAST_COMPANION_ERROR
            .try_with(|cell| {
                let Ok(s) = cell.try_borrow() else {
                    return 0;
                };
                let bytes = s.as_bytes();
                if !out_buf.is_null() && cap > 0 {
                    let mut n = bytes.len().min(cap.saturating_sub(1));
                    while n > 0 && !s.is_char_boundary(n) {
                        n -= 1;
                    }
                    // SAFETY: `out_buf` is writable for `cap` bytes; `n < cap` on UTF-8 boundary.
                    unsafe {
                        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf, n);
                        *out_buf.add(n) = 0;
                    }
                }
                bytes.len()
            })
            .unwrap_or(0)
    }))
    .unwrap_or(0)
}
