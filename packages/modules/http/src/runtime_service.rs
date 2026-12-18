//! Runtime-router Direct-FFI wire bridge registration for [`DirectHttpEngine`] (`0x0023`).
//!
//! Lets any native host or `libnv_runtime` instance route `NvRuntimeApi::invoke_host_service`
//! calls for `NV_MOD_HTTP_SERVICE_ID` (`0x0023`) directly onto the SSRF-hardened Rust
//! [`DirectHttpEngine`] (including `method_id == 0` wire cancel sentinels) without duplicating
//! wire framing or ops-table plumbing per host.

use core::ffi::c_void;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::codec::{NvDecode, NvEncode, TransportError};
use nativeview_abi::{
    DirectHostRegistry, DirectOpsHeader, DirectWireBridgeRegistry, InterfaceId, NvAsyncBytesDone,
    NvDirectWireBridgeFn, NvModStatus, OwnedHostOps, SurfaceToken, NV_DIRECT_ABI_VERSION,
};

use crate::client::{HttpClient, HttpClientConfig};
use crate::direct::{DirectHttpEngine, HttpAsyncBackend};
use crate::spec::{
    HttpRequest, NV_MOD_HTTP_METHOD_SEND, NV_MOD_HTTP_SCHEMA_HASH, NV_MOD_HTTP_SERVICE_ID,
};

/// Minimal C-ABI host ops table starting with [`DirectOpsHeader`] at offset 0 and `host_ctx`
/// (an `Arc<DirectHttpEngine>` raw pointer) at offset 24.
#[repr(C)]
pub struct HttpRuntimeServiceOps {
    header: DirectOpsHeader,
    host_ctx: *mut c_void,
}

// SAFETY: `HttpRuntimeServiceOps` holds an immutable `DirectOpsHeader` and an
// `Arc<DirectHttpEngine>` pointer (`DirectHttpEngine: Send + Sync`).
unsafe impl Send for HttpRuntimeServiceOps {}
// SAFETY: Shared references never mutate `HttpRuntimeServiceOps`.
unsafe impl Sync for HttpRuntimeServiceOps {}

unsafe fn drop_http_engine_ctx(ctx: *mut c_void) {
    if !ctx.is_null() {
        // SAFETY: `ctx` came from `Arc::into_raw(engine)`.
        unsafe { drop(Arc::from_raw(ctx.cast::<DirectHttpEngine>())) };
    }
}

#[inline]
fn finish_wire_dispatch(
    dispatch_res: std::thread::Result<NvModStatus>,
    done_called: &AtomicBool,
) -> i32 {
    match dispatch_res {
        Ok(status) => status.as_i32(),
        Err(_) => {
            if done_called.load(Ordering::Acquire) {
                NvModStatus::Ok.as_i32()
            } else {
                NvModStatus::InternalError.as_i32()
            }
        }
    }
}

