//! Shared runtime-router service registration and load-time dynamic-link helpers for
//! `impl = "rust"` capability modules.
//!
//! Every `impl = "rust"` module (`http`, `storage`, and Phase-5 services) compiles into its own
//! dynamic library (`libnativeview_<cap>.{dylib,so,dll}`) that links the single shared
//! `libnv_runtime` dynamically and registers its `(ops, wire_bridge)` pair on `libnv_runtime`'s
//! router at library load time — duplicating zero runtime, transport, or host-registry code.

use core::ffi::c_void;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

use nativeview_codec::TransportError;

use super::direct::{
    DirectOpsHeader, NvAsyncBytesDone, NvDirectEventSink, NvDirectEventSinkFn,
    NvDirectRegisterOpsFn, NvDirectRegisterWireBridgeFn, NvDirectUnregisterOpsFn,
    NvDirectWireBridgeFn, NvModStatus, NV_DIRECT_ABI_VERSION,
};
use super::registry::DirectHostRegistry;
use super::wire::bridge::DirectWireBridgeRegistry;
use super::{sink_bytes, SurfaceToken};
use crate::id::InterfaceId;

/// Minimal C-ABI host ops table shared by every `impl = "rust"` runtime service:
/// [`DirectOpsHeader`] at offset 0 followed by an opaque `Arc<T>` raw pointer (`host_ctx`) at
/// offset 24.
#[repr(C)]
pub struct RustServiceOps {
    /// Standard Direct-FFI ops header (`abi_version`, `struct_size`, `interface_id`, `schema_hash`).
    pub header: DirectOpsHeader,
    /// Opaque `Arc::into_raw` pointer to the module's thread-safe `T: Send + Sync + 'static` state.
    pub host_ctx: *mut c_void,
}

// SAFETY: `RustServiceOps` stores an immutable `DirectOpsHeader` and an `Arc::into_raw` pointer
// created exclusively from `Arc<T>` where `T: Send + Sync + 'static`.
unsafe impl Send for RustServiceOps {}
// SAFETY: Shared references never mutate `RustServiceOps`.
unsafe impl Sync for RustServiceOps {}

unsafe fn drop_arc_ctx<T: Send + Sync + 'static>(ctx: *mut c_void) {
    if !ctx.is_null() {
        // SAFETY: `ctx` was produced by `Arc::into_raw::<T>` inside `RustServiceHandle::new`.
        unsafe { drop(Arc::from_raw(ctx.cast::<T>())) };
    }
}

/// Owned handle pinning a [`RustServiceOps`] table for registration with `libnv_runtime` via
/// `nv_runtime_register_host_ops` + `nv_runtime_register_wire_bridge`.
///
/// The caller must unregister the handle (draining all active host-ops leases) before dropping it.
pub struct RustServiceHandle {
    ops: Box<RustServiceOps>,
    drop_ctx: unsafe fn(*mut c_void),
    interface_id: InterfaceId,
    schema_hash: u64,
    wire_bridge: NvDirectWireBridgeFn,
}

// SAFETY: `ops` is uniquely owned and `host_ctx` holds an `Arc<T>` with `T: Send + Sync`.
unsafe impl Send for RustServiceHandle {}

