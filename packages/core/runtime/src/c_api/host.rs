//! Runtime ABI v6 host & measurement C ABI entry points:
//! `measure_surface`, `set_intrinsic_size_invalidated_callback`, `set_host_callbacks`,
//! `complete_host_request`, `push_host_event`, and `publish_host_channel`.

use std::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{
    HostRequestId, HostServiceId, NvBufferSlice, NvHostCallbacks, NvHostEventCallbackFn,
    NvHostInvokeCompleteFn, NvHostStatus, NvOwnedBuf, NvRuntimeHandle,
    NvRuntimeIntrinsicSizeInvalidatedFn, NvSizeConstraints, NvSurfaceMeasure, SurfaceToken,
};

use super::{borrow_runtime, host_bytes, required, runtime_catch_unwind, with_runtime, SendPtr};
use crate::builder::RuntimeError;

pub(super) unsafe extern "C" fn rt_measure_surface(
    handle: NvRuntimeHandle,
    constraints: *const NvSizeConstraints,
    flags: u32,
    out_measure: *mut NvSurfaceMeasure,
) -> i32 {
    with_runtime("nv_runtime::measure_surface", handle, |rt| {
        if constraints.is_null() || !constraints.is_aligned() {
            return Err(RuntimeError::InvalidArg("null or misaligned constraints"));
        }
        if !out_measure.is_aligned() {
            return Err(RuntimeError::InvalidArg("misaligned out_measure"));
        }
        let out = required(out_measure, "null out_measure")?;
        // SAFETY: `constraints` checked non-null and aligned above and readable for this call.
        let c = unsafe { *constraints };
        let measured = rt.measure_surface_shared(c, flags)?;
        // SAFETY: `out` is a non-null aligned caller out slot.
        unsafe { out.write(measured) };
        Ok(())
    })
}

pub(super) unsafe extern "C" fn rt_set_intrinsic_size_invalidated_callback(
    handle: NvRuntimeHandle,
    cb: Option<NvRuntimeIntrinsicSizeInvalidatedFn>,
    ctx: *mut c_void,
) -> i32 {
    with_runtime(
        "nv_runtime::set_intrinsic_size_invalidated_callback",
        handle,
        |rt| {
            let callback = cb.map(|func| {
                let send_ctx = SendPtr(ctx);
                Arc::new(move || {
                    // SAFETY: Owner-thread-only callback; host guarantees `func(ctx)` stays valid
                    // until unregistered with `NULL` or `destroy`. `IntrinsicSizeNotifier` clones
                    // the callback and drops its lock before invoking so re-entrant unregistration
                    // cannot deadlock.
                    unsafe { func(send_ctx.as_ptr()) };
                }) as Arc<dyn Fn() + Send + Sync>
            });
            rt.set_intrinsic_size_invalidated_callback_shared(callback)
        },
    )
}

pub(super) unsafe extern "C" fn rt_set_host_callbacks(
    handle: NvRuntimeHandle,
    callbacks: *const NvHostCallbacks,
) -> i32 {
    with_runtime("nv_runtime::set_host_callbacks", handle, |rt| {
        let cb = if callbacks.is_null() {
            None
        } else {
            if !callbacks.is_aligned() {
                return Err(RuntimeError::InvalidArg("misaligned NvHostCallbacks"));
            }
            // SAFETY: Non-null aligned `callbacks` points to a readable `NvHostCallbacks`.
            Some(unsafe { *callbacks })
        };
        rt.set_host_callbacks_shared(cb)
    })
}

pub(super) unsafe extern "C" fn rt_complete_host_request(
    handle: NvRuntimeHandle,
    request_id: HostRequestId,
    status: i32,
    payload: NvBufferSlice,
) -> i32 {
    with_runtime("nv_runtime::complete_host_request", handle, |rt| {
        // SAFETY: Caller guarantees `payload` is readable for `payload.len` bytes when valid.
        let bytes = unsafe { host_bytes(payload, "invalid host completion payload NvBufferSlice") }?;
        let _ = rt.complete_host_request(request_id, NvHostStatus::from_i32(status), bytes)?;
        Ok(())
    })
}

pub(super) unsafe extern "C" fn rt_push_host_event(
    handle: NvRuntimeHandle,
    service_id: HostServiceId,
    event_id: u32,
    payload: NvBufferSlice,
) -> i32 {
    with_runtime("nv_runtime::push_host_event", handle, |rt| {
        // SAFETY: Caller guarantees `payload` is readable for `payload.len` bytes when valid.
        let bytes = unsafe { host_bytes(payload, "invalid host push payload NvBufferSlice") }?;
        rt.push_host_event(service_id, event_id, bytes)
    })
}

pub(super) unsafe extern "C" fn rt_publish_host_channel(
    handle: NvRuntimeHandle,
    channel_id: u32,
    flags: u32,
    payload: NvBufferSlice,
) -> i32 {
    with_runtime("nv_runtime::publish_host_channel", handle, |rt| {
        // SAFETY: Caller guarantees `payload` is readable for `payload.len` bytes when valid.
        let bytes = unsafe { host_bytes(payload, "invalid host channel payload NvBufferSlice") }?;
        rt.publish_host_channel(channel_id, flags, bytes)
    })
}