/// Raw wire-to-direct bridge dispatching canonical HTTP wire frames (and `method_id == 0` wire
/// cancel sentinels) directly onto [`DirectHttpEngine`] using the caller's exact `request_id`.
///
/// # Safety
/// Satisfies the [`NvDirectWireBridgeFn`] C-ABI contract.
pub unsafe extern "C" fn wire_to_direct_http_service(
    ops: *const c_void,
    _surface: SurfaceToken,
    request_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    if ops.is_null() {
        return NvModStatus::InvalidArg.as_i32();
    }
    // SAFETY: Caller holds a `HostOpsKeepAlive` lease over a registered `HttpRuntimeServiceOps`.
    let table = unsafe { &*ops.cast::<HttpRuntimeServiceOps>() };
    if table.header.abi_version != NV_DIRECT_ABI_VERSION
        || table.header.interface_id != InterfaceId(NV_MOD_HTTP_SERVICE_ID.0)
        || table.header.schema_hash != NV_MOD_HTTP_SCHEMA_HASH
        || (table.header.struct_size as usize) < size_of::<HttpRuntimeServiceOps>()
        || table.host_ctx.is_null()
    {
        return NvModStatus::SchemaMismatch.as_i32();
    }
    // SAFETY: `sink_bytes` validates null/zero-len and pointer alignment for `req_ptr..req_len`.
    let Some(req) = (unsafe { nativeview_abi::sink_bytes(req_ptr, req_len) }) else {
        return NvModStatus::InvalidArg.as_i32();
    };
    // SAFETY: `host_ctx` is a live `Arc::into_raw` pointer pinned by the registered ops owner.
    let engine = unsafe { &*table.host_ctx.cast::<DirectHttpEngine>() };

    let ctx_addr = done_ctx as usize;
    let done_called = Arc::new(AtomicBool::new(false));
    let done_called_inner = Arc::clone(&done_called);

    let dispatch_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let deliver = move |status: i32, ptr: *const u8, len: usize| {
            if !done_called_inner.swap(true, Ordering::AcqRel) {
                // SAFETY: `on_done` + `ctx` follow the `NvAsyncBytesDone` contract.
                unsafe { on_done(ctx_addr as *mut c_void, request_id, status, ptr, len) };
            }
        };

        if method_id == 0 {
            let Ok(bytes): Result<[u8; 8], _> = req.try_into() else {
                deliver(NvModStatus::InvalidArg.as_i32(), core::ptr::null(), 0);
                return NvModStatus::Ok;
            };
            let cancel_id = u64::from_le_bytes(bytes);
            engine.cancel(cancel_id);
            deliver(NvModStatus::Ok.as_i32(), core::ptr::null(), 0);
            return NvModStatus::Ok;
        }
        if method_id != NV_MOD_HTTP_METHOD_SEND {
            deliver(NvModStatus::Unsupported.as_i32(), core::ptr::null(), 0);
            return NvModStatus::Ok;
        }
        let decoded = match HttpRequest::decode_exact(req) {
            Ok(r) => r,
            Err(e) => {
                let status = NvModStatus::from(TransportError::Codec(e));
                deliver(status.as_i32(), core::ptr::null(), 0);
                return NvModStatus::Ok;
            }
        };
        let _ = engine.send_with_id(
            request_id,
            decoded,
            Box::new(move |res| {
                nativeview_abi::wire_dispatch_async_reply(
                    res,
                    Box::new(move |wire_res| match wire_res {
                        Ok(bytes) => {
                            let ptr = if bytes.is_empty() {
                                core::ptr::null()
                            } else {
                                bytes.as_ptr()
                            };
                            deliver(NvModStatus::Ok.as_i32(), ptr, bytes.len());
                        }
                        Err(err) => {
                            let status = NvModStatus::from(err);
                            deliver(status.as_i32(), core::ptr::null(), 0);
                        }
                    }),
                    TransportError::from,
                    |ok, w| NvEncode::encode(&ok, w),
                );
            }),
        );
        NvModStatus::Ok
    }));

    finish_wire_dispatch(dispatch_res, &done_called)
}

/// Owned handle for registering a [`DirectHttpEngine`] into an external `libnv_runtime` instance
/// via `nv_runtime_register_host_ops` + `nv_runtime_register_wire_bridge`.
pub struct HttpRuntimeServiceHandle {
    ops: Box<HttpRuntimeServiceOps>,
}

impl HttpRuntimeServiceHandle {
    /// Creates an unregistered ops table backed by a new [`DirectHttpEngine`] with `config`.
    #[must_use]
    pub fn with_config(config: HttpClientConfig) -> Self {
        Self::with_engine(Arc::new(DirectHttpEngine::with_client(
            HttpClient::with_config(config),
        )))
    }

    /// Creates an unregistered ops table backed by `engine`.
    #[must_use]
    pub fn with_engine(engine: Arc<DirectHttpEngine>) -> Self {
        let ctx_ptr = Arc::into_raw(engine).cast_mut().cast::<c_void>();
        let ops = Box::new(HttpRuntimeServiceOps {
            header: DirectOpsHeader {
                abi_version: NV_DIRECT_ABI_VERSION,
                struct_size: size_of::<HttpRuntimeServiceOps>() as u32,
                interface_id: InterfaceId(NV_MOD_HTTP_SERVICE_ID.0),
                reserved: 0,
                schema_hash: NV_MOD_HTTP_SCHEMA_HASH,
            },
            host_ctx: ctx_ptr,
        });
        Self { ops }
    }

    /// Raw pointer to pass to `nv_runtime_register_host_ops` / `nv_runtime_unregister_host_ops`.
    #[must_use]
    pub fn ops_ptr(&self) -> *const c_void {
        (&raw const *self.ops).cast::<c_void>()
    }

    /// Size in bytes to pass as `ops_size` to `nv_runtime_register_host_ops`.
    #[must_use]
    pub const fn ops_size() -> usize {
        size_of::<HttpRuntimeServiceOps>()
    }

    /// Wire bridge function pointer to pass to `nv_runtime_register_wire_bridge`.
    #[must_use]
    pub const fn wire_bridge() -> NvDirectWireBridgeFn {
        wire_to_direct_http_service
    }
}

impl Drop for HttpRuntimeServiceHandle {
    fn drop(&mut self) {
        let ctx = self.ops.host_ctx;
        self.ops.host_ctx = core::ptr::null_mut();
        // SAFETY: `ctx` came from `Arc::into_raw` in `with_engine`; caller must unregister
        // (waiting for active leases to drain via `nv_runtime_unregister_host_ops`) before drop.
        unsafe { drop_http_engine_ctx(ctx) };
    }
}