impl RustServiceHandle {
    /// Creates an unregistered ops handle backed by `state` and dispatched via `wire_bridge`.
    #[must_use]
    pub fn new<T: Send + Sync + 'static>(
        interface_id: InterfaceId,
        schema_hash: u64,
        state: Arc<T>,
        wire_bridge: NvDirectWireBridgeFn,
    ) -> Self {
        let host_ctx = Arc::into_raw(state).cast_mut().cast::<c_void>();
        let ops = Box::new(RustServiceOps {
            header: DirectOpsHeader {
                abi_version: NV_DIRECT_ABI_VERSION,
                struct_size: size_of::<RustServiceOps>() as u32,
                interface_id,
                reserved: 0,
                schema_hash,
            },
            host_ctx,
        });
        Self {
            ops,
            drop_ctx: drop_arc_ctx::<T>,
            interface_id,
            schema_hash,
            wire_bridge,
        }
    }

    /// Raw pointer to pass to `nv_runtime_register_host_ops` / `nv_runtime_unregister_host_ops`.
    #[inline]
    #[must_use]
    pub fn ops_ptr(&self) -> *const c_void {
        (&raw const *self.ops).cast::<c_void>()
    }

    /// Size in bytes to pass as `ops_size` to `nv_runtime_register_host_ops`.
    #[inline]
    #[must_use]
    pub const fn ops_size() -> usize {
        size_of::<RustServiceOps>()
    }

    /// Interface ID under which this service registers.
    #[inline]
    #[must_use]
    pub const fn interface_id(&self) -> InterfaceId {
        self.interface_id
    }

    /// Schema hash under which this service registers.
    #[inline]
    #[must_use]
    pub const fn schema_hash(&self) -> u64 {
        self.schema_hash
    }

    /// Wire bridge callback to pass to `nv_runtime_register_wire_bridge`.
    #[inline]
    #[must_use]
    pub const fn wire_bridge(&self) -> NvDirectWireBridgeFn {
        self.wire_bridge
    }

    /// Registers this service into an external `libnv_runtime` via its exported C-ABI functions.
    ///
    /// # Safety
    /// `reg_ops` and `reg_bridge` must be valid `nv_runtime_register_host_ops` and
    /// `nv_runtime_register_wire_bridge` pointers, and `self` must remain alive and pinned until
    /// [`Self::unregister_via`] succeeds.
    pub unsafe fn register_via(
        &self,
        reg_ops: NvDirectRegisterOpsFn,
        reg_bridge: NvDirectRegisterWireBridgeFn,
    ) -> NvModStatus {
        // SAFETY: Caller guarantees `reg_ops` validity and pinning until `unregister_via`.
        let rc = unsafe {
            reg_ops(
                self.interface_id,
                self.schema_hash,
                self.ops_ptr(),
                Self::ops_size(),
            )
        };
        let status = NvModStatus::from_i32(rc);
        if status != NvModStatus::Ok {
            return status;
        }
        // SAFETY: `self.wire_bridge` is a static C-ABI function pointer.
        let bridge_rc =
            unsafe { reg_bridge(self.interface_id, self.schema_hash, self.wire_bridge) };
        NvModStatus::from_i32(bridge_rc)
    }

    /// Unregisters this service from an external `libnv_runtime`, waiting for in-flight leases
    /// to drain before returning.
    ///
    /// # Safety
    /// `unreg_ops` must be a valid `nv_runtime_unregister_host_ops` pointer from the same
    /// `libnv_runtime` instance passed to [`Self::register_via`].
    pub unsafe fn unregister_via(&self, unreg_ops: NvDirectUnregisterOpsFn) -> bool {
        // SAFETY: Forwarded caller contract.
        unsafe { unreg_ops(self.interface_id, self.schema_hash, self.ops_ptr()) != 0 }
    }

    /// Registers this service into the in-process [`DirectHostRegistry::global`] and
    /// [`DirectWireBridgeRegistry::global`] (used by hosts that link `nativeview-runtime` directly
    /// in Rust rather than dynamically loading a module `cdylib`).
    ///
    /// # Safety
    /// `self` must remain alive and pinned until unregistered from [`DirectHostRegistry::global`].
    pub unsafe fn register_in_process(&self) -> NvModStatus {
        // SAFETY: Caller guarantees pinning until unregister.
        let status = unsafe {
            DirectHostRegistry::global().register(
                self.interface_id,
                self.schema_hash,
                self.ops_ptr(),
                Self::ops_size(),
            )
        };
        if status != NvModStatus::Ok {
            return status;
        }
        DirectWireBridgeRegistry::global().register_wire_bridge(
            self.interface_id,
            self.schema_hash,
            self.wire_bridge,
        )
    }

    /// Unregisters this service from the in-process [`DirectHostRegistry::global`], draining
    /// active leases before returning.
    pub fn unregister_in_process(&self) -> bool {
        DirectHostRegistry::global().unregister_and_wait(
            self.interface_id,
            self.schema_hash,
            self.ops_ptr(),
        )
    }
}

impl Drop for RustServiceHandle {
    fn drop(&mut self) {
        let ctx = self.ops.host_ctx;
        self.ops.host_ctx = core::ptr::null_mut();
        // SAFETY: `ctx` came from `Arc::into_raw::<T>` in `Self::new`, and callers drain leases
        // via unregister before dropping `self`.
        unsafe { (self.drop_ctx)(ctx) };
    }
}

/// Validates a raw `ops` pointer from a [`NvDirectWireBridgeFn`] call and borrows its `T` state.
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
/// guarantees `on_done` is delivered exactly once.
///
/// # Safety
/// Arguments must satisfy the [`NvDirectWireBridgeFn`] C-ABI contract with `ops` pointing to a
/// [`RustServiceOps`] backed by `Arc<T>`.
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

    let res = catch_unwind(AssertUnwindSafe(|| {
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
    }));

    res.unwrap_or_else(|_| NvModStatus::InternalError.as_i32())
}

