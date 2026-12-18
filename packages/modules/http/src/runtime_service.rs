//! Runtime-router Direct-FFI wire bridge registration for [`DirectHttpEngine`].
//!
//! Built on [`nativeview_abi::RustServiceHandle`] and [`nativeview_abi::dispatch_rust_async_wire`]
//! so `nativeview-http` duplicates zero runtime, ops-table, or host-registry plumbing.

use core::ffi::c_void;
use std::sync::{Arc, Mutex};

use nativeview_abi::codec::{NvDecode, NvEncode, TransportError};
use nativeview_abi::{
    dispatch_rust_async_wire, InterfaceId, NvAsyncBytesDone, NvModStatus, RustServiceHandle,
    RustServiceOps, SurfaceToken,
};

use crate::client::{HttpClient, HttpClientConfig};
use crate::direct::{DirectHttpEngine, HttpAsyncBackend};
use crate::spec::{
    HttpRequest, NV_MOD_HTTP_METHOD_SEND, NV_MOD_HTTP_SCHEMA_HASH, NV_MOD_HTTP_SERVICE_ID,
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
            |engine, req_id, mid, req, responder| {
                if mid == 0 {
                    let Ok(bytes): Result<[u8; 8], _> = req.try_into() else {
                        responder.err(NvModStatus::InvalidArg);
                        return NvModStatus::Ok;
                    };
                    engine.cancel(u64::from_le_bytes(bytes));
                    responder.ok(&[]);
                    return NvModStatus::Ok;
                }
                if mid != NV_MOD_HTTP_METHOD_SEND {
                    responder.err(NvModStatus::Unsupported);
                    return NvModStatus::Ok;
                }
                let decoded = match HttpRequest::decode_exact(req) {
                    Ok(r) => r,
                    Err(e) => {
                        responder.err(NvModStatus::from(TransportError::Codec(e)));
                        return NvModStatus::Ok;
                    }
                };
                let _ = engine.send_with_id(
                    req_id,
                    decoded,
                    Box::new(move |res| {
                        nativeview_abi::wire_dispatch_async_reply(
                            res,
                            Box::new(move |wire_res| match wire_res {
                                Ok(bytes) => responder.ok(&bytes),
                                Err(err) => responder.err(NvModStatus::from(err)),
                            }),
                            TransportError::from,
                            |ok, w| NvEncode::encode(&ok, w),
                        );
                    }),
                );
                NvModStatus::Ok
            },
        )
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
    let removed = {
        let mut slot = HTTP_SERVICE_SLOT.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = slot.as_mut() else {
            return NvModStatus::Ok;
        };
        if entry.ref_count > 1 {
            entry.ref_count -= 1;
            return NvModStatus::Ok;
        }
        slot.take()
    };
    if let Some(entry) = removed {
        let _ = std::thread::Builder::new()
            .name("nv-http-teardown".into())
            .spawn(move || {
                let _ = entry.handle.unregister_in_process();
                drop(entry);
            });
    }
    NvModStatus::Ok
}
