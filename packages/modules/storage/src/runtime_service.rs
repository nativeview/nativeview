//! Runtime-router Direct-FFI wire bridge registration for [`DirectStorageEngine`] (`0x0018`).
//!
//! Routes `NvRuntimeApi::invoke_host_service` calls for `NV_MOD_STORAGE_SERVICE_ID` (`0x0018`)
//! through [`crate::spec::wire::dispatch_storage_wire`] directly onto a thread-safe
//! [`DirectStorageEngine`] backed by either an on-disk crash-safe WAL or in-memory store.

use core::ffi::c_void;
use core::mem::size_of;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    DirectHostRegistry, DirectOpsHeader, DirectWireBridgeRegistry, InterfaceId, NvAsyncBytesDone,
    NvDirectWireBridgeFn, NvModStatus, OwnedHostOps, SurfaceToken, NV_DIRECT_ABI_VERSION,
};

use crate::direct::DirectStorageEngine;
use crate::spec::wire::dispatch_storage_wire;
use crate::spec::{NV_MOD_STORAGE_SCHEMA_HASH, NV_MOD_STORAGE_SERVICE_ID};

/// Minimal C-ABI host ops table starting with [`DirectOpsHeader`] at offset 0 and `host_ctx`
/// (an `Arc<Mutex<DirectStorageEngine>>` raw pointer) at offset 24.
#[repr(C)]
pub struct StorageRuntimeServiceOps {
    header: DirectOpsHeader,
    host_ctx: *mut c_void,
}

// SAFETY: `StorageRuntimeServiceOps` holds an immutable `DirectOpsHeader` and an
// `Arc<Mutex<DirectStorageEngine>>` pointer (`Mutex<DirectStorageEngine>: Send + Sync`).
unsafe impl Send for StorageRuntimeServiceOps {}
// SAFETY: Shared references never mutate `StorageRuntimeServiceOps`.
unsafe impl Sync for StorageRuntimeServiceOps {}

unsafe fn drop_storage_engine_ctx(ctx: *mut c_void) {
    if !ctx.is_null() {
        // SAFETY: `ctx` came from `Arc::into_raw(engine)`.
        unsafe { drop(Arc::from_raw(ctx.cast::<Mutex<DirectStorageEngine>>())) };
    }
}

/// Raw wire-to-direct bridge dispatching canonical Storage wire frames (`get`, `put`, `delete`)
/// synchronously onto [`DirectStorageEngine`] via the generated `dispatch_storage_wire`.
///
/// # Safety
/// Satisfies the [`NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_storage_service(
    ops: *const c_void,
    _surface: SurfaceToken,
    request_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    if ops.is_null() {
        return NvModStatus::InvalidArg.as_i32();
    }
    // SAFETY: Caller holds a `HostOpsKeepAlive` lease over a registered `StorageRuntimeServiceOps`.
    let table = unsafe { &*ops.cast::<StorageRuntimeServiceOps>() };
    if table.header.abi_version != NV_DIRECT_ABI_VERSION
        || table.header.interface_id != InterfaceId(NV_MOD_STORAGE_SERVICE_ID.0)
        || table.header.schema_hash != NV_MOD_STORAGE_SCHEMA_HASH
        || (table.header.struct_size as usize) < size_of::<StorageRuntimeServiceOps>()
        || table.host_ctx.is_null()
    {
        return NvModStatus::SchemaMismatch.as_i32();
    }
    // SAFETY: `sink_bytes` validates null/zero-len and pointer alignment for `req_ptr..req_len`.
    let Some(req) = (unsafe { nativeview_abi::sink_bytes(req_ptr, req_len) }) else {
        return NvModStatus::InvalidArg.as_i32();
    };
    // SAFETY: `host_ctx` is a live `Arc::into_raw` pointer pinned by the registered ops owner.
    let engine = unsafe { &*table.host_ctx.cast::<Mutex<DirectStorageEngine>>() };

    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if method_id == 0 {
            // SAFETY: Synchronous cancel acknowledgement on sync-only service.
            unsafe { on_done(done_ctx, request_id, NvModStatus::Ok.as_i32(), core::ptr::null(), 0) };
            return NvModStatus::Ok.as_i32();
        }
        let mut guard = engine.lock().unwrap_or_else(|e| e.into_inner());
        let mut delivered = false;
        let dispatch_res = dispatch_storage_wire(&mut *guard, method_id, req, &mut |reply: &[u8]| {
            delivered = true;
            let ptr = if reply.is_empty() {
                core::ptr::null()
            } else {
                reply.as_ptr()
            };
            // SAFETY: `on_done` + `done_ctx` follow the `NvAsyncBytesDone` contract; `reply` is
            // valid for the duration of this synchronous callback.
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
            let status = NvModStatus::from(err);
            if !delivered {
                // SAFETY: Deliver error status once.
                unsafe {
                    on_done(done_ctx, request_id, status.as_i32(), core::ptr::null(), 0);
                }
            }
        } else if !delivered {
            // SAFETY: Void methods produce an empty reply frame.
            unsafe {
                on_done(done_ctx, request_id, NvModStatus::Ok.as_i32(), core::ptr::null(), 0);
            }
        }
        NvModStatus::Ok.as_i32()
    }));

    res.unwrap_or_else(|_| NvModStatus::InternalError.as_i32())
}

