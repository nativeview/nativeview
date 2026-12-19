//! Runtime-router Direct-FFI wire bridge registration for [`DirectRouterEngine`].

use core::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{
    dispatch_rust_sync_wire, InterfaceId, NvAsyncBytesDone, NvModStatus, RuntimeServiceSlot,
    RustServiceHandle, RustServiceOps, SurfaceToken,
};

use crate::direct::DirectRouterEngine;
use crate::spec::wire::dispatch_router_wire;
use crate::spec::{NV_MOD_ROUTER_SCHEMA_HASH, NV_MOD_ROUTER_SERVICE_ID};

/// Shared [`RustServiceOps`] layout used when registering `router` on `libnv_runtime`.
pub type RouterRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `router` into `libnv_runtime`.
pub type RouterRuntimeServiceHandle = RustServiceHandle;

/// Builds a stateful [`RustServiceHandle`] dispatched via [`wire_to_direct_router_service`].
#[must_use]
pub fn router_runtime_service() -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_ROUTER_SERVICE_ID.0),
        NV_MOD_ROUTER_SCHEMA_HASH,
        Arc::new(DirectRouterEngine::new()),
        wire_to_direct_router_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical `Router` wire frames onto [`DirectRouterEngine`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_router_service(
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
        dispatch_rust_sync_wire::<DirectRouterEngine, _>(
            ops,
            surface,
            request_id,
            method_id,
            req_ptr,
            req_len,
            on_done,
            done_ctx,
            InterfaceId(NV_MOD_ROUTER_SERVICE_ID.0),
            NV_MOD_ROUTER_SCHEMA_HASH,
            |engine, mid, req, reply| {
                let mut handle = engine.clone();
                dispatch_router_wire(&mut handle, mid, req, reply)
            },
        )
    }
}

static ROUTER_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the stateful `Router` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_router_direct_service() -> NvModStatus {
    ROUTER_SERVICE_SLOT.replace_in_process(router_runtime_service())
}

/// Unregisters the in-process `Router` service registered by [`register_router_direct_service`].
pub fn unregister_router_direct_service() -> NvModStatus {
    ROUTER_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
