//! Runtime-router Direct-FFI wire bridge registration for [`DirectI18nEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`], [`nativeview_abi::RuntimeServiceSlot`], and
//! [`nativeview_abi::dispatch_rust_sync_wire`] so `nativeview-i18n` duplicates zero runtime,
//! ops-table, or host-registry plumbing.

use core::ffi::c_void;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    InterfaceId, NvAsyncBytesDone, NvModStatus, RuntimeServiceSlot, RustServiceHandle,
    RustServiceOps, SurfaceToken, dispatch_rust_sync_wire,
};

use crate::direct::DirectI18nEngine;
use crate::spec::wire::dispatch_i18n_wire;
use crate::spec::{NV_MOD_I18N_SCHEMA_HASH, NV_MOD_I18N_SERVICE_ID};

/// Shared [`RustServiceOps`] layout used when registering `i18n` on `libnv_runtime`.
pub type I18nRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `i18n` into `libnv_runtime`.
pub type I18nRuntimeServiceHandle = RustServiceHandle;

/// Builds a stateful [`RustServiceHandle`] backed by [`DirectI18nEngine`].
#[must_use]
pub fn i18n_runtime_service() -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_I18N_SERVICE_ID.0),
        NV_MOD_I18N_SCHEMA_HASH,
        Arc::new(Mutex::new(DirectI18nEngine::new())),
        wire_to_direct_i18n_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical `I18n` wire frames synchronously onto
/// [`DirectI18nEngine`] via [`dispatch_rust_sync_wire`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_i18n_service(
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
        dispatch_rust_sync_wire::<Mutex<DirectI18nEngine>, _>(
            ops,
            surface,
            request_id,
            method_id,
            req_ptr,
            req_len,
            on_done,
            done_ctx,
            InterfaceId(NV_MOD_I18N_SERVICE_ID.0),
            NV_MOD_I18N_SCHEMA_HASH,
            |state, mid, req, reply| {
                let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                dispatch_i18n_wire(&mut *guard, mid, req, reply)
            },
        )
    }
}

static I18N_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the `I18n` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_i18n_direct_service() -> NvModStatus {
    I18N_SERVICE_SLOT.replace_in_process(i18n_runtime_service())
}

/// Unregisters the in-process `I18n` service registered by [`register_i18n_direct_service`].
pub fn unregister_i18n_direct_service() -> NvModStatus {
    I18N_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
