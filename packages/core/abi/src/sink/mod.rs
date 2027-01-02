//! Direct-FFI callback-sink C-ABI types ([`SurfaceToken`], [`NvBytesSink`], [`NvAsyncBytesDone`])
//! and panic-safe, re-entrancy-safe Rust trampoline helpers ([`with_bytes_sink`],
//! [`try_with_bytes_sink`], [`with_bytes_sink_once`], [`try_with_bytes_sink_once`],
//! [`AsyncBytesDoneGuard`], [`into_async_bytes_done`], [`invoke_bytes_sink`],
//! [`invoke_async_bytes_done`], [`sink_bytes`]).
//!
//! Lives outside `feature = "wire"` so `--no-default-features` builds (no `serde`) can use direct
//! callback-sink FFI with zero heap allocation on the synchronous fast path.

mod async_guard;
mod batch;
mod boxed_host;
mod bridges;
mod direct;
mod lease;
mod owned_ops;
mod panic;
mod protocol;
mod registry;
mod rust_module;
mod wasm_host;
mod wire;

use core::any::Any;
use core::cell::{Cell, UnsafeCell};
use core::ffi::c_void;
use core::fmt;
use core::mem::{align_of, offset_of, size_of};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

use nativeview_abi_macros::NvAbi;

use crate::id::SurfaceId;

