//! Generic boxed Rust-host context & trampoline helpers lifted out of generated
//! `box_<snake>_host_ops` and `export_<snake>_direct!` glue.

use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, Ordering};
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

use nativeview_codec::{CodecError, NvDecode, StackWriter};

use super::direct::{NvAsyncBytesDone, NvBytesSink, NvModStatus};
use super::direct::async_call::DirectAsyncSender;
use super::protocol::{direct_bytes_arg, direct_str_arg};
use super::{invoke_bytes_sink, SurfaceToken};

enum AsyncSlotState {
    Pending,
    Active(u64),
    Cancelled,
}

/// Heap-boxed holder for an `Arc<B>` backend with cancellation-safe async request-ID tracking.
pub struct BoxedAsyncHost<B: ?Sized> {
    backend: Arc<B>,
    active_ids: Mutex<HashMap<u64, AsyncSlotState>>,
}

struct ActiveIdGuard<B: ?Sized> {
    holder: Arc<BoxedAsyncHost<B>>,
    finished: Arc<AtomicBool>,
    req_id: u64,
}

impl<B: ?Sized> Drop for ActiveIdGuard<B> {
    fn drop(&mut self) {
        let mut map = self
            .holder
            .active_ids
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.finished.store(true, Ordering::Release);
        map.remove(&self.req_id);
    }
}

/// Boxes an `Arc<B>` for a sync-only `NvMod<Name>HostOps::host_ctx` (freed by [`drop_boxed_arc`]).
#[must_use]
#[inline]
pub fn into_boxed_sync_ctx<B: ?Sized>(backend: Arc<B>) -> *mut c_void {
    Box::into_raw(Box::new(backend)).cast::<c_void>()
}

/// Boxes an `Arc<B>` inside a [`BoxedAsyncHost`] for an async-capable `NvMod<Name>HostOps::host_ctx`
/// (freed by [`drop_boxed_async_ctx`]).
#[must_use]
#[inline]
pub fn into_boxed_async_ctx<B: ?Sized>(backend: Arc<B>) -> *mut c_void {
    let holder = Arc::new(BoxedAsyncHost {
        backend,
        active_ids: Mutex::new(HashMap::new()),
    });
    Box::into_raw(Box::new(holder)).cast::<c_void>()
}

/// Drops a `Box<Arc<T>>` erased as `*mut c_void`.
///
/// # Safety
/// `ctx` must have been created by `Box::into_raw(Box::new(Arc<T>))` and must not be used again.
#[inline]
pub unsafe fn drop_boxed_arc<T: ?Sized>(ctx: *mut c_void) {
    // SAFETY: Caller guarantees `ctx` came from `Box::into_raw(Box::new(Arc<T>))`.
    drop(unsafe { Box::from_raw(ctx.cast::<Arc<T>>()) });
}

/// Drops a `Box<Arc<BoxedAsyncHost<B>>>` erased as `*mut c_void`.
///
/// # Safety
/// `ctx` must have been created by [`into_boxed_async_ctx`] and must not be used again.
#[inline]
pub unsafe fn drop_boxed_async_ctx<B: ?Sized>(ctx: *mut c_void) {
    // SAFETY: `into_boxed_async_ctx` stores `Box<Arc<BoxedAsyncHost<B>>>`.
    unsafe { drop_boxed_arc::<BoxedAsyncHost<B>>(ctx) };
}

/// Runs a `submit_batch` op on a sync-only boxed host (`host_ctx = Box<Arc<B>>`), cloning the
/// `Arc<B>` before invoking `f(&B, cmds)` inside [`super::run_direct_batch_ffi`].
///
/// # Safety
/// - When non-null, `host_ctx` must be a live pointer returned by [`into_boxed_sync_ctx::<B>`].
/// - `cmds_ptr`, `cmds_len`, `out_failed_op`, and `on_ok` must satisfy [`super::run_direct_batch_ffi`].
#[allow(clippy::too_many_arguments)]
#[inline]
pub unsafe fn run_boxed_sync_batch_op<B: ?Sized>(
    host_ctx: *mut c_void,
    cmds_ptr: *const u8,
    cmds_len: usize,
    out_failed_op: *mut u32,
    require_on_ok: bool,
    on_ok: Option<NvBytesSink>,
    f: impl FnOnce(&B, &[u8]) -> i32,
) -> i32 {
    // SAFETY: Forwarded caller contracts; `run_direct_batch_ffi` returns `NullHandle` before
    // invoking the closure whenever `host_ctx` is null, and `Arc::clone` keeps `B` alive across `f`.
    unsafe {
        super::run_direct_batch_ffi(
            !host_ctx.is_null(),
            cmds_ptr,
            cmds_len,
            out_failed_op,
            require_on_ok,
            on_ok,
            |cmds| {
                let backend = Arc::clone(&*host_ctx.cast::<Arc<B>>());
                f(backend.as_ref(), cmds)
            },
        )
    }
}

