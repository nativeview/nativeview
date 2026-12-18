//! Runtime ABI v6 host & measurement C ABI entry points:
//! `measure_surface`, `set_intrinsic_size_invalidated_callback`, `set_host_callbacks`,
//! `complete_host_request`, `push_host_event`, and `publish_host_channel`.

use std::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{
    HostRequestId, HostServiceId, NvBufferSlice, NvHostCallbacks, NvHostEventCallbackFn,
    NvHostInvokeCompleteFn, NvHostStatus, NvRuntimeHandle, NvRuntimeIntrinsicSizeInvalidatedFn,
    NvSizeConstraints, NvSurfaceMeasure, SurfaceToken,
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
                if !out_len.is_null() {
                    // SAFETY: Caller supplied a writable `out_len` pointer.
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
