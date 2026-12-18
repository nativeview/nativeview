//! Runtime-router Direct-FFI wire bridge registration for [`DirectStorageEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`], [`nativeview_abi::RuntimeServiceSlot`], and
//! [`nativeview_abi::dispatch_rust_sync_wire`] so `nativeview-storage` duplicates zero runtime,
//! ops-table, or host-registry plumbing.

use core::ffi::c_void;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    dispatch_rust_sync_wire, InterfaceId, NvAsyncBytesDone, NvModStatus, RuntimeServiceSlot,
    RustServiceHandle, RustServiceOps, SurfaceToken,
};

use crate::direct::DirectStorageEngine;
use crate::spec::wire::dispatch_storage_wire;
use crate::spec::{NV_MOD_STORAGE_SCHEMA_HASH, NV_MOD_STORAGE_SERVICE_ID};

/// Shared [`RustServiceOps`] layout used when registering [`DirectStorageEngine`] on `libnv_runtime`.
pub type StorageRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering a [`DirectStorageEngine`] into `libnv_runtime`.
pub type StorageRuntimeServiceHandle = RustServiceHandle;

/// Builds a [`RustServiceHandle`] backed by `engine` and dispatched via
/// [`wire_to_direct_storage_service`].
#[must_use]
pub fn storage_runtime_service(engine: DirectStorageEngine) -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_STORAGE_SERVICE_ID.0),
        NV_MOD_STORAGE_SCHEMA_HASH,
        Arc::new(Mutex::new(engine)),
        wire_to_direct_storage_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical Storage wire frames (`get`, `put`, `delete`)
/// synchronously onto [`DirectStorageEngine`] via [`dispatch_rust_sync_wire`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_storage_service(
    ops: *const c_void,
    surface: SurfaceToken,
    request_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    // SAFETY: Forwarded `NvDirectWireBridgeFn` contract.
    unsafe {
        dispatch_rust_sync_wire::<Mutex<DirectStorageEngine>, _>(
            ops,
            surface,
            request_id,
            method_id,
            req_ptr,
            req_len,
            on_done,
            done_ctx,
            InterfaceId(NV_MOD_STORAGE_SERVICE_ID.0),
            NV_MOD_STORAGE_SCHEMA_HASH,
            |engine, mid, req, reply| {
                let mut guard = engine.lock().unwrap_or_else(|e| e.into_inner());
                dispatch_storage_wire(&mut *guard, mid, req, reply)
            },
        )
    }
}

static STORAGE_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers `engine` in [`nativeview_abi::DirectHostRegistry::global`] and
/// [`nativeview_abi::DirectWireBridgeRegistry::global`], replacing any previously registered
/// storage service owned by this module.
pub fn register_storage_direct_service(engine: DirectStorageEngine) -> NvModStatus {
    STORAGE_SERVICE_SLOT.replace_in_process(storage_runtime_service(engine))
}

/// Unregisters the in-process [`DirectStorageEngine`] registered by
/// [`register_storage_direct_service`].
pub fn unregister_storage_direct_service() -> NvModStatus {
    STORAGE_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