/// Runs a `submit_batch` op on an async-capable boxed host (`host_ctx = Box<Arc<BoxedAsyncHost<B>>>`),
/// cloning the `Arc<BoxedAsyncHost<B>>` before invoking `f(&B, cmds)` inside
/// [`super::run_direct_batch_ffi`].
///
/// # Safety
/// - When non-null, `host_ctx` must be a live pointer returned by [`into_boxed_async_ctx::<B>`].
/// - `cmds_ptr`, `cmds_len`, `out_failed_op`, and `on_ok` must satisfy [`super::run_direct_batch_ffi`].
#[allow(clippy::too_many_arguments)]
#[inline]
pub unsafe fn run_boxed_async_batch_op<B: ?Sized>(
    host_ctx: *mut c_void,
    cmds_ptr: *const u8,
    cmds_len: usize,
    out_failed_op: *mut u32,
    require_on_ok: bool,
    on_ok: Option<NvBytesSink>,
    f: impl FnOnce(&B, &[u8]) -> i32,
) -> i32 {
    // SAFETY: Forwarded caller contracts; `run_direct_batch_ffi` returns `NullHandle` before
    // invoking the closure whenever `host_ctx` is null, and `Arc::clone` keeps `BoxedAsyncHost<B>` alive.
    unsafe {
        super::run_direct_batch_ffi(
            !host_ctx.is_null(),
            cmds_ptr,
            cmds_len,
            out_failed_op,
            require_on_ok,
            on_ok,
            |cmds| {
                let holder = Arc::clone(&*host_ctx.cast::<Arc<BoxedAsyncHost<B>>>());
                f(holder.backend.as_ref(), cmds)
            },
        )
    }
}

/// Runs a synchronous op on a sync-only boxed host (`host_ctx = Box<Arc<B>>`) with null-handle
/// guard, `Arc::clone` keep-alive, and FFI `catch_unwind` boundary.
///
/// # Safety
/// When non-null, `host_ctx` must be a live pointer returned by [`into_boxed_sync_ctx::<B>`].
#[inline]
pub unsafe fn run_boxed_sync_op<B: ?Sized>(host_ctx: *mut c_void, f: impl FnOnce(&B) -> i32) -> i32 {
    if host_ctx.is_null() {
        return NvModStatus::NullHandle.as_i32();
    }
    super::catch_unwind_with(
        || {
            // SAFETY: Non-null `host_ctx` was created by `into_boxed_sync_ctx::<B>`.
            let backend = Arc::clone(unsafe { &*host_ctx.cast::<Arc<B>>() });
            f(backend.as_ref())
        },
        |_| (),
    )
    .unwrap_or(NvModStatus::InternalError.as_i32())
}

/// Runs an `on_surface_teardown` callback on a sync-only boxed host (`host_ctx = Box<Arc<B>>`)
/// with null-handle guard, `Arc::clone` keep-alive, and FFI `catch_unwind` boundary.
///
/// # Safety
/// When non-null, `host_ctx` must be a live pointer returned by [`into_boxed_sync_ctx::<B>`].
#[inline]
pub unsafe fn run_boxed_sync_teardown<B: ?Sized>(
    host_ctx: *mut c_void,
    surface: SurfaceToken,
    f: impl FnOnce(&B, SurfaceToken),
) {
    if host_ctx.is_null() {
        return;
    }
    let _ = super::catch_unwind_contained(|| {
        // SAFETY: Non-null `host_ctx` was created by `into_boxed_sync_ctx::<B>`.
        let backend = Arc::clone(unsafe { &*host_ctx.cast::<Arc<B>>() });
        f(backend.as_ref(), surface.canonicalize());
    });
}

