//! Shared runtime-router service registration and load-time dynamic-link helpers for
//! `impl = "rust"` capability modules.
//!
//! Every `impl = "rust"` module (`http`, `storage`, and Phase-5 services) compiles into its own
//! dynamic library (`libnativeview_<cap>.{dylib,so,dll}`) that links the single shared
//! `libnv_runtime` dynamically and registers its `(ops, wire_bridge)` pair on `libnv_runtime`'s
//! router at library load time — duplicating zero runtime, transport, or host-registry code.

mod dispatch;
mod event;
mod macros;
#[cfg(test)]
mod tests;

use core::ffi::c_void;
use core::mem::size_of;
use std::sync::{Arc, Mutex};

use super::direct::{
    DirectOpsHeader, NvDirectRegisterOpsFn, NvDirectRegisterWireBridgeFn, NvDirectUnregisterOpsFn,
    NvDirectWireBridgeFn, NvModStatus, NV_DIRECT_ABI_VERSION,
};
use super::lease::UnregisteredOps;
use super::registry::DirectHostRegistry;
use super::wire::bridge::DirectWireBridgeRegistry;
use crate::id::InterfaceId;

pub use dispatch::{
    borrow_rust_service_state, dispatch_rust_async_wire, dispatch_rust_sync_wire,
    RustWireResponder,
};
pub use event::{rust_module_event_sink, set_rust_module_event_sink};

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

const _: () = {
    let align = core::mem::align_of::<RustServiceOps>();
    let unpadded = core::mem::size_of::<DirectOpsHeader>() + core::mem::size_of::<*mut c_void>();
    let expected = (unpadded + align - 1) & !(align - 1);
    assert!(core::mem::size_of::<RustServiceOps>() == expected);
    assert!(core::mem::align_of::<RustServiceOps>() == core::mem::align_of::<DirectOpsHeader>());
    assert!(core::mem::offset_of!(RustServiceOps, header) == 0);
    assert!(core::mem::offset_of!(RustServiceOps, host_ctx) == core::mem::size_of::<DirectOpsHeader>());
};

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
        self.begin_unregister_in_process()
            .map(UnregisteredOps::wait)
            .is_some()
    }

    /// Takes this service out of [`DirectHostRegistry::global`] without waiting for its leases.
    /// `self` must outlive [`UnregisteredOps::wait`].
    #[must_use = "wait for the leases before dropping the service"]
    pub fn begin_unregister_in_process(&self) -> Option<UnregisteredOps> {
        DirectHostRegistry::global().begin_unregister(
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
