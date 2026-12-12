//! JNI entrypoints for `io.github.nativeview.companion.NvCompanionBridge`.
//!
//! Every exported function wraps its body in `catch_unwind`, validates handles and JNI strings,
//! and delegates to the panic-contained `nv_companion_*` C ABI from `nativeview-companion`.

use nativeview_abi::{NvRuntimeHandle, NvRuntimeStatus, NvStrSlice};
use nativeview_companion::c_api::{
    nv_companion_attach_dev_sheet, nv_companion_attach_primary, nv_companion_create,
    nv_companion_destroy, nv_companion_go_home, nv_companion_is_guest_active,
    nv_companion_last_error, nv_companion_open_url, nv_companion_poll, nv_companion_reload,
    set_companion_last_error, NvCompanionHandle,
};

use crate::http_host::{register_http_host, unregister_http_host};
use crate::jni_sys::{
    new_jstring, read_jstring, JBoolean, JClass, JInt, JLong, JString, JniEnvPtr, JNI_FALSE,
    JNI_TRUE,
};

/// Converts a JNI `jlong` handle into a native pointer address, rejecting values that overflow
/// `usize` on 32-bit Android ABIs (`armeabi-v7a`, `x86`) instead of silently truncating.
#[inline]
fn decode_handle_addr(raw: JLong) -> Result<usize, NvRuntimeStatus> {
    if raw == 0 {
        return Ok(0);
    }
    usize::try_from(raw as u64).map_err(|_| NvRuntimeStatus::InvalidArg)
}

#[inline]
fn companion_ptr(handle: JLong) -> Result<*mut NvCompanionHandle, NvRuntimeStatus> {
    decode_handle_addr(handle).map(|addr| addr as *mut NvCompanionHandle)
}

#[inline]
fn runtime_handle(raw: JLong) -> Result<NvRuntimeHandle, NvRuntimeStatus> {
    decode_handle_addr(raw).map(|addr| addr as NvRuntimeHandle)
}

#[inline]
fn encode_handle_ptr<T>(ptr: *mut T) -> JLong {
    ptr as usize as u64 as JLong
}

/// `NvCompanionBridge.nativeCreate(String dataRoot, boolean allowLocalDev) -> long`.
///
/// # Safety
/// Called by the JVM / ART runtime following the JNI calling convention.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_companion_NvCompanionBridge_nativeCreate(
    env: JniEnvPtr,
    _cls: JClass,
    data_root: JString,
    allow_local_dev: JBoolean,
) -> JLong {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `env` and `data_root` come from JNI.
        let root = match unsafe { read_jstring(env, data_root) } {
            Ok(Some(s)) => s,
            Ok(None) => String::new(),
            Err(_) => {
                set_companion_last_error("failed reading data_root jstring");
                return 0;
            }
        };
        let slice = NvStrSlice::from_str(&root);
        // SAFETY: `slice` borrows `root` for the synchronous duration of `nv_companion_create`.
        let handle = unsafe { nv_companion_create(slice, u32::from(allow_local_dev != JNI_FALSE)) };
        encode_handle_ptr(handle)
    }))
    .unwrap_or(0)
}

/// `NvCompanionBridge.nativeDestroy(long handle)`.
///
/// # Safety
/// Called by the JVM / ART runtime; `handle` must be `0` or a live handle from `nativeCreate`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_companion_NvCompanionBridge_nativeDestroy(
    _env: JniEnvPtr,
    _cls: JClass,
    handle: JLong,
) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if let Ok(ptr) = companion_ptr(handle) {
            // SAFETY: `nv_companion_destroy` is null-safe; non-zero handles come from `nativeCreate`.
            unsafe { nv_companion_destroy(ptr) };
        }
    }));
}

