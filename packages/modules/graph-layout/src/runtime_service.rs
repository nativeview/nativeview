//! Runtime-router Direct-FFI wire bridge registration for [`DirectGraphLayoutEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`], [`nativeview_abi::RuntimeServiceSlot`], and
//! [`nativeview_abi::dispatch_rust_sync_wire`] so `nativeview-graph-layout` duplicates zero
//! runtime, ops-table, or host-registry plumbing.

use core::ffi::c_void;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    InterfaceId, NvAsyncBytesDone, NvModStatus, RuntimeServiceSlot, RustServiceHandle,
    RustServiceOps, SurfaceToken, dispatch_rust_sync_wire,
};

use crate::direct::DirectGraphLayoutEngine;
use crate::spec::wire::dispatch_graph_layout_wire;
use crate::spec::{NV_MOD_GRAPH_LAYOUT_SCHEMA_HASH, NV_MOD_GRAPH_LAYOUT_SERVICE_ID};

/// Shared [`RustServiceOps`] layout used when registering `graph-layout` on `libnv_runtime`.
pub type GraphLayoutRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `graph-layout` into `libnv_runtime`.
pub type GraphLayoutRuntimeServiceHandle = RustServiceHandle;

/// Builds a stateful [`RustServiceHandle`] backed by [`DirectGraphLayoutEngine`].
#[must_use]
pub fn graph_layout_runtime_service() -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_GRAPH_LAYOUT_SERVICE_ID.0),
        NV_MOD_GRAPH_LAYOUT_SCHEMA_HASH,
        Arc::new(Mutex::new(DirectGraphLayoutEngine::new())),
        wire_to_direct_graph_layout_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical `GraphLayout` wire frames synchronously onto
/// [`DirectGraphLayoutEngine`] via [`dispatch_rust_sync_wire`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_graph_layout_service(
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
        dispatch_rust_sync_wire::<Mutex<DirectGraphLayoutEngine>, _>(
            ops,
            surface,
            request_id,
            method_id,
            req_ptr,
            req_len,
            on_done,
            done_ctx,
            InterfaceId(NV_MOD_GRAPH_LAYOUT_SERVICE_ID.0),
            NV_MOD_GRAPH_LAYOUT_SCHEMA_HASH,
            |state, mid, req, reply| {
                let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                dispatch_graph_layout_wire(&mut *guard, mid, req, reply)
            },
        )
    }
}

static GRAPH_LAYOUT_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the `GraphLayout` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_graph_layout_direct_service() -> NvModStatus {
    GRAPH_LAYOUT_SERVICE_SLOT.replace_in_process(graph_layout_runtime_service())
}

/// Unregisters the in-process `GraphLayout` service registered by
/// [`register_graph_layout_direct_service`].
pub fn unregister_graph_layout_direct_service() -> NvModStatus {
    GRAPH_LAYOUT_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
