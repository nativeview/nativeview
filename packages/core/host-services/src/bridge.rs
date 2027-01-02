//! Heap-pinned C-ABI bridge exposing any [`HostServiceProvider`] as [`NvHostCallbacks`]
//! for lean `NV_IFACE_HOST = 5` (`SERVICE_CHANNEL` / `SERVICE_WINDOW`).

use std::ffi::c_void;

use nativeview_abi::{NvBufferSlice, NvHostCallbacks, NvHostStatus, NV_CHANNEL_FLAG_RETAIN};

use crate::provider::{HostServiceProvider, InvokeResult};

/// Shared panic-safe single-shot C-ABI `invoke` dispatcher for `NV_IFACE_HOST = 5`.
///
/// # Safety
/// - When `host_ctx` is non-null it must point to a valid, pinned `P` for the duration of the call.
/// - `request`, `out_buf` (for `out_cap` bytes when non-null), and `out_len` (when non-null) must
///   satisfy the `NvHostCallbacks::invoke` C ABI contract.
#[allow(clippy::too_many_arguments)]
pub unsafe fn dispatch_ffi_invoke<P: HostServiceProvider>(
    host_ctx: *mut c_void,
    service_id: u32,
    method_id: u32,
    request_id: u64,
    request: NvBufferSlice,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if host_ctx.is_null() {
        return NvHostStatus::InvalidArg.as_i32();
    }
    let result = nativeview_abi::catch_unwind_with(
        || {
            // SAFETY: Caller guarantees `host_ctx` points to a live pinned `P` and `request` is valid.
            let (provider, req_bytes) = unsafe { (&*(host_ctx as *const P), request.as_slice()) };
            match provider.invoke_raw_with_id(service_id, method_id, request_id, req_bytes) {
                Ok(InvokeResult::Ready(bytes)) => {
                    if !out_len.is_null() {
                        // SAFETY: Caller provided a valid writable `out_len` pointer.
                        unsafe { *out_len = bytes.len() };
                    }
                    if bytes.len() > out_cap {
                        return NvHostStatus::BufferTooSmall.as_i32();
                    }
                    if !bytes.is_empty() {
                        if out_buf.is_null() {
                            return NvHostStatus::InvalidArg.as_i32();
                        }
                        // SAFETY: `out_buf` is non-null with capacity `out_cap >= bytes.len()` and non-overlapping.
                        unsafe {
                            std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf, bytes.len());
                        }
                    }
                    NvHostStatus::Ok.as_i32()
                }
                Ok(InvokeResult::Pending { .. }) => {
                    if !out_len.is_null() {
                        // SAFETY: Caller provided a valid writable `out_len` pointer.
                        unsafe { *out_len = 0 };
                    }
                    NvHostStatus::Pending.as_i32()
                }
                Err(err) => err.to_status().as_i32(),
            }
        },
        |_| (),
    );
    match result {
        Ok(code) => code,
        Err(_) => {
            if !out_len.is_null() {
                // SAFETY: Caller provided a valid writable `out_len` pointer.
                unsafe { *out_len = 0 };
            }
            NvHostStatus::InternalError.as_i32()
        }
    }
}

/// Shared panic-safe C-ABI `channel_publish` dispatcher used by [`HostCallbackBridge`] and
/// native shells so panics never unwind across `extern "C"` boundaries.
///
/// # Safety
/// - When `host_ctx` is non-null it must point to a valid, pinned `P` for the duration of the call.
/// - `payload` must satisfy the `NvHostCallbacks::channel_publish` C ABI contract.
pub unsafe fn dispatch_ffi_channel_publish<P: HostServiceProvider>(
    host_ctx: *mut c_void,
    channel_id: u32,
    flags: u32,
    payload: NvBufferSlice,
) -> i32 {
    if host_ctx.is_null() {
        return NvHostStatus::InvalidArg.as_i32();
    }
    nativeview_abi::catch_unwind_with(
        || {
            // SAFETY: Caller guarantees `host_ctx` points to a live pinned `P` and `payload` is valid.
            let (provider, bytes) = unsafe { (&*(host_ctx as *const P), payload.as_slice()) };
            let retain = (flags & NV_CHANNEL_FLAG_RETAIN) != 0;
            match provider.channel_publish(channel_id, retain, bytes) {
                Ok(()) => NvHostStatus::Ok.as_i32(),
                Err(err) => err.to_status().as_i32(),
            }
        },
        |_| (),
    )
    .unwrap_or(NvHostStatus::InternalError.as_i32())
}

/// Heap-pinned C-ABI bridge exposing any [`HostServiceProvider`] as [`NvHostCallbacks`]
/// suitable for `NvHostApi::bind_host`.
pub struct HostCallbackBridge<P: HostServiceProvider> {
    provider: Box<P>,
}

impl<P: HostServiceProvider> HostCallbackBridge<P> {
    /// Heap-pins `provider` so its C ABI callback pointer remains stable until dropped.
    pub fn new(provider: P) -> Self {
        Self {
            provider: Box::new(provider),
        }
    }

    /// Borrows the pinned [`HostServiceProvider`].
    pub fn provider(&self) -> &P {
        &self.provider
    }

    /// Returns a C-ABI [`NvHostCallbacks`] valid for as long as `self` remains alive and unmoved.
    pub fn callbacks(&self) -> NvHostCallbacks {
        let ptr: *const P = &*self.provider;
        NvHostCallbacks {
            host_ctx: ptr as *mut c_void,
            invoke: Some(bridge_invoke::<P>),
            channel_publish: Some(bridge_channel_publish::<P>),
        }
    }
}

unsafe extern "C" fn bridge_invoke<P: HostServiceProvider>(
    host_ctx: *mut c_void,
    service_id: u32,
    method_id: u32,
    request_id: u64,
    request: NvBufferSlice,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    // SAFETY: `host_ctx` is a pinned `Box<P>` pointer from `HostCallbackBridge::callbacks`.
    unsafe {
        dispatch_ffi_invoke::<P>(
            host_ctx, service_id, method_id, request_id, request, out_buf, out_cap, out_len,
        )
    }
}

unsafe extern "C" fn bridge_channel_publish<P: HostServiceProvider>(
    host_ctx: *mut c_void,
    channel_id: u32,
    flags: u32,
    payload: NvBufferSlice,
) -> i32 {
    // SAFETY: `host_ctx` is a pinned `Box<P>` pointer from `HostCallbackBridge::callbacks`.
    unsafe { dispatch_ffi_channel_publish::<P>(host_ctx, channel_id, flags, payload) }
}