pub(super) unsafe extern "C" fn rt_direct_surface_token(
    handle: NvRuntimeHandle,
    out_token: *mut SurfaceToken,
) -> i32 {
    with_runtime("nv_runtime::direct_surface_token", handle, |rt| {
        if !out_token.is_aligned() {
            return Err(RuntimeError::InvalidArg("misaligned out_token"));
        }
        let out = required(out_token, "null out_token")?;
        let token = rt.direct_surface_token()?;
        // SAFETY: `out` is a non-null aligned caller out slot.
        unsafe { out.write(token) };
        Ok(())
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "C" fn rt_invoke_host_service(
    handle: NvRuntimeHandle,
    owner_tag: u64,
    service_id: HostServiceId,
    method_id: u32,
    request: NvBufferSlice,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
    out_request_id: *mut HostRequestId,
    on_complete: Option<NvHostInvokeCompleteFn>,
    complete_ctx: *mut c_void,
) -> i32 {
    runtime_catch_unwind(
        "nv_runtime::invoke_host_service",
        NvHostStatus::InternalError.as_i32(),
        || {
            // SAFETY: Caller passes a live `rt_create` handle or null (rejected here).
            let Some(rt) = (unsafe { borrow_runtime(handle) }) else {
                if !out_len.is_null() && out_len.is_aligned() {
                    // SAFETY: Caller supplied a writable aligned `out_len` pointer.
                    unsafe { *out_len = 0 };
                }
                return NvHostStatus::InvalidArg.as_i32();
            };
            // SAFETY: Forwarded caller contract for `request`, out pointers, and completion target.
            unsafe {
                rt.invoke_host_service(
                    owner_tag,
                    service_id,
                    method_id,
                    request,
                    out_buf,
                    out_cap,
                    out_len,
                    out_request_id,
                    on_complete,
                    complete_ctx,
                )
            }
        },
    )
}

pub(super) unsafe extern "C" fn rt_cancel_host_request(
    handle: NvRuntimeHandle,
    owner_tag: u64,
    request_id: HostRequestId,
) -> u32 {
    runtime_catch_unwind("nv_runtime::cancel_host_request", 0, || {
        // SAFETY: Caller passes a live `rt_create` handle or null.
        unsafe { borrow_runtime(handle) }
            .map_or(0, |rt| rt.cancel_host_request(owner_tag, request_id))
    })
}

pub(super) unsafe extern "C" fn rt_set_host_event_callback(
    handle: NvRuntimeHandle,
    cb: Option<NvHostEventCallbackFn>,
    ctx: *mut c_void,
) -> i32 {
    with_runtime("nv_runtime::set_host_event_callback", handle, |rt| {
        rt.set_host_event_callback(cb, ctx)
    })
}

/// Direct C ABI export for host-side service invocation through `RuntimeHostRouter` (or registered
/// Direct-FFI wire bridges).
///
/// # Safety
/// Arguments must satisfy the `NvRuntimeApi::invoke_host_service` C ABI contract.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn nv_runtime_invoke_host_service(
    handle: NvRuntimeHandle,
    owner_tag: u64,
    service_id: HostServiceId,
    method_id: u32,
    request: NvBufferSlice,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
    out_request_id: *mut HostRequestId,
    on_complete: Option<NvHostInvokeCompleteFn>,
    complete_ctx: *mut c_void,
) -> i32 {
    // SAFETY: Forwarded caller contract.
    unsafe {
        rt_invoke_host_service(
            handle,
            owner_tag,
            service_id,
            method_id,
            request,
            out_buf,
            out_cap,
            out_len,
            out_request_id,
            on_complete,
            complete_ctx,
        )
    }
}

/// Direct C ABI export for cancelling host-side service requests (`owner_tag` isolated).
///
/// # Safety
/// `handle` is null or a live handle returned by `rt_create` that has not been destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_runtime_cancel_host_request(
    handle: NvRuntimeHandle,
    owner_tag: u64,
    request_id: HostRequestId,
) -> u32 {
    // SAFETY: Forwarded caller contract.
    unsafe { rt_cancel_host_request(handle, owner_tag, request_id) }
}

/// Direct C ABI export for installing or clearing a host-side event observer callback.
///
/// # Safety
/// `handle` is null or a live `rt_create` handle; `cb(ctx, ...)` must stay valid until cleared.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_runtime_set_host_event_callback(
    handle: NvRuntimeHandle,
    cb: Option<NvHostEventCallbackFn>,
    ctx: *mut c_void,
) -> i32 {
    // SAFETY: Forwarded caller contract.
    unsafe { rt_set_host_event_callback(handle, cb, ctx) }
}