/// `NvCompanionBridge.nativeAttachPrimary(long handle, long runtimeHandle) -> int`.
///
/// # Safety
/// Called on the primary surface's owner thread with live Companion and `NvRuntimeHandle` handles.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_companion_NvCompanionBridge_nativeAttachPrimary(
    _env: JniEnvPtr,
    _cls: JClass,
    handle: JLong,
    primary_runtime: JLong,
) -> JInt {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Ok(ptr) = companion_ptr(handle) else {
            set_companion_last_error("invalid NvCompanionHandle: exceeds pointer width");
            return NvRuntimeStatus::InvalidArg.as_i32();
        };
        let Ok(rt) = runtime_handle(primary_runtime) else {
            set_companion_last_error("invalid primary NvRuntimeHandle: exceeds pointer width");
            return NvRuntimeStatus::InvalidArg.as_i32();
        };
        // SAFETY: `nv_companion_attach_primary` validates null pointers and handle liveness.
        unsafe { nv_companion_attach_primary(ptr, rt) }
    }))
    .unwrap_or(NvRuntimeStatus::Panic.as_i32())
}

/// `NvCompanionBridge.nativeAttachDevSheet(long handle, long runtimeHandle) -> int`.
///
/// Passing `runtimeHandle == 0` detaches the Dev Sheet surface cleanly.
///
/// # Safety
/// Called on the Dev Sheet surface's owner thread with a live Companion handle and `0` or a live
/// `NvRuntimeHandle`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_companion_NvCompanionBridge_nativeAttachDevSheet(
    _env: JniEnvPtr,
    _cls: JClass,
    handle: JLong,
    dev_sheet_runtime: JLong,
) -> JInt {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Ok(ptr) = companion_ptr(handle) else {
            set_companion_last_error("invalid NvCompanionHandle: exceeds pointer width");
            return NvRuntimeStatus::InvalidArg.as_i32();
        };
        let Ok(rt) = runtime_handle(dev_sheet_runtime) else {
            set_companion_last_error("invalid dev_sheet NvRuntimeHandle: exceeds pointer width");
            return NvRuntimeStatus::InvalidArg.as_i32();
        };
        // SAFETY: `nv_companion_attach_dev_sheet` accepts null `dev_sheet_runtime` to detach.
        unsafe { nv_companion_attach_dev_sheet(ptr, rt) }
    }))
    .unwrap_or(NvRuntimeStatus::Panic.as_i32())
}

/// `NvCompanionBridge.nativeOpenUrl(long handle, String url) -> int`.
///
/// # Safety
/// Called on the primary surface's owner thread with a live Companion handle and valid `jstring`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_companion_NvCompanionBridge_nativeOpenUrl(
    env: JniEnvPtr,
    _cls: JClass,
    handle: JLong,
    url: JString,
) -> JInt {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Ok(ptr) = companion_ptr(handle) else {
            set_companion_last_error("invalid NvCompanionHandle: exceeds pointer width");
            return NvRuntimeStatus::InvalidArg.as_i32();
        };
        // SAFETY: `env` and `url` come from JNI.
        let url_str = match unsafe { read_jstring(env, url) } {
            Ok(Some(s)) => s,
            Ok(None) => {
                set_companion_last_error("url is null");
                return NvRuntimeStatus::InvalidArg.as_i32();
            }
            Err(_) => {
                set_companion_last_error("failed reading url jstring");
                return NvRuntimeStatus::InvalidArg.as_i32();
            }
        };
        let slice = NvStrSlice::from_str(&url_str);
        // SAFETY: `slice` borrows `url_str` for the synchronous duration of `nv_companion_open_url`.
        unsafe { nv_companion_open_url(ptr, slice) }
    }))
    .unwrap_or(NvRuntimeStatus::Panic.as_i32())
}

/// `NvCompanionBridge.nativeGoHome(long handle) -> int`.
///
/// # Safety
/// Called on the primary surface's owner thread with a live Companion handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_companion_NvCompanionBridge_nativeGoHome(
    _env: JniEnvPtr,
    _cls: JClass,
    handle: JLong,
) -> JInt {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Ok(ptr) = companion_ptr(handle) else {
            set_companion_last_error("invalid NvCompanionHandle: exceeds pointer width");
            return NvRuntimeStatus::InvalidArg.as_i32();
        };
        // SAFETY: `nv_companion_go_home` validates null pointers.
        unsafe { nv_companion_go_home(ptr) }
    }))
    .unwrap_or(NvRuntimeStatus::Panic.as_i32())
}

