//! Loadable per-module `cdylib` and `wasm32` Direct-FFI exports for `nativeview-http`.
//!
//! Built via `cargo xtask module build http` (sets `NV_BUILD_RUST_MODULE=1` + `--features cdylib`).
//! On native targets, links dynamically against the shared `libnv_runtime` and auto-registers the
//! HTTP service on `libnv_runtime`'s router at library load time via
//! [`nativeview_abi::export_rust_module_runtime!`].

#[cfg(not(target_arch = "wasm32"))]
mod native_exports {
    use core::sync::atomic::{AtomicU8, Ordering};

    use nativeview_abi::{NvModStatus, RustServiceHandle};

    use crate::client::HttpClient;
    use crate::direct::DirectHttpEngine;
    use crate::runtime_service::{http_runtime_service_with_config, http_service_config};
    use crate::spec::{HttpHybrid, HttpRequest, HttpResponse};

    // 0 = read `NV_HTTP_ALLOW_LOOPBACK`, 1 = forced false, 2 = forced true.
    static LOOPBACK_OVERRIDE: AtomicU8 = AtomicU8::new(0);

    fn resolved_allow_loopback() -> bool {
        match LOOPBACK_OVERRIDE.load(Ordering::Acquire) {
            1 => false,
            2 => true,
            _ => matches!(
                std::env::var("NV_HTTP_ALLOW_LOOPBACK").as_deref(),
                Ok("1" | "true" | "TRUE")
            ),
        }
    }

    fn build_runtime_handle() -> RustServiceHandle {
        http_runtime_service_with_config(http_service_config(resolved_allow_loopback()))
    }

    nativeview_abi::export_rust_module_runtime!(
        register = nv_mod_http_register_runtime,
        unregister = nv_mod_http_unregister_runtime,
        reregister = nv_mod_http_reregister_runtime,
        factory = build_runtime_handle,
    );

    /// Overrides the loopback/HTTP policy for the runtime-registered `DirectHttpEngine` and
    /// immediately re-registers a fresh engine on `libnv_runtime`.
    #[unsafe(no_mangle)]
    pub extern "C" fn nv_mod_http_set_allow_loopback(allow: u8) -> i32 {
        LOOPBACK_OVERRIDE.store(if allow != 0 { 2 } else { 1 }, Ordering::Release);
        nv_mod_http_reregister_runtime()
    }

    /// Direct-FFI HTTP service exported via `export_http_direct!`.
    pub struct NativeHttpService(DirectHttpEngine);

    impl Default for NativeHttpService {
        fn default() -> Self {
            Self(DirectHttpEngine::with_client(HttpClient::with_config(
                http_service_config(resolved_allow_loopback()),
            )))
        }
    }

    impl HttpHybrid for NativeHttpService {
        fn send(
            &mut self,
            request_id: u64,
            req: HttpRequest,
            on_done: impl FnOnce(Result<HttpResponse, NvModStatus>) + Send + 'static,
        ) {
            self.0.send(request_id, req, on_done);
        }

        fn send_cancel(&mut self, request_id: u64) {
            self.0.send_cancel(request_id);
        }
    }

    export_http_direct!(NativeHttpService);
}

#[cfg(target_arch = "wasm32")]
mod wasm_exports {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use nativeview_abi::codec::{ByteWriter, NvDecode, NvEncode};
    use nativeview_abi::NvModStatus;

    use crate::policy::MAX_URL_BYTES;
    use crate::spec::{HttpHybrid, HttpRequest, HttpResponse};
    use crate::url::{parse_url, validate_header_name, validate_header_value};

    type DoneCb = Box<dyn FnOnce(Result<HttpResponse, NvModStatus>) + Send + 'static>;

    thread_local! {
        static INFLIGHT: RefCell<HashMap<u64, DoneCb>> = RefCell::new(HashMap::new());
    }

    #[link(wasm_import_module = "nv_http_fetch")]
    unsafe extern "C" {
        fn start_fetch(request_id: u64, req_ptr: *const u8, req_len: usize) -> i32;
        fn cancel_fetch(request_id: u64);
    }

    /// WASM32 `HttpHybrid` validating requests with `nativeview-http` rules and delegating
    /// transport to the host `nv_http_fetch` (`globalThis.fetch`) import.
    #[derive(Default)]
    pub struct WasmFetchHttpService;

    impl HttpHybrid for WasmFetchHttpService {
        fn send(
            &mut self,
            request_id: u64,
            req: HttpRequest,
            on_done: impl FnOnce(Result<HttpResponse, NvModStatus>) + Send + 'static,
        ) {
            if parse_url(&req.url, MAX_URL_BYTES as usize).is_err() {
                on_done(Err(NvModStatus::InvalidArg));
                return;
            }
            for h in &req.headers {
                if validate_header_name(&h.name).is_err() || validate_header_value(&h.value).is_err()
                {
                    on_done(Err(NvModStatus::InvalidArg));
                    return;
                }
            }
            let mut wire = ByteWriter::new();
            if req.encode(&mut wire).is_err() {
                on_done(Err(NvModStatus::Codec));
                return;
            }
            INFLIGHT.with(|slot| {
                slot.borrow_mut().insert(request_id, Box::new(on_done));
            });
            let wire_bytes = wire.as_slice();
            let ptr = if wire_bytes.is_empty() {
                core::ptr::null()
            } else {
                wire_bytes.as_ptr()
            };
            // SAFETY: Imported JS `nv_http_fetch.start_fetch` synchronously reads `ptr..wire_bytes.len()`.
            let rc = unsafe { start_fetch(request_id, ptr, wire_bytes.len()) };
            if rc != NvModStatus::Ok.as_i32() {
                let cb = INFLIGHT.with(|slot| slot.borrow_mut().remove(&request_id));
                if let Some(done) = cb {
                    done(Err(NvModStatus::from_i32(rc)));
                }
            }
        }

        fn send_cancel(&mut self, request_id: u64) {
            let cb = INFLIGHT.with(|slot| slot.borrow_mut().remove(&request_id));
            // SAFETY: Imported JS `nv_http_fetch.cancel_fetch` aborts any in-flight `AbortController`.
            unsafe { cancel_fetch(request_id) };
            if let Some(done) = cb {
                done(Err(NvModStatus::Cancelled));
            }
        }
    }

    export_http_direct!(WasmFetchHttpService);
    nativeview_abi::export_wasm_direct_alloc!();

    /// Completes an in-flight WASM `nv_http_fetch` request with either `status == 0` and an
    /// encoded `HttpResponse` wire payload, or a negative `NvModStatus` error code.
    ///
    /// # Safety
    /// When `resp_len > 0`, `resp_ptr` must point to valid linear-memory bytes.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn nv_http_wasm_complete(
        request_id: u64,
        status: i32,
        resp_ptr: *const u8,
        resp_len: usize,
    ) {
        let Some(done) = INFLIGHT.with(|slot| slot.borrow_mut().remove(&request_id)) else {
            return;
        };
        if status < 0 {
            done(Err(NvModStatus::from_i32(status)));
            return;
        }
        let bytes = if resp_len == 0 || resp_ptr.is_null() {
            &[]
        } else {
            // SAFETY: Caller allocated `resp_ptr..resp_len` inside WASM linear memory.
            unsafe { core::slice::from_raw_parts(resp_ptr, resp_len) }
        };
        match HttpResponse::decode_exact(bytes) {
            Ok(resp) => done(Ok(resp)),
            Err(_) => done(Err(NvModStatus::Codec)),
        }
    }
}