/// Trampoline context for async-port runtimes (e.g., Dart `NativeCallable.listener`).
///
/// Passes already-owned `NvOwnedBuf` payloads (`release != NULL`) straight through with **zero
/// allocations and zero copies**; promotes borrowed C slices (`release == NULL`) into a
/// single-allocation `NvSharedBytes` so the async consumer never reads freed stack memory.
#[repr(C)]
pub struct NvOwnedCompleteCtx {
    /// Target completion callback receiving an owned (or empty) [`NvOwnedBuf`].
    pub inner_cb: Option<NvHostInvokeCompleteFn>,
    /// Opaque user context forwarded to `inner_cb`.
    pub inner_ctx: *mut c_void,
}

/// Trampoline context for async-port host event forwarding (`NvOwnedBuf` zero-copy pass-through).
#[repr(C)]
pub struct NvOwnedEventCtx {
    /// Target event callback receiving an owned (or empty) [`NvOwnedBuf`].
    pub inner_cb: Option<NvHostEventCallbackFn>,
    /// Opaque user context forwarded to `inner_cb`.
    pub inner_ctx: *mut c_void,
}

/// Releases an [`NvOwnedBuf`] immediately if `buf.release` is non-null (no-op if borrowed).
///
/// # Safety
/// `buf` must be released at most once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_runtime_release_buf(buf: NvOwnedBuf) {
    // SAFETY: Forwarded single-release contract.
    unsafe { buf.release_now() };
}

/// `NvHostInvokeCompleteFn` adapter for async-port consumers (such as Dart `NativeCallable.listener`).
///
/// Transfers already-owned `NvOwnedBuf` payloads with **zero allocations and zero copies**, only
/// promoting borrowed C slices (`release == NULL`) before posting across threads. Propagates
/// `NvHostStatus::InternalError` on allocation failure instead of silently truncating.
///
/// # Safety
/// `raw_ctx` must point to a live aligned `NvOwnedCompleteCtx` for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_runtime_owned_complete_trampoline(
    raw_ctx: *mut c_void,
    request_id: HostRequestId,
    status: i32,
    payload: NvOwnedBuf,
) {
    let ctx_ptr = raw_ctx.cast::<NvOwnedCompleteCtx>();
    if ctx_ptr.is_null() || !ctx_ptr.is_aligned() {
        // SAFETY: Context is invalid so release the caller-owned payload buffer before returning.
        unsafe { payload.release_now() };
        return;
    }
    // SAFETY: Caller passes a valid aligned `NvOwnedCompleteCtx*`.
    let ctx = unsafe { &*ctx_ptr };
    let Some(cb) = ctx.inner_cb else {
        // SAFETY: No inner callback is installed; release the owned payload buffer immediately.
        unsafe { payload.release_now() };
        return;
    };
    let inner_ctx = ctx.inner_ctx;
    // Zero-copy identity when `payload.release.is_some()` or empty!
    // SAFETY: `payload` is a valid `NvOwnedBuf` passed by the C ABI completion producer.
    let Some(owned) = (unsafe { payload.try_into_owned() }) else {
        // SAFETY: `cb` and `inner_ctx` are valid for this completion per `NvOwnedCompleteCtx` contract.
        unsafe { cb(inner_ctx, request_id, NvHostStatus::InternalError.as_i32(), NvOwnedBuf::EMPTY) };
        return;
    };
    // SAFETY: `cb` and `inner_ctx` are valid and take ownership of `owned`.
    unsafe { cb(inner_ctx, request_id, status, owned) };
}

/// `NvHostEventCallbackFn` adapter for async-port consumers (such as Dart `NativeCallable.listener`).
///
/// Transfers already-owned `NvOwnedBuf` payloads with **zero allocations and zero copies**, only
/// promoting borrowed C slices (`release == NULL`) before posting across threads.
///
/// # Safety
/// `raw_ctx` must point to a live aligned `NvOwnedEventCtx` for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_runtime_owned_event_trampoline(
    raw_ctx: *mut c_void,
    service_id: HostServiceId,
    event_id: u32,
    flags: u32,
    payload: NvOwnedBuf,
) {
    let ctx_ptr = raw_ctx.cast::<NvOwnedEventCtx>();
    if ctx_ptr.is_null() || !ctx_ptr.is_aligned() {
        // SAFETY: Context is invalid so release the caller-owned payload buffer before returning.
        unsafe { payload.release_now() };
        return;
    }
    // SAFETY: Caller passes a valid aligned `NvOwnedEventCtx*`.
    let ctx = unsafe { &*ctx_ptr };
    let Some(cb) = ctx.inner_cb else {
        // SAFETY: No inner callback is installed; release the owned payload buffer immediately.
        unsafe { payload.release_now() };
        return;
    };
    let inner_ctx = ctx.inner_ctx;
    // Zero-copy identity when `payload.release.is_some()` or empty!
    // SAFETY: `payload` is a valid `NvOwnedBuf` passed by the C ABI event producer.
    let Some(owned) = (unsafe { payload.try_into_owned() }) else {
        return;
    };
    // SAFETY: `cb` and `inner_ctx` are valid and take ownership of `owned`.
    unsafe { cb(inner_ctx, service_id, event_id, flags, owned) };
}
