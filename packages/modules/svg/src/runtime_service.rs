//! Runtime-router Direct-FFI wire bridge registration for [`DirectSvgEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`], [`nativeview_abi::RuntimeServiceSlot`], and
//! [`nativeview_abi::dispatch_rust_sync_wire`].

use core::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{
    dispatch_rust_sync_wire, InterfaceId, NvAsyncBytesDone, NvModStatus, RuntimeServiceSlot,
    RustServiceHandle, RustServiceOps, SurfaceToken,
};

use crate::direct::DirectSvgEngine;
use crate::spec::wire::dispatch_svg_wire;
use crate::spec::{NV_MOD_SVG_SCHEMA_HASH, NV_MOD_SVG_SERVICE_ID};

/// Shared [`RustServiceOps`] layout used when registering `svg` on `libnv_runtime`.
pub type SvgRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `svg` into `libnv_runtime`.
pub type SvgRuntimeServiceHandle = RustServiceHandle;

/// Builds a stateless [`RustServiceHandle`] dispatched via [`wire_to_direct_svg_service`].
#[must_use]
pub fn svg_runtime_service() -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_SVG_SERVICE_ID.0),
        NV_MOD_SVG_SCHEMA_HASH,
        Arc::new(()),
        wire_to_direct_svg_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical `Svg` wire frames synchronously onto
/// [`DirectSvgEngine`] via [`dispatch_rust_sync_wire`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_svg_service(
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
            InterfaceId(NV_MOD_SVG_SERVICE_ID.0),
            NV_MOD_SVG_SCHEMA_HASH,
            |_unit, mid, req, reply| dispatch_svg_wire::<DirectSvgEngine>(mid, req, reply),
        )
    }
}

static SVG_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the stateless `Svg` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_svg_direct_service() -> NvModStatus {
    SVG_SERVICE_SLOT.replace_in_process(svg_runtime_service())
}

/// Unregisters the in-process `Svg` service registered by [`register_svg_direct_service`].
pub fn unregister_svg_direct_service() -> NvModStatus {
    SVG_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