pub use async_guard::{into_async_bytes_done, invoke_async_bytes_done, AsyncBytesDoneGuard};
#[cfg(not(target_arch = "wasm32"))]
pub use bridges::{
    direct_async_copy_after_start, direct_async_copy_create, direct_async_copy_trampoline,
    direct_async_release_buf,
};
#[cfg(target_arch = "wasm32")]
pub use bridges::{
    wasm_async_done_trampoline, wasm_bytes_sink_trampoline, wasm_direct_alloc, wasm_direct_free,
};
pub(crate) use batch::BATCH_ABI_CONSTS;
pub use batch::{
    is_batch_op_status, is_batch_protocol_status, next_batch_gen, read_batch_header,
    write_batch_header, BatchError, BatchReadError, BatchReplyToken, NV_DIRECT_BATCH_HEADER_SIZE,
    NV_DIRECT_BATCH_MAX_BYTES, NV_DIRECT_BATCH_MAX_OPS, NV_DIRECT_BATCH_NO_OP_INDEX,
    NV_DIRECT_BATCH_VERSION, NV_DIRECT_METHOD_SUBMIT_BATCH,
};
pub use batch::replies::{BatchReplyTable, BatchReplyWriter, OwnedBatchReplies};
pub use batch::builder::{BatchOpDecode, DirectBatchBuf, DirectBatchIter};
pub use batch::call::{
    batch_err_to_ffi_status, decode_wire_batch_reply, direct_call_batch_raw_replies,
    direct_call_batch_raw_replies_string_err, direct_call_batch_replies,
    direct_call_batch_replies_string_err, direct_call_batch_void,
    direct_call_batch_void_string_err, finish_direct_batch_replies, run_direct_batch_ffi,
    set_current_batch_op, write_wire_batch_err,
};
pub use boxed_host::{
    deliver_sync_bytes, deliver_sync_err_string, deliver_sync_opt_bytes, deliver_sync_opt_pod,
    deliver_sync_opt_wire, deliver_sync_pod, deliver_sync_result, deliver_sync_wire,
    direct_opt_bytes_arg, direct_opt_str_arg, direct_wire_arg, drop_boxed_arc,
    drop_boxed_async_ctx, into_boxed_async_ctx, into_boxed_sync_ctx, run_boxed_async_batch_op,
    run_boxed_async_op, run_boxed_async_sync_op, run_boxed_cancel, run_boxed_sync_batch_op,
    run_boxed_async_teardown, run_boxed_sync_op, run_boxed_sync_teardown, send_async_err_code,
    send_async_opt_bytes, send_async_opt_wire,
    send_async_result, send_async_wire, BoxedAsyncHost,
};
pub(crate) use direct::{SINK_ABI_CALLBACKS, SINK_ABI_CONSTS};
pub use direct::{
    DirectOpsHeader, NvAsyncBytesDone, NvBytesSink, NvDirectAllocAsyncFn,
    NvDirectCancelAsyncFn, NvDirectCancelFn, NvDirectEventSink, NvDirectEventSinkFn,
    NvDirectGetHostOpsFn, NvDirectHostApi, NvDirectHostEnv, NvDirectRegisterOpsFn,
    NvDirectRegisterWireBridgeFn, NvDirectSurfaceTeardownFn, NvDirectUnregisterOpsFn,
    NvDirectWakeFn, NvDirectWireBridgeFn, NvModStatus, NV_DIRECT_ABI_VERSION,
    NV_DIRECT_EVENT_FLAG_RETAINED, NV_DIRECT_OPS_FLAG_SURFACE_SCOPED, NV_IFACE_DIRECT_HOST,
};
pub use direct::async_call::{
    decode_gen_slot_id, direct_static_async_done, encode_gen_slot_id, DirectAsyncSender,
    DirectAsyncStartScope, DirectStaticAsyncHub, StaticAsyncCallback,
};
pub use direct::client::{
    decode_async_opt_string_err_payload, decode_async_string_err_payload,
    direct_call_string_err_status, AsyncRouteSlot, DirectAsyncRoute, DirectClient,
    DirectClientCore, DirectHostOps,
};
pub use direct::handle::{DirectHandle, HandleGuard};
pub use direct::event::{
    decode_event, decode_opt_raw_bytes_event, decode_raw_str_event, emit_encoded_event, emit_event,
    emit_opt_raw_event, DirectEvent,
};
pub use owned_ops::OwnedHostOps;
pub use panic::{
    catch_unwind_contained, catch_unwind_with, drop_contained, drop_panic_payload,
    format_panic_payload, format_panic_payload_or,
};
pub use protocol::{
    decode_async_opt_payload, decode_async_payload, direct_bool_arg, direct_bytes_arg,
    direct_call_bytes_sink, direct_call_opt_bytes_sink, direct_call_opt_string_err_bytes_sink,
    direct_call_string_err_bytes_sink, direct_check_opt_status, direct_check_status,
    direct_str_arg, LocalAsyncCallback, LocalAsyncTable,
};
pub use lease::{HostOpsKeepAlive, HostOpsLease, UnregisteredOps};
pub use registry::{
    get_direct_host_ops, global_direct_env, register_direct_host_ops, DirectHostRegistry,
};
pub use rust_module::{
    borrow_rust_service_state, dispatch_rust_async_wire, dispatch_rust_sync_wire,
    rust_module_event_sink, set_rust_module_event_sink, RuntimeServiceSlot, RustServiceHandle,
    RustServiceOps, RustWireResponder,
};
pub use wasm_host::{
    wasm_host_clock_ms, wasm_host_log, wasm_host_wake, WasmHostSyscalls, WasmHostTransport,
    WasmPushEventFn, WASM_HOST_REQ_ID_BIT, WASM_HOST_SCRATCH_BYTES,
};
pub use wire::bridge::{
    decode_opt_raw_bytes_ref, decode_opt_raw_str_ref, read_validated_wire_slice,
    register_direct_wire_bridge, register_wire_bridge_for, run_wire_to_direct,
    validate_wire_exact, wire_option_async_done_trampoline, wire_to_direct_call_async,
    wire_to_direct_reply_ok, wire_to_direct_sync_status, DirectWireBridgeRegistry,
};
pub use wire::client::{
    wire_decode_empty, wire_decode_exact, wire_decode_opt_raw_bytes, wire_decode_raw_str,
    wire_dispatch_async_opt_raw, wire_dispatch_async_raw, wire_dispatch_async_reply,
    wire_dispatch_async_void, wire_dispatch_batch_replies, wire_dispatch_batch_void,
    wire_map_transport_err_string, wire_reply_encoded, wire_reply_fixed, wire_reply_opt_bytes,
    WireClientCore,
};

/// Reload-safe 8-byte C-ABI POD token binding a [`SurfaceId`] to its monotonic `reload_gen`.
///
/// Encoding the reload generation directly in the type prevents stale asynchronous host callbacks
/// from delivery into a reloaded or recreated surface generation.
///
/// # Canonical Null Invariant
/// Every Rust constructor and decoder enforces `surface_id.is_null() => reload_gen == 0`, so
/// `token.is_null() <=> token == SurfaceToken::NULL`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, NvAbi)]
#[nativeview_abi(name = "NvSurfaceToken", size = 8)]
pub struct SurfaceToken {
    /// Generational surface identifier (`SurfaceId::NULL` when unbound).
    #[nativeview_abi(offset = 0, c_type = "NvSurfaceId")]
    pub surface_id: SurfaceId,
    /// Monotonic hot-reload / mount generation for `surface_id` (always `0` when null).
    #[nativeview_abi(offset = 4)]
    pub reload_gen: u32,
}

const _: () = {
    assert!(size_of::<SurfaceToken>() == 8);
    assert!(align_of::<SurfaceToken>() == 4);
    assert!(offset_of!(SurfaceToken, surface_id) == 0);
    assert!(offset_of!(SurfaceToken, reload_gen) == 4);
};

