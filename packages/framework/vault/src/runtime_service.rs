//! Runtime-router Direct-FFI wire bridge registration for [`DirectVaultEngine`].
//!
//! Dispatches synchronous methods zero-alloc via [`nativeview_abi::dispatch_rust_sync_wire`] and
//! asynchronous Argon2id portable methods (+ `method_id == 0` cancel sentinels) off-thread via
//! [`nativeview_abi::dispatch_rust_async_wire`].

use core::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{
    dispatch_rust_async_wire, dispatch_rust_sync_wire, InterfaceId, NvAsyncBytesDone, NvModStatus,
    RuntimeServiceSlot, RustServiceHandle, RustServiceOps, SurfaceToken,
};

use crate::direct::DirectVaultEngine;
use crate::spec::wire::{dispatch_vault_wire, dispatch_vault_wire_async};
use crate::spec::{
    NV_MOD_VAULT_METHOD_OPEN_PORTABLE, NV_MOD_VAULT_METHOD_SEAL_PORTABLE, NV_MOD_VAULT_SCHEMA_HASH,
    NV_MOD_VAULT_SERVICE_ID,
};

/// Shared [`RustServiceOps`] layout used when registering `vault` on `libnv_runtime`.
pub type VaultRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `vault` into `libnv_runtime`.
pub type VaultRuntimeServiceHandle = RustServiceHandle;

/// Builds a [`RustServiceHandle`] backed by a fresh [`DirectVaultEngine`].
#[must_use]
pub fn vault_runtime_service() -> RustServiceHandle {
    vault_runtime_service_with_engine(Arc::new(DirectVaultEngine::new()))
}

/// Builds a [`RustServiceHandle`] backed by an existing [`DirectVaultEngine`].
#[must_use]
pub fn vault_runtime_service_with_engine(engine: Arc<DirectVaultEngine>) -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_VAULT_SERVICE_ID.0),
        NV_MOD_VAULT_SCHEMA_HASH,
        engine,
        wire_to_direct_vault_service,
    )
}

#[inline]
const fn is_async_method(method_id: u32) -> bool {
    method_id == 0
        || method_id == NV_MOD_VAULT_METHOD_SEAL_PORTABLE
        || method_id == NV_MOD_VAULT_METHOD_OPEN_PORTABLE
}

/// Raw wire-to-direct bridge dispatching canonical `Vault` wire frames onto [`DirectVaultEngine`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_vault_service(
    ops: *const c_void,
    surface: SurfaceToken,
    request_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    if is_async_method(method_id) {
        // SAFETY: Forwarded `NvDirectWireBridgeFn` contract.
        unsafe {
            dispatch_rust_async_wire::<DirectVaultEngine, _>(
                ops,
                surface,
                request_id,
                method_id,
                req_ptr,
                req_len,
                on_done,
                done_ctx,
                InterfaceId(NV_MOD_VAULT_SERVICE_ID.0),
                NV_MOD_VAULT_SCHEMA_HASH,
                |mut engine, req_id, mid, req, responder| {
                    dispatch_vault_wire_async(
                        &mut engine,
                        req_id,
                        mid,
                        req,
                        responder.into_transport_done(),
                    );
                    NvModStatus::Ok
                },
            )
        }
    } else {
        // SAFETY: Forwarded `NvDirectWireBridgeFn` contract.
        unsafe {
            dispatch_rust_sync_wire::<DirectVaultEngine, _>(
                ops,
                surface,
                request_id,
                method_id,
                req_ptr,
                req_len,
                on_done,
                done_ctx,
                InterfaceId(NV_MOD_VAULT_SERVICE_ID.0),
                NV_MOD_VAULT_SCHEMA_HASH,
                |mut engine, mid, req, reply| dispatch_vault_wire(&mut engine, mid, req, reply),
            )
        }
    }
}

static VAULT_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the `Vault` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_vault_direct_service() -> NvModStatus {
    VAULT_SERVICE_SLOT.replace_in_process(vault_runtime_service())
}

/// Unregisters the in-process `Vault` service registered by [`register_vault_direct_service`].
pub fn unregister_vault_direct_service() -> NvModStatus {
    VAULT_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
