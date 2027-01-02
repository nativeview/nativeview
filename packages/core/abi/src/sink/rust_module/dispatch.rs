//! Zero-copy wire dispatch helpers for `impl = "rust"` runtime services.

use core::ffi::c_void;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_codec::TransportError;

use super::RustServiceOps;
use crate::id::InterfaceId;
use crate::sink::direct::{NvAsyncBytesDone, NvModStatus, NV_DIRECT_ABI_VERSION};
use crate::sink::{sink_bytes, SurfaceToken};

/// Validates a raw `ops` pointer from a [`crate::sink::NvDirectWireBridgeFn`] call and borrows
/// its `T` state with zero copies and zero allocations.
///
/// # Safety
/// `ops` must either be null or point to a live, lease-pinned [`RustServiceOps`] initialized with
/// `Arc<T>` for `(interface_id, schema_hash)`.
pub unsafe fn borrow_rust_service_state<'a, T>(
    ops: *const c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
) -> Result<&'a T, NvModStatus> {
    if ops.is_null() {
        return Err(NvModStatus::InvalidArg);
    }
    // SAFETY: Caller guarantees `ops` points to a live lease-pinned `RustServiceOps`.
    let table = unsafe { &*ops.cast::<RustServiceOps>() };
    if table.header.abi_version != NV_DIRECT_ABI_VERSION
        || table.header.interface_id != interface_id
        || table.header.schema_hash != schema_hash
        || (table.header.struct_size as usize) < size_of::<RustServiceOps>()
        || table.host_ctx.is_null()
    {
        return Err(NvModStatus::SchemaMismatch);
    }
    // SAFETY: `host_ctx` is a live `Arc::into_raw::<T>` pointer kept alive by the caller's lease.
    Ok(unsafe { &*table.host_ctx.cast::<T>() })
}

/// Shared synchronous wire-to-direct dispatcher for `impl = "rust"` runtime services.
///
/// Validates the ops header and request slice, handles `method_id == 0` cancel acknowledgements,
/// isolates panics via `catch_unwind`, invokes `dispatch(state, method_id, req, reply_sink)`, and
/// guarantees `on_done` is delivered exactly once with zero heap allocations on the dispatch path.
///
/// # Safety
/// Arguments must satisfy the [`crate::sink::NvDirectWireBridgeFn`] C-ABI contract with `ops`
/// pointing to a [`RustServiceOps`] backed by `Arc<T>`.
#[allow(clippy::too_many_arguments)]
pub unsafe fn dispatch_rust_sync_wire<T, F>(
    ops: *const c_void,
    _surface: SurfaceToken,
    request_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    dispatch: F,
) -> i32
where
    F: FnOnce(&T, u32, &[u8], &mut dyn FnMut(&[u8])) -> Result<(), TransportError>,
{
    // SAFETY: Forwarded `NvDirectWireBridgeFn` contract.
    let state = match unsafe { borrow_rust_service_state::<T>(ops, interface_id, schema_hash) } {
        Ok(s) => s,
        Err(status) => return status.as_i32(),
    };
    // SAFETY: `sink_bytes` validates null/zero-len and alignment for `req_ptr..req_len`.
    let Some(req) = (unsafe { sink_bytes(req_ptr, req_len) }) else {
        return NvModStatus::InvalidArg.as_i32();
    };

    crate::sink::catch_unwind_with(
        || {
            if method_id == 0 {
                // SAFETY: Synchronous cancel acknowledgement for sync-only service.
                unsafe {
                    on_done(
                        done_ctx,
                        request_id,
                        NvModStatus::Ok.as_i32(),
                        core::ptr::null(),
                        0,
                    );
                }
                return NvModStatus::Ok.as_i32();
            }
            let mut delivered = false;
            let dispatch_res = dispatch(state, method_id, req, &mut |reply: &[u8]| {
                if delivered {
                    return;
                }
                delivered = true;
                let ptr = crate::slab_ptr(reply);
                // SAFETY: `on_done` + `done_ctx` follow the `NvAsyncBytesDone` contract; `reply` is
                // valid for this synchronous call.
                unsafe {
                    on_done(
                        done_ctx,
                        request_id,
                        NvModStatus::Ok.as_i32(),
                        ptr,
                        reply.len(),
                    );
                }
            });
            if let Err(err) = dispatch_res {
                if !delivered {
                    let status = NvModStatus::from(err);
                    // SAFETY: Deliver error status once.
                    unsafe {
                        on_done(done_ctx, request_id, status.as_i32(), core::ptr::null(), 0);
                    }
                }
            } else if !delivered {
                // SAFETY: Void methods produce an empty reply frame.
                unsafe {
                    on_done(
                        done_ctx,
                        request_id,
                        NvModStatus::Ok.as_i32(),
                        core::ptr::null(),
                        0,
                    );
                }
            }
            NvModStatus::Ok.as_i32()
        },
        |_| (),
    )
    .unwrap_or(NvModStatus::InternalError.as_i32())
}

