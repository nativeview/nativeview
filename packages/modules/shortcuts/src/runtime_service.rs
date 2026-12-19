//! Runtime-router Direct-FFI wire bridge registration for [`DirectShortcutsEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`], [`nativeview_abi::RuntimeServiceSlot`], and
//! [`nativeview_abi::dispatch_rust_sync_wire`] so `nativeview-shortcuts` duplicates zero runtime,
//! ops-table, or host-registry plumbing.

use core::ffi::c_void;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    dispatch_rust_sync_wire, InterfaceId, NvAsyncBytesDone, NvModStatus, RuntimeServiceSlot,
    RustServiceHandle, RustServiceOps, SurfaceToken,
};

use crate::direct::DirectShortcutsEngine;
use crate::spec::wire::dispatch_shortcuts_wire;
use crate::spec::{NV_MOD_SHORTCUTS_SCHEMA_HASH, NV_MOD_SHORTCUTS_SERVICE_ID};

/// Shared [`RustServiceOps`] layout used when registering `shortcuts` on `libnv_runtime`.
pub type ShortcutsRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `shortcuts` into `libnv_runtime`.
pub type ShortcutsRuntimeServiceHandle = RustServiceHandle;

/// Builds a stateful [`RustServiceHandle`] dispatched via [`wire_to_direct_shortcuts_service`].
#[must_use]
pub fn shortcuts_runtime_service() -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_SHORTCUTS_SERVICE_ID.0),
        NV_MOD_SHORTCUTS_SCHEMA_HASH,
        Arc::new(Mutex::new(DirectShortcutsEngine::default())),
        wire_to_direct_shortcuts_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical `Shortcuts` wire frames synchronously onto
/// [`DirectShortcutsEngine`] via [`dispatch_rust_sync_wire`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_shortcuts_service(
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
        dispatch_rust_sync_wire::<Mutex<DirectShortcutsEngine>, _>(
            ops,
            surface,
            request_id,
            method_id,
            req_ptr,
            req_len,
            on_done,
            done_ctx,
            InterfaceId(NV_MOD_SHORTCUTS_SERVICE_ID.0),
            NV_MOD_SHORTCUTS_SCHEMA_HASH,
            |state, mid, req, reply| {
                let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                dispatch_shortcuts_wire(&mut *guard, mid, req, reply)
            },
        )
    }
}

static SHORTCUTS_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the `Shortcuts` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_shortcuts_direct_service() -> NvModStatus {
    SHORTCUTS_SERVICE_SLOT.replace_in_process(shortcuts_runtime_service())
}

/// Unregisters the in-process `Shortcuts` service registered by [`register_shortcuts_direct_service`].
pub fn unregister_shortcuts_direct_service() -> NvModStatus {
    SHORTCUTS_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