/// `NvCompanionBridge.nativeReload(long handle) -> int`.
///
/// # Safety
/// Called on the primary surface's owner thread with a live Companion handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_companion_NvCompanionBridge_nativeReload(
    _env: JniEnvPtr,
    _cls: JClass,
    handle: JLong,
) -> JInt {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Ok(ptr) = companion_ptr(handle) else {
            set_companion_last_error("invalid NvCompanionHandle: exceeds pointer width");
            return NvRuntimeStatus::InvalidArg.as_i32();
        };
        // SAFETY: `nv_companion_reload` validates null pointers.
        unsafe { nv_companion_reload(ptr) }
    }))
    .unwrap_or(NvRuntimeStatus::Panic.as_i32())
}

/// `NvCompanionBridge.nativeIsGuestActive(long handle) -> boolean`.
///
/// # Safety
/// `handle` must be `0` or a live Companion handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_companion_NvCompanionBridge_nativeIsGuestActive(
    _env: JniEnvPtr,
    _cls: JClass,
    handle: JLong,
) -> JBoolean {
    let Ok(ptr) = companion_ptr(handle) else {
        return JNI_FALSE;
    };
    // SAFETY: `nv_companion_is_guest_active` is lock-free, 0-alloc, and null-safe.
    let active = unsafe { nv_companion_is_guest_active(ptr) };
    if active != 0 { JNI_TRUE } else { JNI_FALSE }
}

/// `NvCompanionBridge.nativePoll(long handle) -> int`.
///
/// # Safety
/// Called on the primary surface's owner thread with a live Companion handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_companion_NvCompanionBridge_nativePoll(
    _env: JniEnvPtr,
    _cls: JClass,
    handle: JLong,
) -> JInt {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Ok(ptr) = companion_ptr(handle) else {
            set_companion_last_error("invalid NvCompanionHandle: exceeds pointer width");
            return NvRuntimeStatus::InvalidArg.as_i32();
        };
        // SAFETY: `nv_companion_poll` validates null pointers.
        unsafe { nv_companion_poll(ptr) }
    }))
    .unwrap_or(NvRuntimeStatus::Panic.as_i32())
}

/// `NvCompanionBridge.nativeLastError() -> String`.
///
/// # Safety
/// Called by the JVM / ART runtime on the thread whose last Companion error is queried.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_companion_NvCompanionBridge_nativeLastError(
    env: JniEnvPtr,
    _cls: JClass,
) -> JString {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: Querying length with `(null, 0)` is explicitly supported by `nv_companion_last_error`.
        let needed = unsafe { nv_companion_last_error(core::ptr::null_mut(), 0) };
        if needed == 0 {
            // SAFETY: `env` is valid for constructing an empty Java string.
            return unsafe { new_jstring(env, "") };
        }
        let mut buf = vec![0u8; needed.saturating_add(1)];
        // SAFETY: `buf` is writable for `buf.len()` bytes.
        let written_total = unsafe { nv_companion_last_error(buf.as_mut_ptr(), buf.len()) };
        let actual_len = written_total.min(buf.len().saturating_sub(1));
        let msg = core::str::from_utf8(&buf[..actual_len]).unwrap_or("");
        // SAFETY: `env` is valid for constructing the Java string.
        unsafe { new_jstring(env, msg) }
    }))
    .unwrap_or(core::ptr::null_mut())
}

/// `NvCompanionBridge.nativeRegisterHttpHost(boolean allowLocalDev) -> int`.
///
/// Registers the SSRF-hardened Rust `DirectHttpEngine` (`0x0023`) into the process-wide
/// `DirectHostRegistry` and `DirectWireBridgeRegistry`.
///
/// # Safety
/// Called by the JVM / ART runtime.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_companion_NvCompanionBridge_nativeRegisterHttpHost(
    _env: JniEnvPtr,
    _cls: JClass,
    allow_local_dev: JBoolean,
) -> JInt {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        register_http_host(allow_local_dev != JNI_FALSE).as_i32()
    }))
    .unwrap_or(NvRuntimeStatus::Panic.as_i32())
}

/// `NvCompanionBridge.nativeUnregisterHttpHost() -> int`.
///
/// # Safety
/// Called by the JVM / ART runtime after surfaces using HTTP have closed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_companion_NvCompanionBridge_nativeUnregisterHttpHost(
    _env: JniEnvPtr,
    _cls: JClass,
) -> JInt {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        unregister_http_host().as_i32()
    }))
    .unwrap_or(NvRuntimeStatus::Panic.as_i32())
}