/// One-shot, cross-thread completion handle passed to [`dispatch_rust_async_wire`] callbacks.
pub struct RustWireResponder {
    on_done: NvAsyncBytesDone,
    ctx_addr: usize,
    request_id: u64,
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
                    self.request_id,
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
    #[must_use]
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
/// Arguments must satisfy the [`NvDirectWireBridgeFn`] C-ABI contract with `ops` pointing to a
/// [`RustServiceOps`] backed by `Arc<T>`.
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
        request_id,
        done: Arc::clone(&done),
    };
    let dispatch_res = catch_unwind(AssertUnwindSafe(move || {
        dispatch(state, request_id, method_id, req, responder)
    }));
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

/// Process-local slot holding one module's active [`RustServiceHandle`] for idempotent load-time
/// registration and lease-draining unregistration / re-registration.
pub struct RuntimeServiceSlot {
    inner: Mutex<Option<RustServiceHandle>>,
}

impl RuntimeServiceSlot {
    /// Creates an empty slot suitable for a `static`.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            inner: Mutex::new(None),
        }
    }

    /// Registers a handle built by `factory` if the slot is currently empty. Idempotent when
    /// already registered.
    ///
    /// # Safety
    /// `reg_ops` and `reg_bridge` must be valid function pointers from `libnv_runtime`.
    pub unsafe fn register_once<F>(
        &self,
        reg_ops: NvDirectRegisterOpsFn,
        reg_bridge: NvDirectRegisterWireBridgeFn,
        factory: F,
    ) -> NvModStatus
    where
        F: FnOnce() -> RustServiceHandle,
    {
        let mut slot = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return NvModStatus::Ok;
        }
        let handle = factory();
        // SAFETY: `handle` is stored in `*slot` immediately on success and unregistered before drop.
        let status = unsafe { handle.register_via(reg_ops, reg_bridge) };
        if status == NvModStatus::Ok {
            *slot = Some(handle);
        }
        status
    }

    /// Unregisters any previously registered handle (draining in-flight leases) and registers a
    /// freshly constructed handle from `factory`.
    ///
    /// # Safety
    /// `unreg_ops`, `reg_ops`, and `reg_bridge` must be valid function pointers from `libnv_runtime`.
    pub unsafe fn reregister<F>(
        &self,
        unreg_ops: NvDirectUnregisterOpsFn,
        reg_ops: NvDirectRegisterOpsFn,
        reg_bridge: NvDirectRegisterWireBridgeFn,
        factory: F,
    ) -> NvModStatus
    where
        F: FnOnce() -> RustServiceHandle,
    {
        let mut slot = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = slot.take() {
            // SAFETY: Drains all active host-ops leases before `prev` drops.
            let _ = unsafe { prev.unregister_via(unreg_ops) };
            drop(prev);
        }
        let handle = factory();
        // SAFETY: `handle` is stored in `*slot` immediately on success and unregistered before drop.
        let status = unsafe { handle.register_via(reg_ops, reg_bridge) };
        if status == NvModStatus::Ok {
            *slot = Some(handle);
        }
        status
    }

    /// Unregisters and drops the active handle (waiting for active leases to drain).
    ///
    /// # Safety
    /// `unreg_ops` must be a valid `nv_runtime_unregister_host_ops` pointer from `libnv_runtime`.
    pub unsafe fn unregister(&self, unreg_ops: NvDirectUnregisterOpsFn) {
        let mut slot = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = slot.take() {
            // SAFETY: Drains active leases before dropping `prev`.
            let _ = unsafe { prev.unregister_via(unreg_ops) };
            drop(prev);
        }
    }

    /// Replaces any previously registered in-process service with `handle` in
    /// [`DirectHostRegistry::global`] + [`DirectWireBridgeRegistry::global`].
    pub fn replace_in_process(&self, handle: RustServiceHandle) -> NvModStatus {
        let mut slot = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = slot.take() {
            let _ = prev.unregister_in_process();
            drop(prev);
        }
        // SAFETY: `handle` stays pinned in `*slot` until replaced or cleared.
        let status = unsafe { handle.register_in_process() };
        if status == NvModStatus::Ok {
            *slot = Some(handle);
        }
        status
    }

    /// Unregisters and drops any in-process service stored in this slot.
    pub fn clear_in_process(&self) {
        let mut slot = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = slot.take() {
            let _ = prev.unregister_in_process();
            drop(prev);
        }
    }
}

