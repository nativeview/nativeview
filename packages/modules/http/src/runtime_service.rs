//! Runtime-router Direct-FFI wire bridge registration for [`DirectHttpEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`] and [`nativeview_abi::dispatch_rust_async_wire`]
//! so `nativeview-http` duplicates zero runtime, ops-table, or host-registry plumbing.

use core::ffi::c_void;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    InterfaceId, NvAsyncBytesDone, NvModStatus, RustServiceHandle, RustServiceOps, SurfaceToken,
    dispatch_rust_async_wire, dispatch_rust_sync_wire,
};

use crate::client::{HttpClient, HttpClientConfig};
use crate::direct::DirectHttpEngine;
use crate::spec::wire::{dispatch_http_wire, dispatch_http_wire_async};
use crate::spec::{
    NV_MOD_HTTP_METHOD_PAUSE_TRANSFER, NV_MOD_HTTP_METHOD_SEND,
    NV_MOD_HTTP_METHOD_SEND_WITH_SESSION, NV_MOD_HTTP_METHOD_WRITE_STREAM_CHUNK,
    NV_MOD_HTTP_SCHEMA_HASH, NV_MOD_HTTP_SERVICE_ID,
};
use crate::{SchemePolicy, SsrfPolicy};

/// Shared [`RustServiceOps`] layout used when registering [`DirectHttpEngine`] on `libnv_runtime`.
pub type HttpRuntimeServiceOps = RustServiceOps;

/// Owned [`RustServiceHandle`] for registering a [`DirectHttpEngine`] into `libnv_runtime`.
pub type HttpRuntimeServiceHandle = RustServiceHandle;

/// Builds a [`RustServiceHandle`] backed by a new [`DirectHttpEngine`] using `config`.
#[must_use]
pub fn http_runtime_service_with_config(config: HttpClientConfig) -> RustServiceHandle {
    http_runtime_service_with_engine(Arc::new(DirectHttpEngine::with_client(
        HttpClient::with_config(config),
    )))
}

/// Builds a [`RustServiceHandle`] backed by an existing [`DirectHttpEngine`].
#[must_use]
pub fn http_runtime_service_with_engine(engine: Arc<DirectHttpEngine>) -> RustServiceHandle {
    RustServiceHandle::new(
        InterfaceId(NV_MOD_HTTP_SERVICE_ID.0),
        NV_MOD_HTTP_SCHEMA_HASH,
        engine,
        wire_to_direct_http_service,
    )
}

/// Returns an [`HttpClientConfig`] honoring `allow_loopback` (HTTPS-only + block-non-global when
/// `false`; HTTP+HTTPS + loopback-allowed when `true`).
#[must_use]
pub fn http_service_config(allow_loopback: bool) -> HttpClientConfig {
    HttpClientConfig {
        scheme_policy: if allow_loopback {
            SchemePolicy::HttpAndHttps
        } else {
            SchemePolicy::HttpsOnly
        },
        ssrf_policy: if allow_loopback {
            SsrfPolicy::AllowLoopback
        } else {
            SsrfPolicy::BlockNonGlobal
        },
        ..HttpClientConfig::default()
    }
}

/// Raw wire-to-direct bridge dispatching canonical HTTP wire frames (and `method_id == 0` wire
/// cancel sentinels) onto [`DirectHttpEngine`] via [`dispatch_rust_async_wire`].
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_http_service(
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
        0
        | NV_MOD_HTTP_METHOD_SEND
        | NV_MOD_HTTP_METHOD_SEND_WITH_SESSION
        | NV_MOD_HTTP_METHOD_WRITE_STREAM_CHUNK
        | NV_MOD_HTTP_METHOD_PAUSE_TRANSFER => {
            // SAFETY: Forwarded `NvDirectWireBridgeFn` contract.
            unsafe {
                dispatch_rust_async_wire::<DirectHttpEngine, _>(
                    ops,
                    surface,
                    request_id,
                    method_id,
                    req_ptr,
                    req_len,
                    on_done,
                    done_ctx,
                    InterfaceId(NV_MOD_HTTP_SERVICE_ID.0),
                    NV_MOD_HTTP_SCHEMA_HASH,
                    |mut engine, req_id, mid, req, responder| {
                        dispatch_http_wire_async(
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
        }
        _ => {
            // SAFETY: Forwarded `NvDirectWireBridgeFn` contract.
            unsafe {
                dispatch_rust_sync_wire::<DirectHttpEngine, _>(
                    ops,
                    surface,
                    request_id,
                    method_id,
                    req_ptr,
                    req_len,
                    on_done,
                    done_ctx,
                    InterfaceId(NV_MOD_HTTP_SERVICE_ID.0),
                    NV_MOD_HTTP_SCHEMA_HASH,
                    |mut engine, mid, req, reply| dispatch_http_wire(&mut engine, mid, req, reply),
                )
            }
        }
    }
}

struct RegisteredHttpService {
    handle: RustServiceHandle,
    allow_local_dev: bool,
    ref_count: usize,
}

static HTTP_SERVICE_SLOT: Mutex<Option<RegisteredHttpService>> = Mutex::new(None);

/// Registers (or increments the reference count of) an in-process [`DirectHttpEngine`] in
/// [`nativeview_abi::DirectHostRegistry::global`] and
/// [`nativeview_abi::DirectWireBridgeRegistry::global`].
///
/// Re-registering with a mismatched `allow_local_dev` policy while active is rejected with
/// [`NvModStatus::InvalidArg`] so strict HTTPS/SSRF policy cannot be weakened across sessions.
pub fn register_http_direct_service(allow_local_dev: bool) -> NvModStatus {
    let mut slot = HTTP_SERVICE_SLOT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = slot.as_mut() {
        if existing.allow_local_dev != allow_local_dev {
            return NvModStatus::InvalidArg;
        }
        existing.ref_count = existing.ref_count.saturating_add(1);
        return NvModStatus::Ok;
    }

    let handle = http_runtime_service_with_config(http_service_config(allow_local_dev));
    // SAFETY: `handle` remains pinned inside `HTTP_SERVICE_SLOT` until unregistered and drained.
    let status = unsafe { handle.register_in_process() };
    if status != NvModStatus::Ok {
        return status;
    }
    *slot = Some(RegisteredHttpService {
        handle,
        allow_local_dev,
        ref_count: 1,
    });
    NvModStatus::Ok
}

/// Decrements the reference count and unregisters the in-process [`DirectHttpEngine`] when the
/// final holder releases it (draining leases and dropping the worker pool on a detached thread).
pub fn unregister_http_direct_service() -> NvModStatus {
    let mut slot = HTTP_SERVICE_SLOT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(entry) = slot.as_mut() else {
        return NvModStatus::Ok;
    };
    if entry.ref_count > 1 {
        entry.ref_count -= 1;
        return NvModStatus::Ok;
    }
    // Out of the registry before the slot is free again: no caller finds a service that is going
    // away, and the next registration does not meet it. Only the draining may take long.
    let draining = entry.handle.begin_unregister_in_process();
    if let Some(entry) = slot.take() {
        let _ = std::thread::Builder::new()
            .name("nv-http-teardown".into())
            .spawn(move || {
                if let Some(draining) = draining {
                    draining.wait();
                }
                drop(entry);
            });
    }
    NvModStatus::Ok
}
