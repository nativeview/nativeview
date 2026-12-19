//! Runtime-router Direct-FFI wire bridge registration for [`DirectChartsEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`], [`nativeview_abi::RuntimeServiceSlot`], and
//! [`nativeview_abi::dispatch_rust_sync_wire`] so `nativeview-charts` duplicates zero runtime,
//! ops-table, or host-registry plumbing and takes zero locks on stateless chart dispatch.

use core::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{
    InterfaceId, NvAsyncBytesDone, NvModStatus, RuntimeServiceSlot, RustServiceHandle,
    RustServiceOps, SurfaceToken, dispatch_rust_sync_wire,
};

use crate::direct::DirectChartsEngine;
use crate::spec::wire::dispatch_charts_wire;
use crate::spec::{NV_MOD_CHARTS_SCHEMA_HASH, NV_MOD_CHARTS_SERVICE_ID};

/// Shared [`RustServiceOps`] layout used when registering `charts` on `libnv_runtime`.
pub type ChartsRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `charts` into `libnv_runtime`.
pub type ChartsRuntimeServiceHandle = RustServiceHandle;

/// Builds a stateless [`RustServiceHandle`] dispatched via [`wire_to_direct_charts_service`].
#[must_use]
pub fn charts_runtime_service() -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_CHARTS_SERVICE_ID.0),
        NV_MOD_CHARTS_SCHEMA_HASH,
        Arc::new(()),
        wire_to_direct_charts_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical `Charts` wire frames synchronously onto
/// [`DirectChartsEngine`] via [`dispatch_rust_sync_wire`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_charts_service(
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
        dispatch_rust_sync_wire::<(), _>(
            ops,
            surface,
            request_id,
            method_id,
            req_ptr,
            req_len,
            on_done,
            done_ctx,
            InterfaceId(NV_MOD_CHARTS_SERVICE_ID.0),
            NV_MOD_CHARTS_SCHEMA_HASH,
            |_unit, mid, req, reply| dispatch_charts_wire::<DirectChartsEngine>(mid, req, reply),
        )
    }
}

static CHARTS_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the stateless `Charts` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_charts_direct_service() -> NvModStatus {
    CHARTS_SERVICE_SLOT.replace_in_process(charts_runtime_service())
}

/// Unregisters the in-process `Charts` service registered by [`register_charts_direct_service`].
pub fn unregister_charts_direct_service() -> NvModStatus {
    CHARTS_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
