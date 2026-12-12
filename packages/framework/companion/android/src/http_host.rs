//! Process-scoped registration of the SSRF-hardened Rust [`DirectHttpEngine`] (`0x0023`) into
//! [`DirectHostRegistry`] and [`DirectWireBridgeRegistry`] for Android Companion sessions.

use core::ffi::c_void;
use core::mem::size_of;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    DirectHostRegistry, DirectOpsHeader, DirectWireBridgeRegistry, InterfaceId, NvAsyncBytesDone,
    NvModStatus, OwnedHostOps, SurfaceToken, NV_DIRECT_ABI_VERSION,
};
use nativeview_http::{
    dispatch_http_wire_async, DirectHttpEngine, HttpClient, HttpClientConfig,
    NV_MOD_HTTP_SCHEMA_HASH, NV_MOD_HTTP_SERVICE_ID,
};

/// Minimal C-ABI host ops table starting with [`DirectOpsHeader`] at offset 0 and `host_ctx`
/// (an `Arc<DirectHttpEngine>` raw pointer kept alive by [`OwnedHostOps`]) at offset 24.
#[repr(C)]
struct CompanionHttpOps {
    header: DirectOpsHeader,
    host_ctx: *mut c_void,
}

// SAFETY: `CompanionHttpOps` holds an immutable `DirectOpsHeader` and an `Arc<DirectHttpEngine>`
// pointer (`DirectHttpEngine: Send + Sync`).
unsafe impl Send for CompanionHttpOps {}
// SAFETY: Shared references never mutate `CompanionHttpOps`.
unsafe impl Sync for CompanionHttpOps {}

struct RegisteredHttpHost {
    ops: OwnedHostOps<CompanionHttpOps>,
    ref_count: usize,
}

static HTTP_HOST_SLOT: Mutex<Option<RegisteredHttpHost>> = Mutex::new(None);

unsafe fn drop_http_engine_ctx(ctx: *mut c_void) {
    if !ctx.is_null() {
        // SAFETY: `ctx` came from `Arc::into_raw(engine)` in `register_http_host`.
        unsafe { drop(Arc::from_raw(ctx.cast::<DirectHttpEngine>())) };
    }
}

/// Raw wire-to-direct bridge invoking [`dispatch_http_wire_async`] on the [`DirectHttpEngine`]
/// pinned inside `ops` (`CompanionHttpOps`).
///
/// # Safety
/// Satisfies the [`nativeview_abi::NvDirectWireBridgeFn`] C-ABI contract.
unsafe extern "C" fn wire_to_direct_companion_http(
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
    // SAFETY: Caller holds a `HostOpsKeepAlive` lease over a registered `CompanionHttpOps`.
    let table = unsafe { &*ops.cast::<CompanionHttpOps>() };
    if table.header.abi_version != NV_DIRECT_ABI_VERSION
        || table.header.interface_id != InterfaceId(NV_MOD_HTTP_SERVICE_ID.0)
        || table.header.schema_hash != NV_MOD_HTTP_SCHEMA_HASH
        || (table.header.struct_size as usize) < size_of::<CompanionHttpOps>()
        || table.host_ctx.is_null()
    {
        return NvModStatus::SchemaMismatch.as_i32();
    }
    // SAFETY: `sink_bytes` validates null/zero-len and pointer alignment for `req_ptr..req_len`.
    let Some(req) = (unsafe { nativeview_abi::sink_bytes(req_ptr, req_len) }) else {
        return NvModStatus::InvalidArg.as_i32();
    };
    // SAFETY: `host_ctx` is a live `Arc::into_raw` pointer pinned by `OwnedHostOps` for the call.
    let engine = unsafe { &*table.host_ctx.cast::<DirectHttpEngine>() };

    let ctx_addr = done_ctx as usize;
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _ = dispatch_http_wire_async(
            engine,
            method_id,
            req,
            Box::new(move |res| {
                let ctx = ctx_addr as *mut c_void;
                match res {
                    Ok(bytes) => {
                        let ptr = if bytes.is_empty() {
                            core::ptr::null()
                        } else {
                            bytes.as_ptr()
                        };
                        // SAFETY: `on_done` + `ctx` follow the `NvAsyncBytesDone` contract.
                        unsafe {
                            on_done(ctx, request_id, NvModStatus::Ok.as_i32(), ptr, bytes.len());
                        }
                    }
                    Err(err) => {
                        let status = NvModStatus::from(err);
                        // SAFETY: `on_done` + `ctx` follow the `NvAsyncBytesDone` contract.
                        unsafe { on_done(ctx, request_id, status.as_i32(), core::ptr::null(), 0) };
                    }
                }
            }),
        );
    }));
    NvModStatus::Ok.as_i32()
}

/// Registers (or increments the reference count of) the process-wide SSRF-hardened
/// [`DirectHttpEngine`] (`interface_id = 0x0023`) in [`DirectHostRegistry`] and
/// [`DirectWireBridgeRegistry`].
pub fn register_http_host(allow_local_dev: bool) -> NvModStatus {
    let mut slot = HTTP_HOST_SLOT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = slot.as_mut() {
        existing.ref_count = existing.ref_count.saturating_add(1);
        return NvModStatus::Ok;
    }

    let cfg = HttpClientConfig {
        scheme_policy: if allow_local_dev {
            nativeview_http::SchemePolicy::HttpAndHttps
        } else {
            nativeview_http::SchemePolicy::HttpsOnly
        },
        ssrf_policy: if allow_local_dev {
            nativeview_http::SsrfPolicy::AllowLoopback
        } else {
            nativeview_http::SsrfPolicy::BlockNonGlobal
        },
        ..HttpClientConfig::default()
    };
    let engine = Arc::new(DirectHttpEngine::with_client(HttpClient::with_config(cfg)));
    let ctx_ptr = Arc::into_raw(engine).cast_mut().cast::<c_void>();
    let iface = InterfaceId(NV_MOD_HTTP_SERVICE_ID.0);
    let raw_ops = CompanionHttpOps {
        header: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<CompanionHttpOps>() as u32,
            interface_id: iface,
            reserved: 0,
            schema_hash: NV_MOD_HTTP_SCHEMA_HASH,
        },
        host_ctx: ctx_ptr,
    };
    // SAFETY: `CompanionHttpOps` starts with `DirectOpsHeader` at offset 0 and `host_ctx` at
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
        wire_to_direct_companion_http,
    );
    if bridge_status != NvModStatus::Ok {
        let _ = DirectHostRegistry::global().unregister_and_wait(
            iface,
            NV_MOD_HTTP_SCHEMA_HASH,
            owned.as_ptr().cast::<c_void>(),
        );
        return bridge_status;
    }
    *slot = Some(RegisteredHttpHost {
        ops: owned,
        ref_count: 1,
    });
    NvModStatus::Ok
}

/// Decrements the reference count and unregisters [`DirectHttpEngine`] when the final holder
/// releases it.
pub fn unregister_http_host() -> NvModStatus {
    let removed = {
        let mut slot = HTTP_HOST_SLOT.lock().unwrap_or_else(|e| e.into_inner());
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
        let _ = DirectHostRegistry::global().unregister_and_wait(
            iface,
            NV_MOD_HTTP_SCHEMA_HASH,
            entry.ops.as_ptr().cast::<c_void>(),
        );
        drop(entry);
    }
    NvModStatus::Ok
}
