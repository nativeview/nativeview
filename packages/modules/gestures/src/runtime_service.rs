//! Runtime-router Direct-FFI wire bridge registration for [`DirectGesturesEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`], [`nativeview_abi::RuntimeServiceSlot`], and
//! [`nativeview_abi::dispatch_rust_sync_wire`] so `nativeview-gestures` duplicates zero runtime,
//! ops-table, or host-registry plumbing.

use core::ffi::c_void;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    InterfaceId, NvAsyncBytesDone, NvModStatus, RuntimeServiceSlot, RustServiceHandle,
    RustServiceOps, SurfaceToken, dispatch_rust_sync_wire,
};

use crate::direct::DirectGesturesEngine;
use crate::spec::wire::dispatch_gestures_wire;
use crate::spec::{NV_MOD_GESTURES_SCHEMA_HASH, NV_MOD_GESTURES_SERVICE_ID};

/// Shared [`RustServiceOps`] layout used when registering `gestures` on `libnv_runtime`.
pub type GesturesRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `gestures` into `libnv_runtime`.
pub type GesturesRuntimeServiceHandle = RustServiceHandle;

/// Builds a stateful [`RustServiceHandle`] backed by [`DirectGesturesEngine`].
#[must_use]
pub fn gestures_runtime_service() -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_GESTURES_SERVICE_ID.0),
        NV_MOD_GESTURES_SCHEMA_HASH,
        Arc::new(Mutex::new(DirectGesturesEngine::new())),
        wire_to_direct_gestures_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical `Gestures` wire frames synchronously onto
/// [`DirectGesturesEngine`] via [`dispatch_rust_sync_wire`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_gestures_service(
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
        dispatch_rust_sync_wire::<Mutex<DirectGesturesEngine>, _>(
            ops,
            surface,
            request_id,
            method_id,
            req_ptr,
            req_len,
            on_done,
            done_ctx,
            InterfaceId(NV_MOD_GESTURES_SERVICE_ID.0),
            NV_MOD_GESTURES_SCHEMA_HASH,
            |state, mid, req, reply| {
                let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                dispatch_gestures_wire(&mut *guard, mid, req, reply)
            },
        )
    }
}

static GESTURES_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the `Gestures` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_gestures_direct_service() -> NvModStatus {
    GESTURES_SERVICE_SLOT.replace_in_process(gestures_runtime_service())
}

/// Unregisters the in-process `Gestures` service registered by [`register_gestures_direct_service`].
pub fn unregister_gestures_direct_service() -> NvModStatus {
    GESTURES_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
