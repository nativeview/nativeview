//! Runtime-router Direct-FFI wire bridge registration for [`DirectDocumentExtractEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`], [`nativeview_abi::RuntimeServiceSlot`],
//! [`nativeview_abi::dispatch_rust_sync_wire`], and [`nativeview_abi::dispatch_rust_async_wire`]
//! (using EXT-2 generated [`dispatch_document_extract_wire_async`]) so synchronous methods stay
//! zero-allocation and async methods run off the caller thread with cancellation support.

use core::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{
    dispatch_rust_async_wire, dispatch_rust_sync_wire, InterfaceId, NvAsyncBytesDone, NvModStatus,
    RuntimeServiceSlot, RustServiceHandle, RustServiceOps, SurfaceToken,
};

use crate::direct::DirectDocumentExtractEngine;
use crate::spec::wire::{dispatch_document_extract_wire, dispatch_document_extract_wire_async};
use crate::spec::{
    NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_KIND, NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_MIME,
    NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_BYTES, NV_MOD_DOCUMENT_EXTRACT_SCHEMA_HASH,
    NV_MOD_DOCUMENT_EXTRACT_SERVICE_ID,
};

/// Shared [`RustServiceOps`] layout used when registering `document-extract` on `libnv_runtime`.
pub type DocumentExtractRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering `document-extract` into `libnv_runtime`.
pub type DocumentExtractRuntimeServiceHandle = RustServiceHandle;

/// Builds a stateless [`RustServiceHandle`] dispatched via [`wire_to_direct_document_extract_service`].
#[must_use]
pub fn document_extract_runtime_service() -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_DOCUMENT_EXTRACT_SERVICE_ID.0),
        NV_MOD_DOCUMENT_EXTRACT_SCHEMA_HASH,
        Arc::new(()),
        wire_to_direct_document_extract_service,
    )
}

/// Raw wire-to-direct bridge dispatching canonical `DocumentExtract` wire frames onto
/// [`DirectDocumentExtractEngine`]: synchronous methods via [`dispatch_rust_sync_wire`] and
/// async methods (plus `method_id == 0` wire cancel sentinels) via [`dispatch_rust_async_wire`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_document_extract_service(
    ops: *const c_void,
    surface: SurfaceToken,
    request_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    match method_id {
        NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_KIND
        | NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_MIME
        | NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_BYTES => {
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
                    InterfaceId(NV_MOD_DOCUMENT_EXTRACT_SERVICE_ID.0),
                    NV_MOD_DOCUMENT_EXTRACT_SCHEMA_HASH,
                    |_unit, mid, req, reply| {
                        dispatch_document_extract_wire::<DirectDocumentExtractEngine>(
                            mid, req, reply,
                        )
                    },
                )
            }
        }
        _ => {
            // SAFETY: Forwarded `NvDirectWireBridgeFn` contract.
            unsafe {
                dispatch_rust_async_wire::<(), _>(
                    ops,
                    surface,
                    request_id,
                    method_id,
                    req_ptr,
                    req_len,
                    on_done,
                    done_ctx,
                    InterfaceId(NV_MOD_DOCUMENT_EXTRACT_SERVICE_ID.0),
                    NV_MOD_DOCUMENT_EXTRACT_SCHEMA_HASH,
                    |_unit, req_id, mid, req, responder| {
                        dispatch_document_extract_wire_async::<DirectDocumentExtractEngine>(
                            req_id,
                            mid,
                            req,
                            responder.into_transport_done(),
                        );
                        NvModStatus::Ok
                    },
                )
            }
        }
    }
}

static DOCUMENT_EXTRACT_SERVICE_SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

/// Registers the stateless `DocumentExtract` service in [`nativeview_abi::DirectHostRegistry::global`]
/// and [`nativeview_abi::DirectWireBridgeRegistry::global`].
pub fn register_document_extract_direct_service() -> NvModStatus {
    DOCUMENT_EXTRACT_SERVICE_SLOT.replace_in_process(document_extract_runtime_service())
}

/// Unregisters the in-process `DocumentExtract` service registered by
/// [`register_document_extract_direct_service`].
pub fn unregister_document_extract_direct_service() -> NvModStatus {
    DOCUMENT_EXTRACT_SERVICE_SLOT.clear_in_process();
    NvModStatus::Ok
}
