//! Runtime-router Direct-FFI wire bridge registration for [`DirectSyncEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`], [`nativeview_abi::RuntimeServiceSlot`], and
//! [`nativeview_abi::dispatch_rust_sync_wire`] so steady-state sync operations (`status`,
//! `counter_value`, `set_cursor` + `outbound_ready` push events) stay zero-allocation.

use core::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{
    dispatch_rust_sync_wire, InterfaceId, NvAsyncBytesDone, NvModStatus, RuntimeServiceSlot,
    RustServiceHandle, RustServiceOps, SurfaceToken,
};

use crate::direct::DirectSyncEngine;
use crate::spec::wire::dispatch_sync_wire;
use crate::spec::{NV_MOD_SYNC_SCHEMA_HASH, NV_MOD_SYNC_SERVICE_ID};

/// Shared [`RustServiceOps`] layout used when registering `sync` on `libnv_runtime`.
pub type SyncRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `sync` into `libnv_runtime`.
pub type SyncRuntimeServiceHandle = RustServiceHandle;

/// Builds a stateful [`RustServiceHandle`] dispatched via [`wire_to_direct_sync_service`].
#[must_use]
pub fn sync_runtime_service() -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_SYNC_SERVICE_ID.0),
        NV_MOD_SYNC_SCHEMA_HASH,
        Arc::new(DirectSyncEngine::new()),
        wire_to_direct_sync_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical `Sync` wire frames onto [`DirectSyncEngine`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_sync_service(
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
        dispatch_rust_sync_wire::<DirectSyncEngine, _>(
            ops,
            surface,
            request_id,
            method_id,
            req_ptr,
            req_len,
            on_done,
            done_ctx,
            InterfaceId(NV_MOD_SYNC_SERVICE_ID.0),
            NV_MOD_SYNC_SCHEMA_HASH,
            |engine, mid, req, reply| {
                let mut handle = engine.clone();
                dispatch_sync_wire(&mut handle, mid, req, reply)
            },
        )
    }
}

static SYNC_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the stateful `Sync` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_sync_direct_service() -> NvModStatus {
    SYNC_SERVICE_SLOT.replace_in_process(sync_runtime_service())
}

/// Unregisters the in-process `Sync` service registered by [`register_sync_direct_service`].
pub fn unregister_sync_direct_service() -> NvModStatus {
    SYNC_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