/// Zero-cost wire request identifier carried by [`RustWireResponder`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
struct WireRequestId(u64);

impl WireRequestId {
    #[inline(always)]
    const fn raw(self) -> u64 {
        self.0
    }
}

/// One-shot, cross-thread completion handle passed to [`dispatch_rust_async_wire`] callbacks.
pub struct RustWireResponder {
    on_done: NvAsyncBytesDone,
    ctx_addr: usize,
    request_id: WireRequestId,
    done: Arc<AtomicBool>,
}

impl RustWireResponder {
    /// Completes the in-flight request with `status` and optional reply `bytes`.
    /// Subsequent calls are ignored.
    pub fn finish(&self, status: NvModStatus, bytes: &[u8]) {
        if !self.done.swap(true, Ordering::AcqRel) {
            let ptr = crate::slab_ptr(bytes);
            // SAFETY: `on_done` + `done_ctx` follow the `NvAsyncBytesDone` cross-thread contract
            // and `self.done` ensures at-most-once invocation.
            unsafe {
                (self.on_done)(
                    self.ctx_addr as *mut c_void,
                    self.request_id.raw(),
                    status.as_i32(),
                    ptr,
                    bytes.len(),
                );
            }
        }
    }

    /// Completes the in-flight request successfully with `bytes`.
    #[inline]
    pub fn ok(&self, bytes: &[u8]) {
        self.finish(NvModStatus::Ok, bytes);
    }

    /// Completes the in-flight request with an error `status` and empty payload.
    #[inline]
    pub fn err(&self, status: NvModStatus) {
        self.finish(status, &[]);
    }

    /// Converts this responder into a [`nativeview_codec::TransportDoneFn`] suitable for passing
    /// directly to generated `wire::dispatch_<snake>_wire_async` functions.
    #[inline]
    pub fn into_transport_done(self) -> nativeview_codec::TransportDoneFn {
        Box::new(move |res| match res {
            Ok(bytes) => self.ok(bytes),
            Err(err) => self.err(NvModStatus::from(err)),
        })
    }
}

/// Shared asynchronous wire-to-direct dispatcher for `impl = "rust"` runtime services.
///
/// Validates the ops header and request slice, catches panics during submission, and hands the
/// module a [`RustWireResponder`] that guarantees single completion across threads.
///
/// # Safety
/// Arguments must satisfy the [`crate::sink::NvDirectWireBridgeFn`] C-ABI contract with `ops`
/// pointing to a [`RustServiceOps`] backed by `Arc<T>`.
#[allow(clippy::too_many_arguments)]
pub unsafe fn dispatch_rust_async_wire<T, F>(
    ops: *const c_void,
    _surface: SurfaceToken,
    request_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    dispatch: F,
) -> i32
where
    F: FnOnce(&T, u64, u32, &[u8], RustWireResponder) -> NvModStatus,
{
    // SAFETY: Forwarded `NvDirectWireBridgeFn` contract.
    let state = match unsafe { borrow_rust_service_state::<T>(ops, interface_id, schema_hash) } {
        Ok(s) => s,
        Err(status) => return status.as_i32(),
    };
    // SAFETY: `sink_bytes` validates null/zero-len and alignment for `req_ptr..req_len`.
    let Some(req) = (unsafe { sink_bytes(req_ptr, req_len) }) else {
        return NvModStatus::InvalidArg.as_i32();
    };

    let done = Arc::new(AtomicBool::new(false));
    let responder = RustWireResponder {
        on_done,
        ctx_addr: done_ctx as usize,
        request_id: WireRequestId(request_id),
        done: Arc::clone(&done),
    };
    let dispatch_res = crate::sink::catch_unwind_with(
        move || dispatch(state, request_id, method_id, req, responder),
        |_| (),
    );
    match dispatch_res {
        Ok(status) => status.as_i32(),
        Err(_) => {
            if done.load(Ordering::Acquire) {
                NvModStatus::Ok.as_i32()
            } else {
                NvModStatus::InternalError.as_i32()
            }
        }
    }
}