/// Runs an `on_surface_teardown` callback on an async-capable boxed host
/// (`host_ctx = Box<Arc<BoxedAsyncHost<B>>>`) with null-handle guard, `Arc::clone` keep-alive,
/// and FFI `catch_unwind` boundary.
///
/// # Safety
/// When non-null, `host_ctx` must be a live pointer returned by [`into_boxed_async_ctx::<B>`].
#[inline]
pub unsafe fn run_boxed_async_teardown<B: ?Sized>(
    host_ctx: *mut c_void,
    surface: SurfaceToken,
    f: impl FnOnce(&B, SurfaceToken),
) {
    if host_ctx.is_null() {
        return;
    }
    let _ = super::catch_unwind_contained(|| {
        // SAFETY: Non-null `host_ctx` was created by `into_boxed_async_ctx::<B>`.
        let holder = Arc::clone(unsafe { &*host_ctx.cast::<Arc<BoxedAsyncHost<B>>>() });
        f(holder.backend.as_ref(), surface.canonicalize());
    });
}

/// Runs a synchronous op on an async-capable boxed host (`host_ctx = Box<Arc<BoxedAsyncHost<B>>>`)
/// with null-handle guard, `Arc::clone` keep-alive, and FFI `catch_unwind` boundary.
///
/// # Safety
/// When non-null, `host_ctx` must be a live pointer returned by [`into_boxed_async_ctx::<B>`].
#[inline]
pub unsafe fn run_boxed_async_sync_op<B: ?Sized>(
    host_ctx: *mut c_void,
    f: impl FnOnce(&B) -> i32,
) -> i32 {
    if host_ctx.is_null() {
        return NvModStatus::NullHandle.as_i32();
    }
    super::catch_unwind_with(
        || {
            // SAFETY: Non-null `host_ctx` was created by `into_boxed_async_ctx::<B>`.
            let holder = Arc::clone(unsafe { &*host_ctx.cast::<Arc<BoxedAsyncHost<B>>>() });
            f(holder.backend.as_ref())
        },
        |_| (),
    )
    .unwrap_or(NvModStatus::InternalError.as_i32())
}

/// Runs an asynchronous op on a [`BoxedAsyncHost<B>`] with null-handle guard, argument decoding,
/// single-shot [`DirectAsyncSender`] / [`crate::DirectAsyncStartScope`] panic isolation, and race-free
/// `Pending -> Active(bid) / Cancelled` cancellation tracking.
///
/// # Safety
/// - When non-null, `host_ctx` must be a live pointer returned by [`into_boxed_async_ctx::<B>`].
/// - `on_done` and `done_ctx` must satisfy the [`NvAsyncBytesDone`] C ABI contract.
#[allow(clippy::too_many_arguments)]
#[inline]
pub unsafe fn run_boxed_async_op<B, Args, R>(
    host_ctx: *mut c_void,
    request_id: u64,
    on_done: Option<NvAsyncBytesDone>,
    done_ctx: *mut c_void,
    decode_args: impl FnOnce() -> Result<Args, NvModStatus>,
    start: impl FnOnce(&B, Args, Box<dyn FnOnce(R) + Send>) -> Option<u64>,
    send_result: impl FnOnce(&mut DirectAsyncSender, R) + Send + 'static,
    cancel_backend: impl FnOnce(&B, u64),
) -> i32
where
    B: ?Sized + Send + Sync + 'static,
    R: 'static,
{
    if host_ctx.is_null() {
        return NvModStatus::NullHandle.as_i32();
    }
    super::catch_unwind_with(
        || {
            // SAFETY: Non-null `host_ctx` was created by `into_boxed_async_ctx::<B>`.
            let holder = Arc::clone(unsafe { &*host_ctx.cast::<Arc<BoxedAsyncHost<B>>>() });
            let args = match decode_args() {
                Ok(a) => a,
                Err(st) => return st.as_i32(),
            };
            let Some(done_fn) = on_done else {
                return NvModStatus::InvalidArg.as_i32();
            };
            let (mut sender, scope) = DirectAsyncSender::new(done_fn, done_ctx, request_id);
            let finished = Arc::new(AtomicBool::new(false));
            let id_guard = ActiveIdGuard {
                holder: Arc::clone(&holder),
                finished: Arc::clone(&finished),
                req_id: request_id,
            };
            let cb: Box<dyn FnOnce(R) + Send> = Box::new(move |res: R| {
                drop(id_guard);
                send_result(&mut sender, res);
            });
            {
                let mut map = holder.active_ids.lock().unwrap_or_else(|e| e.into_inner());
                if map.contains_key(&request_id) {
                    return NvModStatus::InvalidArg.as_i32();
                }
                map.insert(request_id, AsyncSlotState::Pending);
            }
            let call = catch_unwind(AssertUnwindSafe(|| {
                let bid_opt = start(holder.backend.as_ref(), args, cb);
                let cancel_now: Option<u64> = {
                    let mut map = holder.active_ids.lock().unwrap_or_else(|e| e.into_inner());
                    match bid_opt {
                        Some(bid) if !finished.load(Ordering::Acquire) => match map.get_mut(&request_id)
                        {
                            Some(slot @ AsyncSlotState::Pending) => {
                                *slot = AsyncSlotState::Active(bid);
                                None
                            }
                            Some(AsyncSlotState::Cancelled) => {
                                map.remove(&request_id);
                                Some(bid)
                            }
                            _ => {
                                map.remove(&request_id);
                                None
                            }
                        },
                        _ => {
                            map.remove(&request_id);
                            None
                        }
                    }
                };
                cancel_now
            }));
            match call {
                Ok(cancel_now) => {
                    if let Some(bid) = cancel_now {
                        // Isolate cancel panics after `start` has succeeded so `scope.finish(Ok(0))`
                        // still upholds `rc < 0 => on_done never fires`.
                        let _ = super::catch_unwind_contained(|| {
                            cancel_backend(holder.backend.as_ref(), bid);
                        });
                    }
                    scope.finish(Ok(NvModStatus::Ok.as_i32()))
                }
                Err(payload) => {
                    holder
                        .active_ids
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&request_id);
                    scope.finish(Err(payload))
                }
            }
        },
        |_| (),
    )
    .unwrap_or(NvModStatus::InternalError.as_i32())
}

