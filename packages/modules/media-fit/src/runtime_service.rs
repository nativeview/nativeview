//! Runtime-router Direct-FFI wire bridge registration for [`DirectMediaFitEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`], [`nativeview_abi::RuntimeServiceSlot`], and
//! [`nativeview_abi::dispatch_rust_sync_wire`] so `nativeview-media-fit` duplicates zero runtime,
//! ops-table, or host-registry plumbing and takes zero locks on the stateless math hot path.

use core::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{
    dispatch_rust_sync_wire, InterfaceId, NvAsyncBytesDone, NvModStatus, RuntimeServiceSlot,
    RustServiceHandle, RustServiceOps, SurfaceToken,
};

use crate::direct::DirectMediaFitEngine;
use crate::spec::wire::dispatch_media_fit_wire;
use crate::spec::{NV_MOD_MEDIA_FIT_SCHEMA_HASH, NV_MOD_MEDIA_FIT_SERVICE_ID};

/// Shared [`RustServiceOps`] layout used when registering `media-fit` on `libnv_runtime`.
pub type MediaFitRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `media-fit` into `libnv_runtime`.
pub type MediaFitRuntimeServiceHandle = RustServiceHandle;

/// Builds a stateless [`RustServiceHandle`] dispatched via [`wire_to_direct_media_fit_service`].
#[must_use]
pub fn media_fit_runtime_service() -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_MEDIA_FIT_SERVICE_ID.0),
        NV_MOD_MEDIA_FIT_SCHEMA_HASH,
        Arc::new(()),
        wire_to_direct_media_fit_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical `MediaFit` wire frames synchronously onto
/// [`DirectMediaFitEngine`] via [`dispatch_rust_sync_wire`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_media_fit_service(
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
            InterfaceId(NV_MOD_MEDIA_FIT_SERVICE_ID.0),
            NV_MOD_MEDIA_FIT_SCHEMA_HASH,
            |_unit, mid, req, reply| dispatch_media_fit_wire::<DirectMediaFitEngine>(mid, req, reply),
        )
    }
}

static MEDIA_FIT_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the stateless `MediaFit` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_media_fit_direct_service() -> NvModStatus {
    MEDIA_FIT_SERVICE_SLOT.replace_in_process(media_fit_runtime_service())
}

/// Unregisters the in-process `MediaFit` service registered by [`register_media_fit_direct_service`].
pub fn unregister_media_fit_direct_service() -> NvModStatus {
    MEDIA_FIT_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
