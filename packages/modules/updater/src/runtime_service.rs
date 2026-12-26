//! Runtime-router Direct-FFI wire bridge registration for [`DirectUpdaterEngine`].

use core::ffi::c_void;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    InterfaceId, NvAsyncBytesDone, NvModStatus, RustServiceHandle, RustServiceOps, SurfaceToken,
    dispatch_rust_async_wire, dispatch_rust_sync_wire,
};

use crate::config::build_production_engine_or_failed;
use crate::direct::DirectUpdaterEngine;
use crate::spec::wire::{dispatch_updater_wire, dispatch_updater_wire_async};
use crate::spec::{
    NV_MOD_UPDATER_METHOD_APPLY, NV_MOD_UPDATER_METHOD_CHECK, NV_MOD_UPDATER_METHOD_DOWNLOAD,
    NV_MOD_UPDATER_SCHEMA_HASH, NV_MOD_UPDATER_SERVICE_ID,
};

/// Shared [`RustServiceOps`] layout used when registering [`DirectUpdaterEngine`] on `libnv_runtime`.
pub type UpdaterRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering a [`DirectUpdaterEngine`] into `libnv_runtime`.
pub type UpdaterRuntimeServiceHandle = RustServiceHandle;

/// Builds a [`RustServiceHandle`] backed by the shared production engine factory
/// ([`build_production_engine_or_failed`]).
#[must_use]
pub fn updater_runtime_service() -> RustServiceHandle {
    updater_runtime_service_with_engine(build_production_engine_or_failed())
}

/// Builds a [`RustServiceHandle`] backed by an explicit `engine`.
#[must_use]
pub fn updater_runtime_service_with_engine(engine: Arc<DirectUpdaterEngine>) -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_UPDATER_SERVICE_ID.0),
        NV_MOD_UPDATER_SCHEMA_HASH,
        engine,
        wire_to_direct_updater_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical updater wire frames onto [`DirectUpdaterEngine`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_updater_service(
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
        0 | NV_MOD_UPDATER_METHOD_CHECK | NV_MOD_UPDATER_METHOD_DOWNLOAD
        | NV_MOD_UPDATER_METHOD_APPLY => {
            // SAFETY: Forwarded `NvDirectWireBridgeFn` contract.
            unsafe {
                dispatch_rust_async_wire::<DirectUpdaterEngine, _>(
                    ops,
                    surface,
                    request_id,
                    method_id,
                    req_ptr,
                    req_len,
                    on_done,
                    done_ctx,
                    InterfaceId(NV_MOD_UPDATER_SERVICE_ID.0),
                    NV_MOD_UPDATER_SCHEMA_HASH,
                    |mut engine, req_id, mid, req, responder| {
                        dispatch_updater_wire_async(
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
        }
        _ => {
            // SAFETY: Forwarded `NvDirectWireBridgeFn` contract.
            unsafe {
                dispatch_rust_sync_wire::<DirectUpdaterEngine, _>(
                    ops,
                    surface,
                    request_id,
                    method_id,
                    req_ptr,
                    req_len,
                    on_done,
                    done_ctx,
                    InterfaceId(NV_MOD_UPDATER_SERVICE_ID.0),
                    NV_MOD_UPDATER_SCHEMA_HASH,
                    |mut engine, mid, req, reply| dispatch_updater_wire(&mut engine, mid, req, reply),
                )
            }
        }
    }
}

static UPDATER_SERVICE_SLOT: Mutex<Option<RustServiceHandle>> = Mutex::new(None);

/// Registers the shared production [`DirectUpdaterEngine`] in the process-wide Direct-FFI
/// registries using [`build_production_engine_or_failed`].
pub fn register_production_updater_direct_service() -> NvModStatus {
    register_updater_direct_service(build_production_engine_or_failed())
}

/// Registers `engine` in the process-wide Direct-FFI registries.
pub fn register_updater_direct_service(engine: Arc<DirectUpdaterEngine>) -> NvModStatus {
    let mut slot = UPDATER_SERVICE_SLOT.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_some() {
        return NvModStatus::Ok;
    }
    let handle = updater_runtime_service_with_engine(engine);
    // SAFETY: `handle` remains pinned inside `UPDATER_SERVICE_SLOT` until unregistered.
    let status = unsafe { handle.register_in_process() };
    if status != NvModStatus::Ok {
        return status;
    }
    *slot = Some(handle);
    NvModStatus::Ok
}

/// Unregisters the process-wide [`DirectUpdaterEngine`], if registered.
pub fn unregister_updater_direct_service() -> NvModStatus {
    let mut slot = UPDATER_SERVICE_SLOT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(handle) = slot.take() else {
        return NvModStatus::Ok;
    };
    if let Some(draining) = handle.begin_unregister_in_process() {
        draining.wait();
    }
    drop(handle);
    NvModStatus::Ok
}