/// Cancels an in-flight async request on a [`BoxedAsyncHost<B>`] (transitions `Pending -> Cancelled`
/// or removes `Active(bid)` and invokes `cancel_backend(backend, bid)` strictly outside the lock).
///
/// # Safety
/// When non-null, `host_ctx` must be a live pointer returned by [`into_boxed_async_ctx::<B>`].
#[inline]
pub unsafe fn run_boxed_cancel<B: ?Sized>(
    host_ctx: *mut c_void,
    request_id: u64,
    cancel_backend: impl FnOnce(&B, u64),
) {
    if host_ctx.is_null() {
        return;
    }
    let _ = super::catch_unwind_contained(|| {
        // SAFETY: Non-null `host_ctx` was created by `into_boxed_async_ctx::<B>`.
        let holder = Arc::clone(unsafe { &*host_ctx.cast::<Arc<BoxedAsyncHost<B>>>() });
        let bid_opt: Option<u64> = {
            let mut map = holder.active_ids.lock().unwrap_or_else(|e| e.into_inner());
            match map.get_mut(&request_id) {
                Some(slot @ AsyncSlotState::Pending) => {
                    *slot = AsyncSlotState::Cancelled;
                    None
                }
                Some(AsyncSlotState::Active(bid)) => {
                    let id = *bid;
                    map.remove(&request_id);
                    Some(id)
                }
                _ => None,
            }
        };
        if let Some(bid) = bid_opt {
            cancel_backend(holder.backend.as_ref(), bid);
        }
    });
}

// ============================================================================
// Shared C-ABI argument decoding & sync/async result delivery helpers
// ============================================================================

/// Decodes an optional UTF-8 string direct-FFI argument (`is_some: 0|1`, `(ptr, len)`).
///
/// # Safety
/// When `is_some == 1`, `(ptr, len)` must satisfy [`super::sink_bytes`] preconditions.
#[inline]
pub unsafe fn direct_opt_str_arg(
    is_some: u8,
    ptr: *const u8,
    len: usize,
) -> Result<Option<String>, NvModStatus> {
    match is_some {
        0 => Ok(None),
        1 => {
            // SAFETY: Forwarded caller contract.
            let s = unsafe { direct_str_arg(ptr, len) }?;
            Ok(Some(String::from(s)))
        }
        _ => Err(NvModStatus::InvalidArg),
    }
}

/// Decodes an optional byte-slice direct-FFI argument (`is_some: 0|1`, `(ptr, len)`).
///
/// # Safety
/// When `is_some == 1`, `(ptr, len)` must satisfy [`super::sink_bytes`] preconditions.
#[inline]
pub unsafe fn direct_opt_bytes_arg(
    is_some: u8,
    ptr: *const u8,
    len: usize,
) -> Result<Option<Vec<u8>>, NvModStatus> {
    match is_some {
        0 => Ok(None),
        1 => {
            // SAFETY: Forwarded caller contract.
            let b = unsafe { direct_bytes_arg(ptr, len) }?;
            Ok(Some(b.to_vec()))
        }
        _ => Err(NvModStatus::InvalidArg),
    }
}