impl SurfaceToken {
    /// Unbound / null surface token (`SurfaceId::NULL`, generation `0`).
    pub const NULL: Self = Self {
        surface_id: SurfaceId::NULL,
        reload_gen: 0,
    };

    /// Constructs a canonical [`SurfaceToken`]; any null `surface_id` canonicalizes to
    /// [`Self::NULL`] (`reload_gen == 0`).
    #[must_use]
    #[inline(always)]
    pub const fn new(surface_id: SurfaceId, reload_gen: u32) -> Self {
        let surface_id = SurfaceId::from_raw_or_null(surface_id.raw());
        if surface_id.is_null() {
            Self::NULL
        } else {
            Self {
                surface_id,
                reload_gen,
            }
        }
    }

    /// Returns `true` when `surface_id` is [`SurfaceId::NULL`].
    #[must_use]
    #[inline(always)]
    pub const fn is_null(self) -> bool {
        self.surface_id.is_null()
    }

    /// Canonicalizes an FFI-received token so any index-`0` `SurfaceId` bit pattern becomes
    /// [`Self::NULL`] (forcing `reload_gen == 0`).
    #[must_use]
    #[inline(always)]
    pub const fn canonicalize(self) -> Self {
        let surface_id = SurfaceId::from_raw_or_null(self.surface_id.raw());
        if surface_id.is_null() {
            Self::NULL
        } else {
            Self {
                surface_id,
                reload_gen: self.reload_gen,
            }
        }
    }

    /// Returns `true` when `caller` is authorized to access a resource owned by `self`
    /// (unbound/null caller or owner, or exact canonical match).
    #[must_use]
    #[inline(always)]
    pub const fn matches_caller(self, caller: Self) -> bool {
        let caller = caller.canonicalize();
        caller.is_null() || self.is_null() || self.surface_id.raw() == caller.surface_id.raw() && self.reload_gen == caller.reload_gen
    }

    /// Advances `reload_gen` by one (wrapping) for a live token, or returns [`Self::NULL`] if
    /// `self` is null (preserving `SurfaceToken::NULL.next_reload() == SurfaceToken::NULL`).
    #[must_use]
    #[inline(always)]
    pub const fn next_reload(self) -> Self {
        let canon = self.canonicalize();
        if canon.is_null() {
            Self::NULL
        } else {
            Self {
                surface_id: canon.surface_id,
                reload_gen: canon.reload_gen.wrapping_add(1),
            }
        }
    }

    /// Returns `true` iff `self` is non-null and matches `active` in both `surface_id` and
    /// `reload_gen` (rejecting stale callbacks from prior reloads or destroyed surfaces).
    #[must_use]
    #[inline(always)]
    pub const fn is_live_for(self, active: Self) -> bool {
        !self.is_null()
            && self.surface_id.raw() == active.surface_id.raw()
            && self.reload_gen == active.reload_gen
    }

    /// Packs a canonicalized `(surface_id, reload_gen)` losslessly into a 64-bit owner tag.
    #[must_use]
    #[inline(always)]
    pub const fn to_u64(self) -> u64 {
        let canon = self.canonicalize();
        (canon.surface_id.raw() as u64) | ((canon.reload_gen as u64) << 32)
    }

    /// Unpacks a 64-bit owner tag into a canonicalized [`SurfaceToken`] (`surface_id.is_null() =>
    /// Self::NULL`).
    #[must_use]
    #[inline(always)]
    pub const fn from_u64(raw: u64) -> Self {
        let surface_id = SurfaceId::from_raw_or_null(raw as u32);
        if surface_id.is_null() {
            Self::NULL
        } else {
            Self {
                surface_id,
                reload_gen: (raw >> 32) as u32,
            }
        }
    }
}

/// Protocol violation observed while receiving bytes through [`NvBytesSink`] or
/// [`NvAsyncBytesDone`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BytesSinkError {
    /// Foreign callee delivered a corrupt `(ptr, len)` pair (`(NULL, len > 0)` or
    /// `len > isize::MAX`).
    CorruptSlice {
        /// Reported byte length accompanying the corrupt pointer/slice.
        len: usize,
    },
    /// Foreign callee invoked a synchronous [`NvBytesSink`] re-entrantly while an earlier
    /// invocation of the same sink was still active on the stack.
    Reentrant,
    /// Foreign callee invoked a single-shot synchronous sink ([`with_bytes_sink_once`]) more than
    /// once.
    DuplicateCall,
}