struct RegisteredHttpService {
    ops: OwnedHostOps<HttpRuntimeServiceOps>,
    allow_local_dev: bool,
    ref_count: usize,
}

static HTTP_SERVICE_SLOT: Mutex<Option<RegisteredHttpService>> = Mutex::new(None);

/// Registers (or increments the reference count of) a process-wide [`DirectHttpEngine`] (`0x0023`)
/// in [`DirectHostRegistry::global`] and [`DirectWireBridgeRegistry::global`].
///
/// Re-registering with a mismatched `allow_local_dev` policy while active is rejected with
/// [`NvModStatus::InvalidArg`] so strict HTTPS/SSRF policy cannot be silently weakened or changed
/// across concurrent sessions.
pub fn register_http_direct_service(allow_local_dev: bool) -> NvModStatus {
    let mut slot = HTTP_SERVICE_SLOT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = slot.as_mut() {
        if existing.allow_local_dev != allow_local_dev {
            return NvModStatus::InvalidArg;
        }
        existing.ref_count = existing.ref_count.saturating_add(1);
        return NvModStatus::Ok;
    }

    let cfg = HttpClientConfig {
        scheme_policy: if allow_local_dev {
            crate::SchemePolicy::HttpAndHttps
        } else {
            crate::SchemePolicy::HttpsOnly
        },
        ssrf_policy: if allow_local_dev {
            crate::SsrfPolicy::AllowLoopback
        } else {
            crate::SsrfPolicy::BlockNonGlobal
        },
        ..HttpClientConfig::default()
    };
    let engine = Arc::new(DirectHttpEngine::with_client(HttpClient::with_config(cfg)));
    let ctx_ptr = Arc::into_raw(engine).cast_mut().cast::<c_void>();
    let iface = InterfaceId(NV_MOD_HTTP_SERVICE_ID.0);
    let raw_ops = HttpRuntimeServiceOps {
        header: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<HttpRuntimeServiceOps>() as u32,
            interface_id: iface,
            reserved: 0,
            schema_hash: NV_MOD_HTTP_SCHEMA_HASH,
        },
        host_ctx: ctx_ptr,
    };
    // SAFETY: `HttpRuntimeServiceOps` starts with `DirectOpsHeader` at offset 0 and `host_ctx` at
    // offset 24; `drop_http_engine_ctx` releases `ctx_ptr` once when all keep-alive leases drop.
    let owned = unsafe {
        OwnedHostOps::new(
            raw_ops,
            iface,
            NV_MOD_HTTP_SCHEMA_HASH,
            ctx_ptr,
            drop_http_engine_ctx,
        )
    };

    let reg_status = DirectHostRegistry::global().register_owned(&owned);
    if reg_status != NvModStatus::Ok {
        return reg_status;
    }
    let bridge_status = DirectWireBridgeRegistry::global().register_wire_bridge(
        iface,
        NV_MOD_HTTP_SCHEMA_HASH,
        wire_to_direct_http_service,
    );
    if bridge_status != NvModStatus::Ok {
        let _ = DirectHostRegistry::global().unregister(
            iface,
            NV_MOD_HTTP_SCHEMA_HASH,
            owned.as_ptr().cast::<c_void>(),
        );
        return bridge_status;
    }
    *slot = Some(RegisteredHttpService {
        ops: owned,
        allow_local_dev,
        ref_count: 1,
    });
    NvModStatus::Ok
}

/// Decrements the reference count and unregisters the process-wide [`DirectHttpEngine`] when the
/// final holder releases it (dropping the worker pool on a detached thread so UI teardown never
/// blocks on worker `join()`).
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
        let iface = InterfaceId(NV_MOD_HTTP_SERVICE_ID.0);
        let _ = DirectHostRegistry::global().unregister(
            iface,
            NV_MOD_HTTP_SCHEMA_HASH,
            entry.ops.as_ptr().cast::<c_void>(),
        );
        let _ = std::thread::Builder::new()
            .name("nv-http-teardown".into())
            .spawn(move || drop(entry));
    }
    NvModStatus::Ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panic_before_on_done_returns_internal_error() {
        let done_called = AtomicBool::new(false);
        let panicked = std::panic::catch_unwind(|| -> NvModStatus {
            panic!("simulated bridge panic before on_done");
        });
        assert_eq!(
            finish_wire_dispatch(panicked, &done_called),
            NvModStatus::InternalError.as_i32()
        );
    }

    #[test]
    fn panic_after_on_done_returns_ok_without_double_completing() {
        let done_called = AtomicBool::new(true);
        let panicked = std::panic::catch_unwind(|| -> NvModStatus {
            panic!("simulated panic after on_done already fired");
        });
        assert_eq!(
            finish_wire_dispatch(panicked, &done_called),
            NvModStatus::Ok.as_i32()
        );
    }
}