/// Decodes a wire-encoded direct-FFI argument `(ptr, len)` via `NvDecode::decode_exact`.
///
/// # Safety
/// `(ptr, len)` must satisfy [`super::sink_bytes`] preconditions.
#[inline]
pub unsafe fn direct_wire_arg<T: NvDecode>(
    ptr: *const u8,
    len: usize,
) -> Result<T, NvModStatus> {
    // SAFETY: Forwarded caller contract.
    let raw = unsafe { direct_bytes_arg(ptr, len) }?;
    T::decode_exact(raw).map_err(|_| NvModStatus::InvalidArg)
}

/// Writes a POD `ok` value into `out_ok` and returns `NvModStatus::Ok` (or `InvalidArg` if null).
///
/// # Safety
/// When non-null, `out_ok` must be valid for a write of `T`.
#[inline]
pub unsafe fn deliver_sync_pod<T>(out_ok: *mut T, val: T) -> i32 {
    if out_ok.is_null() {
        return NvModStatus::InvalidArg.as_i32();
    }
    // SAFETY: Non-null caller-provided out-pointer.
    unsafe { *out_ok = val };
    NvModStatus::Ok.as_i32()
}

/// Writes `Option<T>` into `out_ok` (`Some` -> `Ok`, `None` -> `OkNone`).
///
/// # Safety
/// When `val` is `Some` and `out_ok` is non-null, `out_ok` must be valid for a write of `T`.
#[inline]
pub unsafe fn deliver_sync_opt_pod<T>(out_ok: *mut T, val: Option<T>) -> i32 {
    match val {
        Some(v) => {
            // SAFETY: Forwarded caller contract for `out_ok`.
            unsafe { deliver_sync_pod(out_ok, v) }
        }
        None => NvModStatus::OkNone.as_i32(),
    }
}

/// Delivers raw bytes through a sync `on_ok` sink (`Ok` if present, `InvalidArg` if `None`).
///
/// # Safety
/// `on_ok` and `ok_ctx` must satisfy the [`NvBytesSink`] C ABI contract.
#[inline]
pub unsafe fn deliver_sync_bytes(
    on_ok: Option<NvBytesSink>,
    ok_ctx: *mut c_void,
    bytes: &[u8],
) -> i32 {
    // SAFETY: Forwarded caller contract.
    if unsafe { invoke_bytes_sink(on_ok, ok_ctx, bytes) } {
        NvModStatus::Ok.as_i32()
    } else {
        NvModStatus::InvalidArg.as_i32()
    }
}

/// Delivers `Option<T: AsRef<[u8]>>` through a sync `on_ok` sink (`Some` -> `Ok`, `None` -> `OkNone`).
///
/// # Safety
/// `on_ok` and `ok_ctx` must satisfy the [`NvBytesSink`] C ABI contract.
#[inline]
pub unsafe fn deliver_sync_opt_bytes<T: AsRef<[u8]>>(
    on_ok: Option<NvBytesSink>,
    ok_ctx: *mut c_void,
    val: Option<T>,
) -> i32 {
    match val {
        Some(v) => {
            // SAFETY: Forwarded caller contract for `(on_ok, ok_ctx)`.
            unsafe { deliver_sync_bytes(on_ok, ok_ctx, v.as_ref()) }
        }
        None => NvModStatus::OkNone.as_i32(),
    }
}

