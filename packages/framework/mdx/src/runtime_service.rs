//! Runtime-router Direct-FFI wire bridge registration for [`DirectMdxEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`], [`nativeview_abi::RuntimeServiceSlot`], and
//! [`nativeview_abi::dispatch_rust_sync_wire`] so `nativeview-mdx` duplicates zero runtime,
//! ops-table, or host-registry plumbing.

use core::ffi::c_void;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    InterfaceId, NvAsyncBytesDone, NvModStatus, RuntimeServiceSlot, RustServiceHandle,
    RustServiceOps, SurfaceToken, dispatch_rust_sync_wire,
};

use crate::direct::DirectMdxEngine;
use crate::spec::wire::dispatch_mdx_wire;
use crate::spec::{NV_MOD_MDX_SCHEMA_HASH, NV_MOD_MDX_SERVICE_ID};

/// Shared [`RustServiceOps`] layout used when registering `mdx` on `libnv_runtime`.
pub type MdxRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `mdx` into `libnv_runtime`.
pub type MdxRuntimeServiceHandle = RustServiceHandle;

/// Builds a stateful [`RustServiceHandle`] backed by [`DirectMdxEngine`].
#[must_use]
pub fn mdx_runtime_service() -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_MDX_SERVICE_ID.0),
        NV_MOD_MDX_SCHEMA_HASH,
        Arc::new(Mutex::new(DirectMdxEngine::new())),
        wire_to_direct_mdx_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical `Mdx` wire frames synchronously onto
/// [`DirectMdxEngine`] via [`dispatch_rust_sync_wire`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_mdx_service(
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
        dispatch_rust_sync_wire::<Mutex<DirectMdxEngine>, _>(
            ops,
            surface,
            request_id,
            method_id,
            req_ptr,
            req_len,
            on_done,
            done_ctx,
            InterfaceId(NV_MOD_MDX_SERVICE_ID.0),
            NV_MOD_MDX_SCHEMA_HASH,
            |state, mid, req, reply| {
                let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                dispatch_mdx_wire(&mut *guard, mid, req, reply)
            },
        )
    }
}

static MDX_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the `Mdx` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_mdx_direct_service() -> NvModStatus {
    MDX_SERVICE_SLOT.replace_in_process(mdx_runtime_service())
}

/// Unregisters the in-process `Mdx` service registered by [`register_mdx_direct_service`].
pub fn unregister_mdx_direct_service() -> NvModStatus {
    MDX_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