impl fmt::Display for BytesSinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CorruptSlice { len } => {
                write!(f, "corrupt C-ABI byte slice delivered to sink (len={len})")
            }
            Self::Reentrant => {
                f.write_str("re-entrant invocation of synchronous NvBytesSink rejected")
            }
            Self::DuplicateCall => {
                f.write_str("duplicate invocation of single-shot NvBytesSink rejected")
            }
        }
    }
}

impl std::error::Error for BytesSinkError {}

/// Validates a raw C-ABI `(ptr, len)` pair into a borrowed Rust byte slice, returning `None` on
/// a null pointer with `len > 0` or `len > isize::MAX`.
///
/// # Safety
/// When `len > 0` and `ptr` is non-null with `len <= isize::MAX as usize`, `ptr` must point to a
/// single allocated object containing at least `len` initialized `u8` bytes that remain valid for
/// reads and unmutated for the entire lifetime `'a`.
#[must_use]
#[inline]
pub unsafe fn sink_bytes<'a>(ptr: *const u8, len: usize) -> Option<&'a [u8]> {
    // SAFETY: Caller guarantees `ptr` points to a single allocated object of `len` initialized,
    // immutable bytes for `'a` when `len > 0`.
    unsafe { crate::value::guarded_slice(ptr, len) }
}

struct BytesSinkState<F> {
    entered: Cell<bool>,
    allow_multiple: bool,
    calls: Cell<u32>,
    panicked: Cell<bool>,
    violation: Cell<Option<BytesSinkError>>,
    panic: Cell<Option<Box<dyn Any + Send>>>,
    on_bytes: UnsafeCell<F>,
}

struct ReentrancyGuard<'a>(&'a Cell<bool>);

impl Drop for ReentrancyGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        self.0.set(false);
    }
}

unsafe extern "C" fn bytes_sink_trampoline<F: FnMut(&[u8])>(
    user_ctx: *mut c_void,
    ptr: *const u8,
    len: usize,
) {
    if user_ctx.is_null() {
        return;
    }
    // SAFETY: `run_bytes_sink` keeps `BytesSinkState<F>` alive on the calling thread's stack for
    // the entire synchronous foreign call and only ever exposes shared `&BytesSinkState<F>`
    // references (interior mutability via `Cell` / `UnsafeCell`), avoiding `&mut` aliasing UB on
    // re-entrant foreign calls.
    let state = unsafe { &*(user_ctx as *const BytesSinkState<F>) };
    if state.entered.replace(true) {
        if state.violation.get().is_none() {
            state.violation.set(Some(BytesSinkError::Reentrant));
        }
        return;
    }
    let _entered_guard = ReentrancyGuard(&state.entered);

    if state.panicked.get() || state.violation.get().is_some() {
        return;
    }
    // SAFETY: Foreign callee guarantees `(ptr, len)` satisfies `sink_bytes` preconditions for the
    // duration of this callback when structurally valid.
    let Some(bytes) = (unsafe { sink_bytes(ptr, len) }) else {
        if state.violation.get().is_none() {
            state
                .violation
                .set(Some(BytesSinkError::CorruptSlice { len }));
        }
        return;
    };
    let prev_calls = state.calls.get();
    if !state.allow_multiple && prev_calls > 0 {
        if state.violation.get().is_none() {
            state.violation.set(Some(BytesSinkError::DuplicateCall));
        }
        return;
    }
    state.calls.set(prev_calls.saturating_add(1));

    // SAFETY: `entered` transitioned `false -> true` above (reset by `_entered_guard`) and the
    // `NvBytesSink` contract is strictly single-threaded, so `&mut *state.on_bytes.get()` is
    // uniquely borrowed for this invocation.
    let on_bytes = unsafe { &mut *state.on_bytes.get() };
    if let Err(payload) = catch_unwind(AssertUnwindSafe(|| on_bytes(bytes))) {
        state.panicked.set(true);
        state.panic.set(Some(payload));
    }
}

#[inline]
fn run_bytes_sink<F, R>(
    allow_multiple: bool,
    on_bytes: F,
    call: impl FnOnce(NvBytesSink, *mut c_void) -> R,
) -> Result<R, BytesSinkError>
where
    F: FnMut(&[u8]),
{
    let state = BytesSinkState {
        entered: Cell::new(false),
        allow_multiple,
        calls: Cell::new(0),
        panicked: Cell::new(false),
        violation: Cell::new(None),
        panic: Cell::new(None),
        on_bytes: UnsafeCell::new(on_bytes),
    };
    let ctx_ptr = (&state as *const BytesSinkState<F>)
        .cast_mut()
        .cast::<c_void>();
    let result = call(bytes_sink_trampoline::<F>, ctx_ptr);
    if let Some(payload) = state.panic.into_inner() {
        resume_unwind(payload);
    }
    if let Some(violation) = state.violation.get() {
        return Err(violation);
    }
    Ok(result)
}

