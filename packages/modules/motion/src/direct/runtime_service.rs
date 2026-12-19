//! Runtime-router Direct-FFI wire bridge registration for [`DirectMotionEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`], [`nativeview_abi::RuntimeServiceSlot`], and
//! [`nativeview_abi::dispatch_rust_sync_wire`] so `nativeview-motion` duplicates zero runtime,
//! ops-table, or host-registry plumbing.

use core::ffi::c_void;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    dispatch_rust_sync_wire, InterfaceId, NvAsyncBytesDone, NvModStatus, RuntimeServiceSlot,
    RustServiceHandle, RustServiceOps, SurfaceToken,
};

use super::DirectMotionEngine;
use crate::spec::wire::dispatch_motion_wire;
use crate::spec::{NV_MOD_MOTION_SCHEMA_HASH, NV_MOD_MOTION_SERVICE_ID};

/// Shared [`RustServiceOps`] layout used when registering `motion` on `libnv_runtime`.
pub type MotionRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `motion` into `libnv_runtime`.
pub type MotionRuntimeServiceHandle = RustServiceHandle;

/// Builds a stateful [`RustServiceHandle`] dispatched via [`wire_to_direct_motion_service`].
#[must_use]
pub fn motion_runtime_service() -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_MOTION_SERVICE_ID.0),
        NV_MOD_MOTION_SCHEMA_HASH,
        Arc::new(Mutex::new(DirectMotionEngine::default())),
        wire_to_direct_motion_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical `Motion` wire frames synchronously onto
/// [`DirectMotionEngine`] via [`dispatch_rust_sync_wire`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_motion_service(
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
        dispatch_rust_sync_wire::<Mutex<DirectMotionEngine>, _>(
            ops,
            surface,
            request_id,
            method_id,
            req_ptr,
            req_len,
            on_done,
            done_ctx,
            InterfaceId(NV_MOD_MOTION_SERVICE_ID.0),
            NV_MOD_MOTION_SCHEMA_HASH,
            |state, mid, req, reply| {
                let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                dispatch_motion_wire(&mut *guard, mid, req, reply)
            },
        )
    }
}

static MOTION_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the `Motion` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_motion_direct_service() -> NvModStatus {
    MOTION_SERVICE_SLOT.replace_in_process(motion_runtime_service())
}

/// Unregisters the in-process `Motion` service registered by [`register_motion_direct_service`].
pub fn unregister_motion_direct_service() -> NvModStatus {
    MOTION_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
