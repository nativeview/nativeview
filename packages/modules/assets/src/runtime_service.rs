//! Runtime-router Direct-FFI wire bridge registration for [`DirectAssetsEngine`].
//!
//! Dispatches synchronous methods zero-alloc via [`nativeview_abi::dispatch_rust_sync_wire`] and
//! asynchronous off-UI `load_async` (+ `method_id == 0` cancel sentinels) via
//! [`nativeview_abi::dispatch_rust_async_wire`].

use core::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{
    dispatch_rust_async_wire, dispatch_rust_sync_wire, InterfaceId, NvAsyncBytesDone, NvModStatus,
    RuntimeServiceSlot, RustServiceHandle, RustServiceOps, SurfaceToken,
};

use crate::direct::DirectAssetsEngine;
use crate::spec::wire::{dispatch_assets_wire, dispatch_assets_wire_async};
use crate::spec::{
    NV_MOD_ASSETS_METHOD_LOAD_ASYNC, NV_MOD_ASSETS_SCHEMA_HASH, NV_MOD_ASSETS_SERVICE_ID,
};

/// Shared [`RustServiceOps`] layout used when registering `assets` on `libnv_runtime`.
pub type AssetsRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `assets` into `libnv_runtime`.
pub type AssetsRuntimeServiceHandle = RustServiceHandle;

/// Builds a [`RustServiceHandle`] backed by a fresh [`DirectAssetsEngine`].
#[must_use]
pub fn assets_runtime_service() -> RustServiceHandle {
    assets_runtime_service_with_engine(Arc::new(DirectAssetsEngine::new()))
}

/// Builds a [`RustServiceHandle`] backed by an existing [`DirectAssetsEngine`].
#[must_use]
pub fn assets_runtime_service_with_engine(engine: Arc<DirectAssetsEngine>) -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_ASSETS_SERVICE_ID.0),
        NV_MOD_ASSETS_SCHEMA_HASH,
        engine,
        wire_to_direct_assets_service,
    )
}

#[inline]
const fn is_async_method(method_id: u32) -> bool {
    method_id == 0 || method_id == NV_MOD_ASSETS_METHOD_LOAD_ASYNC
}

/// Raw wire-to-direct bridge dispatching canonical `Assets` wire frames onto [`DirectAssetsEngine`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_assets_service(
    ops: *const c_void,
    surface: SurfaceToken,
    request_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    if is_async_method(method_id) {
        // SAFETY: Forwarded `NvDirectWireBridgeFn` contract.
        unsafe {
            dispatch_rust_async_wire::<DirectAssetsEngine, _>(
                ops,
                surface,
                request_id,
                method_id,
                req_ptr,
                req_len,
                on_done,
                done_ctx,
                InterfaceId(NV_MOD_ASSETS_SERVICE_ID.0),
                NV_MOD_ASSETS_SCHEMA_HASH,
                |mut engine, req_id, mid, req, responder| {
                    dispatch_assets_wire_async(
                        &mut engine,
                        req_id,
                        mid,
                        req,
                        responder.into_transport_done(),
                    );
                    NvModStatus::Ok
                },
            )
        }
    } else {
        // SAFETY: Forwarded `NvDirectWireBridgeFn` contract.
        unsafe {
            dispatch_rust_sync_wire::<DirectAssetsEngine, _>(
                ops,
                surface,
                request_id,
                method_id,
                req_ptr,
                req_len,
                on_done,
                done_ctx,
                InterfaceId(NV_MOD_ASSETS_SERVICE_ID.0),
                NV_MOD_ASSETS_SCHEMA_HASH,
                |mut engine, mid, req, reply| dispatch_assets_wire(&mut engine, mid, req, reply),
            )
        }
    }
}

static ASSETS_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the `Assets` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_assets_direct_service() -> NvModStatus {
    ASSETS_SERVICE_SLOT.replace_in_process(assets_runtime_service())
}

/// Unregisters the in-process `Assets` service registered by [`register_assets_direct_service`].
pub fn unregister_assets_direct_service() -> NvModStatus {
    ASSETS_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
