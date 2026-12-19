//! Runtime-router Direct-FFI wire bridge registration for [`DirectIconsEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`], [`nativeview_abi::RuntimeServiceSlot`], and
//! [`nativeview_abi::dispatch_rust_sync_wire`] so `nativeview-icons` duplicates zero runtime,
//! ops-table, or host-registry plumbing.

use core::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{
    dispatch_rust_sync_wire, InterfaceId, NvAsyncBytesDone, NvModStatus, RuntimeServiceSlot,
    RustServiceHandle, RustServiceOps, SurfaceToken,
};

use crate::direct::DirectIconsEngine;
use crate::spec::wire::dispatch_icons_wire;
use crate::spec::{NV_MOD_ICONS_SCHEMA_HASH, NV_MOD_ICONS_SERVICE_ID};

/// Shared [`RustServiceOps`] layout used when registering `icons` on `libnv_runtime`.
pub type IconsRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `icons` into `libnv_runtime`.
pub type IconsRuntimeServiceHandle = RustServiceHandle;

/// Builds a [`RustServiceHandle`] backed by a fresh [`DirectIconsEngine`].
#[must_use]
pub fn icons_runtime_service() -> RustServiceHandle {
    icons_runtime_service_with_engine(Arc::new(DirectIconsEngine::new()))
}

/// Builds a [`RustServiceHandle`] backed by an existing [`DirectIconsEngine`].
#[must_use]
pub fn icons_runtime_service_with_engine(engine: Arc<DirectIconsEngine>) -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_ICONS_SERVICE_ID.0),
        NV_MOD_ICONS_SCHEMA_HASH,
        engine,
        wire_to_direct_icons_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical `Icons` wire frames synchronously onto
/// [`DirectIconsEngine`] via [`dispatch_rust_sync_wire`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_icons_service(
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
        dispatch_rust_sync_wire::<DirectIconsEngine, _>(
            ops,
            surface,
            request_id,
            method_id,
            req_ptr,
            req_len,
            on_done,
            done_ctx,
            InterfaceId(NV_MOD_ICONS_SERVICE_ID.0),
            NV_MOD_ICONS_SCHEMA_HASH,
            |mut engine, mid, req, reply| dispatch_icons_wire(&mut engine, mid, req, reply),
        )
    }
}

static ICONS_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the `Icons` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_icons_direct_service() -> NvModStatus {
    ICONS_SERVICE_SLOT.replace_in_process(icons_runtime_service())
}

/// Unregisters the in-process `Icons` service registered by [`register_icons_direct_service`].
pub fn unregister_icons_direct_service() -> NvModStatus {
    ICONS_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
