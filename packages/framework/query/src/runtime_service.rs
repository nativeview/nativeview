//! Runtime-router Direct-FFI wire bridge registration for [`DirectQueryEngine`].
//!
//! Dispatches synchronous cache operations through [`nativeview_abi::dispatch_rust_sync_wire`]
//! (keeping steady-state `is_stale` / `live_slot_count` zero-allocation) and EXT-2 async HTTP
//! RPC operations (`fetch`, `run_action`, plus `method_id == 0` cancel sentinels) through
//! [`nativeview_abi::dispatch_rust_async_wire`].

use core::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{
    dispatch_rust_async_wire, dispatch_rust_sync_wire, InterfaceId, NvAsyncBytesDone, NvModStatus,
    RuntimeServiceSlot, RustServiceHandle, RustServiceOps, SurfaceToken,
};

use crate::direct::DirectQueryEngine;
use crate::spec::wire::{dispatch_query_wire, dispatch_query_wire_async};
use crate::spec::{
    NV_MOD_QUERY_METHOD_FETCH, NV_MOD_QUERY_METHOD_RUN_ACTION, NV_MOD_QUERY_SCHEMA_HASH,
    NV_MOD_QUERY_SERVICE_ID,
};

/// Shared [`RustServiceOps`] layout used when registering `query` on `libnv_runtime`.
pub type QueryRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `query` into `libnv_runtime`.
pub type QueryRuntimeServiceHandle = RustServiceHandle;

/// Builds a stateful [`RustServiceHandle`] dispatched via [`wire_to_direct_query_service`].
#[must_use]
pub fn query_runtime_service() -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_QUERY_SERVICE_ID.0),
        NV_MOD_QUERY_SCHEMA_HASH,
        Arc::new(DirectQueryEngine::new()),
        wire_to_direct_query_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical `Query` wire frames onto [`DirectQueryEngine`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_query_service(
    ops: *const c_void,
    surface: SurfaceToken,
    request_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    match method_id {
        0 | NV_MOD_QUERY_METHOD_FETCH | NV_MOD_QUERY_METHOD_RUN_ACTION => {
            // SAFETY: Forwarded `NvDirectWireBridgeFn` contract.
            unsafe {
                dispatch_rust_async_wire::<DirectQueryEngine, _>(
                    ops,
                    surface,
                    request_id,
                    method_id,
                    req_ptr,
                    req_len,
                    on_done,
                    done_ctx,
                    InterfaceId(NV_MOD_QUERY_SERVICE_ID.0),
                    NV_MOD_QUERY_SCHEMA_HASH,
                    |engine, req_id, mid, req, responder| {
                        let mut handle = engine.clone();
                        dispatch_query_wire_async(
                            &mut handle,
                            req_id,
                            mid,
                            req,
                            responder.into_transport_done(),
                        );
                        NvModStatus::Ok
                    },
                )
            }
        }
        _ => {
            // SAFETY: Forwarded `NvDirectWireBridgeFn` contract.
            unsafe {
                dispatch_rust_sync_wire::<DirectQueryEngine, _>(
                    ops,
                    surface,
                    request_id,
                    method_id,
                    req_ptr,
                    req_len,
                    on_done,
                    done_ctx,
                    InterfaceId(NV_MOD_QUERY_SERVICE_ID.0),
                    NV_MOD_QUERY_SCHEMA_HASH,
                    |engine, mid, req, reply| {
                        let mut handle = engine.clone();
                        dispatch_query_wire(&mut handle, mid, req, reply)
                    },
                )
            }
        }
    }
}

static QUERY_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the stateful `Query` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_query_direct_service() -> NvModStatus {
    QUERY_SERVICE_SLOT.replace_in_process(query_runtime_service())
}

/// Unregisters the in-process `Query` service registered by [`register_query_direct_service`].
pub fn unregister_query_direct_service() -> NvModStatus {
    QUERY_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
