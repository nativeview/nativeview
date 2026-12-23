//! Runtime-router Direct-FFI wire bridge registration for [`DirectLottieEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`], [`nativeview_abi::RuntimeServiceSlot`], and
//! [`nativeview_abi::dispatch_rust_sync_wire`].

use core::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{
    InterfaceId, NvAsyncBytesDone, NvModStatus, RuntimeServiceSlot, RustServiceHandle,
    RustServiceOps, SurfaceToken, dispatch_rust_sync_wire,
};

use crate::direct::DirectLottieEngine;
use crate::spec::wire::dispatch_lottie_wire;
use crate::spec::{NV_MOD_LOTTIE_SCHEMA_HASH, NV_MOD_LOTTIE_SERVICE_ID};

/// Shared [`RustServiceOps`] layout used when registering `lottie` on `libnv_runtime`.
pub type LottieRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `lottie` into `libnv_runtime`.
pub type LottieRuntimeServiceHandle = RustServiceHandle;

/// Builds a stateless [`RustServiceHandle`] dispatched via [`wire_to_direct_lottie_service`].
#[must_use]
pub fn lottie_runtime_service() -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_LOTTIE_SERVICE_ID.0),
        NV_MOD_LOTTIE_SCHEMA_HASH,
        Arc::new(()),
        wire_to_direct_lottie_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical `Lottie` wire frames synchronously onto
/// [`DirectLottieEngine`] via [`dispatch_rust_sync_wire`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_lottie_service(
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
            InterfaceId(NV_MOD_LOTTIE_SERVICE_ID.0),
            NV_MOD_LOTTIE_SCHEMA_HASH,
            |_unit, mid, req, reply| dispatch_lottie_wire::<DirectLottieEngine>(mid, req, reply),
        )
    }
}

static LOTTIE_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the stateless `Lottie` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_lottie_direct_service() -> NvModStatus {
    LOTTIE_SERVICE_SLOT.replace_in_process(lottie_runtime_service())
}

/// Unregisters the in-process `Lottie` service registered by [`register_lottie_direct_service`].
pub fn unregister_lottie_direct_service() -> NvModStatus {
    LOTTIE_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