/// Owned handle for registering a [`DirectStorageEngine`] into an external `libnv_runtime`
/// instance via `nv_runtime_register_host_ops` + `nv_runtime_register_wire_bridge`.
pub struct StorageRuntimeServiceHandle {
    ops: Box<StorageRuntimeServiceOps>,
}

impl StorageRuntimeServiceHandle {
    /// Creates an unregistered ops table backed by `engine`.
    #[must_use]
    pub fn new(engine: DirectStorageEngine) -> Self {
        let ctx_ptr = Arc::into_raw(Arc::new(Mutex::new(engine)))
            .cast_mut()
            .cast::<c_void>();
        let ops = Box::new(StorageRuntimeServiceOps {
            header: DirectOpsHeader {
                abi_version: NV_DIRECT_ABI_VERSION,
                struct_size: size_of::<StorageRuntimeServiceOps>() as u32,
                interface_id: InterfaceId(NV_MOD_STORAGE_SERVICE_ID.0),
                reserved: 0,
                schema_hash: NV_MOD_STORAGE_SCHEMA_HASH,
            },
            host_ctx: ctx_ptr,
        });
        Self { ops }
    }

    /// Raw pointer to pass to `nv_runtime_register_host_ops` / `nv_runtime_unregister_host_ops`.
    #[must_use]
    pub fn ops_ptr(&self) -> *const c_void {
        (&raw const *self.ops).cast::<c_void>()
    }

    /// Size in bytes to pass as `ops_size` to `nv_runtime_register_host_ops`.
    #[must_use]
    pub const fn ops_size() -> usize {
        size_of::<StorageRuntimeServiceOps>()
    }

    /// Wire bridge function pointer to pass to `nv_runtime_register_wire_bridge`.
    #[must_use]
    pub const fn wire_bridge() -> NvDirectWireBridgeFn {
        wire_to_direct_storage_service
    }
}

impl Drop for StorageRuntimeServiceHandle {
    fn drop(&mut self) {
        let ctx = self.ops.host_ctx;
        self.ops.host_ctx = core::ptr::null_mut();
        // SAFETY: `ctx` came from `Arc::into_raw` in `new`; caller must unregister before drop.
        unsafe { drop_storage_engine_ctx(ctx) };
    }
}

static STORAGE_SERVICE_SLOT: Mutex<Option<OwnedHostOps<StorageRuntimeServiceOps>>> =
    Mutex::new(None);

/// Registers `engine` in [`DirectHostRegistry::global`] and [`DirectWireBridgeRegistry::global`]
/// under `NV_MOD_STORAGE_SERVICE_ID` (`0x0018`), replacing any previously registered storage
/// service owned by this module.
pub fn register_storage_direct_service(engine: DirectStorageEngine) -> NvModStatus {
    let mut slot = STORAGE_SERVICE_SLOT
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let iface = InterfaceId(NV_MOD_STORAGE_SERVICE_ID.0);
    if let Some(prev) = slot.take() {
        let _ = DirectHostRegistry::global().unregister(
            iface,
            NV_MOD_STORAGE_SCHEMA_HASH,
            prev.as_ptr().cast::<c_void>(),
        );
    }

    let ctx_ptr = Arc::into_raw(Arc::new(Mutex::new(engine)))
        .cast_mut()
        .cast::<c_void>();
    let raw_ops = StorageRuntimeServiceOps {
        header: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<StorageRuntimeServiceOps>() as u32,
            interface_id: iface,
            reserved: 0,
            schema_hash: NV_MOD_STORAGE_SCHEMA_HASH,
        },
        host_ctx: ctx_ptr,
    };
    // SAFETY: `StorageRuntimeServiceOps` starts with `DirectOpsHeader` at offset 0 and `host_ctx`
    // at offset 24; `drop_storage_engine_ctx` releases `ctx_ptr` once when all leases drop.
    let owned = unsafe {
        OwnedHostOps::new(
            raw_ops,
            iface,
            NV_MOD_STORAGE_SCHEMA_HASH,
            ctx_ptr,
            drop_storage_engine_ctx,
        )
    };
    let reg_status = DirectHostRegistry::global().register_owned(&owned);
    if reg_status != NvModStatus::Ok {
        return reg_status;
    }
    let bridge_status = DirectWireBridgeRegistry::global().register_wire_bridge(
        iface,
        NV_MOD_STORAGE_SCHEMA_HASH,
        wire_to_direct_storage_service,
    );
    if bridge_status != NvModStatus::Ok {
        let _ = DirectHostRegistry::global().unregister(
            iface,
            NV_MOD_STORAGE_SCHEMA_HASH,
            owned.as_ptr().cast::<c_void>(),
        );
        return bridge_status;
    }
    *slot = Some(owned);
    NvModStatus::Ok
}

/// Unregisters the process-wide [`DirectStorageEngine`] registered by
/// [`register_storage_direct_service`].
pub fn unregister_storage_direct_service() -> NvModStatus {
    let prev = {
        let mut slot = STORAGE_SERVICE_SLOT
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        slot.take()
    };
    if let Some(owned) = prev {
        let iface = InterfaceId(NV_MOD_STORAGE_SERVICE_ID.0);
        let _ = DirectHostRegistry::global().unregister(
            iface,
            NV_MOD_STORAGE_SCHEMA_HASH,
            owned.as_ptr().cast::<c_void>(),
        );
    }
    NvModStatus::Ok
}