impl Default for RuntimeServiceSlot {
    fn default() -> Self {
        Self::new()
    }
}

// ============================================================================
// Process-wide zero-alloc push-event sink for `impl = "rust"` modules (EXT-3)
// ============================================================================

static RUST_MODULE_EVENT_SINK_CTX: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static RUST_MODULE_EVENT_SINK_FN: AtomicUsize = AtomicUsize::new(0);

/// Installs the active [`NvDirectEventSink`] used by [`rust_module_event_sink`] for `impl = "rust"`
/// push events (lock-free, zero allocations).
///
/// Called automatically by [`export_rust_module_runtime!`] when a per-module `cdylib` loads against
/// `libnv_runtime` and by `DirectEventHub::global()` for in-process Rust runtimes.
#[inline]
pub fn set_rust_module_event_sink(sink: NvDirectEventSink) {
    RUST_MODULE_EVENT_SINK_CTX.store(sink.sink_ctx, Ordering::Relaxed);
    let addr = sink.emit_fn.map_or(0usize, |f| f as usize);
    RUST_MODULE_EVENT_SINK_FN.store(addr, Ordering::Release);
}

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "nv_direct")]
unsafe extern "C" {
    fn nv_wasm_direct_event_emit(
        service_id: u32,
        event_id: u32,
        flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32;
}

#[cfg(target_arch = "wasm32")]
unsafe extern "C" fn wasm_direct_event_trampoline(
    _sink_ctx: *mut c_void,
    _target: SurfaceToken,
    service_id: crate::host::HostServiceId,
    event_id: u32,
    flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    // SAFETY: Imported `nv_direct.nv_wasm_direct_event_emit` synchronously reads `ptr..len`
    // directly out of WASM linear memory without taking ownership.
    unsafe { nv_wasm_direct_event_emit(service_id.0, event_id, flags, ptr, len) }
}

/// Returns the active [`NvDirectEventSink`] for `impl = "rust"` push events (two atomic loads,
/// zero locks, zero allocations).
///
/// On native targets this points to `libnv_runtime`'s `nv_runtime_direct_event_emit` (installed at
/// module load or by `DirectEventHub::global()`). On `wasm32` it defaults to the `nv_direct`
/// `nv_wasm_direct_event_emit` host import unless overridden via [`set_rust_module_event_sink`].
#[inline]
#[must_use]
pub fn rust_module_event_sink() -> NvDirectEventSink {
    let addr = RUST_MODULE_EVENT_SINK_FN.load(Ordering::Acquire);
    if addr != 0 {
        let sink_ctx = RUST_MODULE_EVENT_SINK_CTX.load(Ordering::Relaxed);
        // SAFETY: `addr` was written by `set_rust_module_event_sink` from a valid `NvDirectEventSinkFn`.
        let emit_fn: NvDirectEventSinkFn = unsafe { core::mem::transmute(addr) };
        return NvDirectEventSink {
            sink_ctx,
            emit_fn: Some(emit_fn),
        };
    }
    #[cfg(target_arch = "wasm32")]
    {
        NvDirectEventSink {
            sink_ctx: core::ptr::null_mut(),
            emit_fn: Some(wasm_direct_event_trampoline),
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        NvDirectEventSink::EMPTY
    }
}

/// Exports load-time automatic registration against the dynamically linked shared `libnv_runtime`
/// for an `impl = "rust"` module `cdylib`.
///
/// Emits:
/// - `#[link(name = "nv_runtime")]` dynamic imports for `nv_runtime_register_host_ops`,
///   `nv_runtime_unregister_host_ops`, and `nv_runtime_register_wire_bridge`;
/// - Platform load-time constructor (`__DATA,__mod_init_func` on Apple, `.init_array` on
///   Linux/Android, `.CRT$XCU` on Windows) invoking `$register_fn` automatically on library load;
/// - Explicit idempotent C-ABI entry points `$register_fn`, `$unregister_fn`, and `$reregister_fn`
///   for static-linked targets or runtime reconfiguration (e.g. changing storage directory in tests).
#[macro_export]
macro_rules! export_rust_module_runtime {
    (
        register = $register_fn:ident,
        unregister = $unregister_fn:ident,
        reregister = $reregister_fn:ident,
        factory = $factory:expr $(,)?
    ) => {
        #[cfg(not(target_arch = "wasm32"))]
        mod __nv_rust_module_runtime_exports {
            use super::*;
            use ::core::ffi::c_void;
            use $crate::{InterfaceId, NvDirectWireBridgeFn, RuntimeServiceSlot};

            #[link(name = "nv_runtime")]
            unsafe extern "C" {
                fn nv_runtime_register_host_ops(
                    interface_id: InterfaceId,
                    schema_hash: u64,
                    ops: *const c_void,
                    ops_size: usize,
                ) -> i32;
                fn nv_runtime_unregister_host_ops(
                    interface_id: InterfaceId,
                    schema_hash: u64,
                    ops: *const c_void,
                ) -> u32;
                fn nv_runtime_register_wire_bridge(
                    interface_id: InterfaceId,
                    schema_hash: u64,
                    bridge_fn: NvDirectWireBridgeFn,
                ) -> i32;
                fn nv_runtime_direct_event_sink() -> $crate::NvDirectEventSink;
            }

            static SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

            /// Registers this module's default Rust service on `libnv_runtime` (idempotent).
            #[unsafe(no_mangle)]
            pub extern "C" fn $register_fn() -> i32 {
                // SAFETY: Dynamically linked `libnv_runtime` exports these C-ABI symbols.
                unsafe {
                    $crate::set_rust_module_event_sink(nv_runtime_direct_event_sink());
                    SLOT.register_once(
                        nv_runtime_register_host_ops,
                        nv_runtime_register_wire_bridge,
                        $factory,
                    )
                    .as_i32()
                }
            }

            /// Unregisters this module's Rust service from `libnv_runtime` and drains leases.
            #[unsafe(no_mangle)]
            pub extern "C" fn $unregister_fn() {
                // SAFETY: Dynamically linked `libnv_runtime` exports `nv_runtime_unregister_host_ops`.
                unsafe {
                    SLOT.unregister(nv_runtime_unregister_host_ops);
                }
            }

            /// Unregisters any prior service instance and registers a freshly built instance.
            #[unsafe(no_mangle)]
            pub extern "C" fn $reregister_fn() -> i32 {
                // SAFETY: Dynamically linked `libnv_runtime` exports these C-ABI symbols.
                unsafe {
                    SLOT.reregister(
                        nv_runtime_unregister_host_ops,
                        nv_runtime_register_host_ops,
                        nv_runtime_register_wire_bridge,
                        $factory,
                    )
                    .as_i32()
                }
            }

            extern "C" fn __nv_module_on_load() {
                let _ = $register_fn();
            }

            #[cfg(any(
                target_os = "macos",
                target_os = "ios",
                target_os = "tvos",
                target_os = "watchos",
                target_os = "visionos"
            ))]
            #[used]
            #[unsafe(link_section = "__DATA,__mod_init_func")]
            static __NV_MODULE_CTOR: extern "C" fn() = __nv_module_on_load;

            #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
            #[used]
            #[unsafe(link_section = ".init_array")]
            static __NV_MODULE_CTOR: extern "C" fn() = __nv_module_on_load;

            #[cfg(target_os = "windows")]
            #[used]
            #[unsafe(link_section = ".CRT$XCU")]
            static __NV_MODULE_CTOR: extern "C" fn() = __nv_module_on_load;
        }
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(unused_imports)]
        pub use __nv_rust_module_runtime_exports::{$register_fn, $reregister_fn, $unregister_fn};
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::AtomicUsize;

    const TEST_IFACE: InterfaceId = InterfaceId(0x7F01);
    const TEST_HASH: u64 = 0x1234_5678_9ABC_DEF0;

    struct CounterState {
        calls: AtomicUsize,
        dropped: Arc<AtomicBool>,
    }

    impl Drop for CounterState {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::Release);
        }
    }

    unsafe extern "C" fn test_sync_bridge(
        ops: *const c_void,
        surface: SurfaceToken,
        request_id: u64,
        method_id: u32,
        req_ptr: *const u8,
        req_len: usize,
        on_done: NvAsyncBytesDone,
        done_ctx: *mut c_void,
    ) -> i32 {
        // SAFETY: Forwarded test bridge contract.
        unsafe {
            dispatch_rust_sync_wire::<CounterState, _>(
                ops,
                surface,
                request_id,
                method_id,
                req_ptr,
                req_len,
                on_done,
                done_ctx,
                TEST_IFACE,
                TEST_HASH,
                |state, mid, req, reply| {
                    state.calls.fetch_add(1, Ordering::AcqRel);
                    if mid == 1 {
                        reply(req);
                        Ok(())
                    } else if mid == 2 {
                        panic!("simulated panic");
                    } else {
                        Err(TransportError::Unsupported)
                    }
                },
            )
        }
    }

    unsafe extern "C" fn capture_done(
        ctx: *mut c_void,
        _req_id: u64,
        status: i32,
        ptr: *const u8,
        len: usize,
    ) {
        // SAFETY: `ctx` points to a local `(i32, Vec<u8>)` in the test.
        let out = unsafe { &mut *ctx.cast::<(i32, Vec<u8>)>() };
        out.0 = status;
        if len > 0 && !ptr.is_null() {
            // SAFETY: Valid slice for the duration of `on_done`.
            out.1 = unsafe { core::slice::from_raw_parts(ptr, len) }.to_vec();
        } else {
            out.1.clear();
        }
    }

    #[test]
    fn handle_dispatches_sync_wire_isolates_panic_and_drops_state() {
        let dropped = Arc::new(AtomicBool::new(false));
        let state = Arc::new(CounterState {
            calls: AtomicUsize::new(0),
            dropped: Arc::clone(&dropped),
        });
        let handle = RustServiceHandle::new(TEST_IFACE, TEST_HASH, state, test_sync_bridge);

        let mut captured = (-99i32, Vec::<u8>::new());
        let payload = b"hello";
        // SAFETY: Valid handle ops and local capture buffer.
        let rc = unsafe {
            test_sync_bridge(
                handle.ops_ptr(),
                SurfaceToken::NULL,
                1,
                1,
                payload.as_ptr(),
                payload.len(),
                capture_done,
                (&raw mut captured).cast(),
            )
        };
        assert_eq!(rc, NvModStatus::Ok.as_i32());
        assert_eq!(captured.0, NvModStatus::Ok.as_i32());
        assert_eq!(captured.1, b"hello");

        // Cancel sentinel (method_id == 0) returns Ok with empty payload.
        let rc_cancel = unsafe {
            test_sync_bridge(
                handle.ops_ptr(),
                SurfaceToken::NULL,
                2,
                0,
                core::ptr::null(),
                0,
                capture_done,
                (&raw mut captured).cast(),
            )
        };
        assert_eq!(rc_cancel, NvModStatus::Ok.as_i32());
        assert_eq!(captured.0, NvModStatus::Ok.as_i32());
        assert!(captured.1.is_empty());

        // Panic is isolated cleanly as InternalError.
        let rc_panic = unsafe {
            test_sync_bridge(
                handle.ops_ptr(),
                SurfaceToken::NULL,
                3,
                2,
                core::ptr::null(),
                0,
                capture_done,
                (&raw mut captured).cast(),
            )
        };
        assert_eq!(rc_panic, NvModStatus::InternalError.as_i32());

        assert!(!dropped.load(Ordering::Acquire));
        drop(handle);
        assert!(dropped.load(Ordering::Acquire));
    }

    #[test]
    fn slot_replaces_and_clears_in_process_handle_cleanly() {
        let slot = RuntimeServiceSlot::new();
        let dropped1 = Arc::new(AtomicBool::new(false));
        let h1 = RustServiceHandle::new(
            TEST_IFACE,
            TEST_HASH,
            Arc::new(CounterState {
                calls: AtomicUsize::new(0),
                dropped: Arc::clone(&dropped1),
            }),
            test_sync_bridge,
        );
        assert_eq!(slot.replace_in_process(h1), NvModStatus::Ok);
        assert!(!DirectHostRegistry::global()
            .get_raw(TEST_IFACE, TEST_HASH, RustServiceHandle::ops_size())
            .is_null());

        let dropped2 = Arc::new(AtomicBool::new(false));
        let h2 = RustServiceHandle::new(
            TEST_IFACE,
            TEST_HASH,
            Arc::new(CounterState {
                calls: AtomicUsize::new(0),
                dropped: Arc::clone(&dropped2),
            }),
            test_sync_bridge,
        );
        assert_eq!(slot.replace_in_process(h2), NvModStatus::Ok);
        assert!(dropped1.load(Ordering::Acquire));
        assert!(!dropped2.load(Ordering::Acquire));

        slot.clear_in_process();
        assert!(dropped2.load(Ordering::Acquire));
        assert!(DirectHostRegistry::global()
            .get_raw(TEST_IFACE, TEST_HASH, RustServiceHandle::ops_size())
            .is_null());
    }
}