/// Stack-first encodes a wire value and delivers it through a sync `on_ok` sink.
///
/// # Safety
/// `on_ok` and `ok_ctx` must satisfy the [`NvBytesSink`] C ABI contract.
#[inline]
pub unsafe fn deliver_sync_wire(
    on_ok: Option<NvBytesSink>,
    ok_ctx: *mut c_void,
    encode: impl FnOnce(&mut StackWriter<'_>) -> Result<(), CodecError>,
) -> i32 {
    match nativeview_codec::with_stack_writer::<512, _>(encode, |b| {
        // SAFETY: Forwarded caller contract for `(on_ok, ok_ctx)`.
        unsafe { invoke_bytes_sink(on_ok, ok_ctx, b) }
    }) {
        Ok(true) => NvModStatus::Ok.as_i32(),
        Ok(false) => NvModStatus::InvalidArg.as_i32(),
        Err(_) => NvModStatus::Codec.as_i32(),
    }
}

/// Stack-first encodes an optional wire value and delivers it through a sync `on_ok` sink.
///
/// # Safety
/// `on_ok` and `ok_ctx` must satisfy the [`NvBytesSink`] C ABI contract.
#[inline]
pub unsafe fn deliver_sync_opt_wire<T>(
    on_ok: Option<NvBytesSink>,
    ok_ctx: *mut c_void,
    val: Option<T>,
    encode: impl FnOnce(T, &mut StackWriter<'_>) -> Result<(), CodecError>,
) -> i32 {
    match val {
        None => NvModStatus::OkNone.as_i32(),
        Some(v) => {
            // SAFETY: Forwarded caller contract for `(on_ok, ok_ctx)`.
            unsafe { deliver_sync_wire(on_ok, ok_ctx, |w| encode(v, w)) }
        }
    }
}

/// Delivers a UTF-8 error message through `on_err` and returns `NvModStatus::ErrMessage`.
///
/// # Safety
/// `on_err` and `err_ctx` must satisfy the [`NvBytesSink`] C ABI contract.
#[inline]
pub unsafe fn deliver_sync_err_string(
    on_err: Option<NvBytesSink>,
    err_ctx: *mut c_void,
    msg: &str,
) -> i32 {
    // SAFETY: Forwarded caller contract.
    let _ = unsafe { invoke_bytes_sink(on_err, err_ctx, msg.as_bytes()) };
    NvModStatus::ErrMessage.as_i32()
}

/// Delivers an `Option<T: AsRef<[u8]>>` async ok value through `sender`.
#[inline]
pub fn send_async_opt_bytes<T: AsRef<[u8]>>(sender: &mut DirectAsyncSender, val: Option<T>) {
    match val {
        Some(v) => sender.send(NvModStatus::Ok.as_i32(), v.as_ref()),
        None => sender.send(NvModStatus::OkNone.as_i32(), &[]),
    }
}

/// Stack-first encodes an async ok value and sends it through `sender`.
#[inline]
pub fn send_async_wire(
    sender: &mut DirectAsyncSender,
    encode: impl FnOnce(&mut StackWriter<'_>) -> Result<(), CodecError>,
) {
    if nativeview_codec::with_stack_writer::<512, _>(encode, |b| {
        sender.send(NvModStatus::Ok.as_i32(), b);
    })
    .is_err()
    {
        sender.send(NvModStatus::Codec.as_i32(), &[]);
    }
}

/// Stack-first encodes an optional async ok value and sends it through `sender`.
#[inline]
pub fn send_async_opt_wire<T>(
    sender: &mut DirectAsyncSender,
    val: Option<T>,
    encode: impl FnOnce(T, &mut StackWriter<'_>) -> Result<(), CodecError>,
) {
    match val {
        None => sender.send(NvModStatus::OkNone.as_i32(), &[]),
        Some(v) => send_async_wire(sender, |w| encode(v, w)),
    }
}

/// Sends a negative custom error code (or `Codec` if non-negative) through `sender`.
#[inline]
pub fn send_async_err_code(sender: &mut DirectAsyncSender, code: i32) {
    sender.send(
        if code < 0 {
            code
        } else {
            NvModStatus::Codec.as_i32()
        },
        &[],
    );
}

/// Dispatches `Result<T, E>` into sync ok/err delivery closures in one expression.
#[inline]
pub fn deliver_sync_result<T, E>(
    res: Result<T, E>,
    deliver_ok: impl FnOnce(T) -> i32,
    deliver_err: impl FnOnce(E) -> i32,
) -> i32 {
    match res {
        Ok(ok) => deliver_ok(ok),
        Err(err) => deliver_err(err),
    }
}

/// Dispatches `Result<T, E>` into async ok/err sender closures in one expression.
#[inline]
pub fn send_async_result<T, E>(
    sender: &mut DirectAsyncSender,
    res: Result<T, E>,
    send_ok: impl FnOnce(&mut DirectAsyncSender, T),
    send_err: impl FnOnce(&mut DirectAsyncSender, E),
) {
    match res {
        Ok(ok) => send_ok(sender, ok),
        Err(err) => send_err(sender, err),
    }
}