/// Exposes a Rust `FnMut(&[u8])` closure as a synchronous, single-threaded, non-reentrant,
/// call-scoped C-ABI `(NvBytesSink, *mut c_void)` pair for the duration of `call`.
///
/// - **Zero heap allocation** on the non-panicking fast path.
/// - **Panic-safe across `extern "C"`**: any panic inside `on_bytes` is caught inside the C
///   trampoline (preventing UB across FFI) and resumed cleanly once `call` returns to Rust.
/// - **Explicit protocol errors**: `(NULL, 0)` delivers `&[]`; `(NULL, len > 0)`,
///   `len > isize::MAX`, or re-entrant invocation returns `Err(BytesSinkError::...)` instead of
///   silently delivering an empty reply.
#[inline]
pub fn with_bytes_sink<F, R>(
    on_bytes: F,
    call: impl FnOnce(NvBytesSink, *mut c_void) -> R,
) -> Result<R, BytesSinkError>
where
    F: FnMut(&[u8]),
{
    run_bytes_sink(true, on_bytes, call)
}

/// Fallible companion to [`with_bytes_sink`] flattening [`BytesSinkError`] into caller error `E`.
#[inline]
pub fn try_with_bytes_sink<F, R, E>(
    on_bytes: F,
    call: impl FnOnce(NvBytesSink, *mut c_void) -> Result<R, E>,
) -> Result<R, E>
where
    F: FnMut(&[u8]),
    E: From<BytesSinkError>,
{
    match with_bytes_sink(on_bytes, call) {
        Ok(inner) => inner,
        Err(violation) => Err(E::from(violation)),
    }
}

/// Single-shot companion to [`with_bytes_sink`] taking `FnOnce(&[u8])` and rejecting duplicate
/// foreign invocations with [`BytesSinkError::DuplicateCall`].
#[inline]
pub fn with_bytes_sink_once<F, R>(
    on_bytes: F,
    call: impl FnOnce(NvBytesSink, *mut c_void) -> R,
) -> Result<R, BytesSinkError>
where
    F: FnOnce(&[u8]),
{
    let mut slot = Some(on_bytes);
    run_bytes_sink(
        false,
        move |bytes| {
            if let Some(f) = slot.take() {
                f(bytes);
            }
        },
        call,
    )
}

/// Fallible single-shot companion to [`with_bytes_sink_once`] flattening [`BytesSinkError`] into
/// caller error `E`.
#[inline]
pub fn try_with_bytes_sink_once<F, R, E>(
    on_bytes: F,
    call: impl FnOnce(NvBytesSink, *mut c_void) -> Result<R, E>,
) -> Result<R, E>
where
    F: FnOnce(&[u8]),
    E: From<BytesSinkError>,
{
    match with_bytes_sink_once(on_bytes, call) {
        Ok(inner) => inner,
        Err(violation) => Err(E::from(violation)),
    }
}

/// Delivers `bytes` to a foreign C-ABI [`NvBytesSink`] callback, normalizing empty slices to
/// `(NULL, 0)` so no dangling non-null pointer ever crosses FFI. Returns `false` if `sink` is `None`.
///
/// # Safety
/// When `sink` is `Some(f)`, `f` and `user_ctx` must satisfy the [`NvBytesSink`] C ABI contract
/// for this synchronous call.
#[inline]
pub unsafe fn invoke_bytes_sink(
    sink: Option<NvBytesSink>,
    user_ctx: *mut c_void,
    bytes: &[u8],
) -> bool {
    let Some(f) = sink else {
        return false;
    };
    let ptr = crate::slab_ptr(bytes);
    // SAFETY: Forwarded caller contract; `(ptr, bytes.len())` is valid (`NULL` when empty).
    unsafe { f(user_ctx, ptr, bytes.len()) };
    true
}

/// Drops a `Box`-allocated opaque C handle inside a contained panic boundary, ignoring null pointers.
///
/// # Safety
/// `ptr` must be null or a pointer created by `Box::into_raw` not yet destroyed.
pub unsafe fn destroy_boxed_handle<T>(ptr: *mut T) {
    if !ptr.is_null() {
        // SAFETY: caller transfers ownership of a live `Box::into_raw` allocation.
        let _ = drop_contained(unsafe { Box::from_raw(ptr) });
    }
}
