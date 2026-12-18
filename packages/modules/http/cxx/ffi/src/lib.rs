//! Direct-FFI `cdylib` exposing `nv_mod_http_*` (native + `wasm32`) and runtime-router
//! registration hooks for `packages/modules/http`.

#[cfg(not(target_arch = "wasm32"))]
mod native_impl {
    use core::ffi::c_void;

    use nativeview_abi::{InterfaceId, NvDirectWireBridgeFn, NvModStatus};
    use nativeview_http::{
        DirectHttpEngine, HttpClient, HttpClientConfig, HttpHybrid, HttpRequest, HttpResponse,
        HttpRuntimeServiceHandle, SchemePolicy, SsrfPolicy, NV_MOD_HTTP_SCHEMA_HASH,
        NV_MOD_HTTP_SERVICE_ID,
    };

    /// Direct-FFI HTTP service exported via `export_http_direct!`.
    ///
    /// Defaults to strict `SsrfPolicy::BlockNonGlobal` + `SchemePolicy::HttpsOnly`; when
    /// `NV_HTTP_ALLOW_LOOPBACK=1` is set in test environments, enables loopback `http://` access.
    pub struct NativeHttpService(DirectHttpEngine);

    impl Default for NativeHttpService {
        fn default() -> Self {
            let allow_loopback = matches!(
                std::env::var("NV_HTTP_ALLOW_LOOPBACK").as_deref(),
                Ok("1" | "true" | "TRUE")
            );
            let cfg = HttpClientConfig {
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
            };
            Self(DirectHttpEngine::with_client(HttpClient::with_config(cfg)))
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

    nativeview_http::export_http_direct!(NativeHttpService);

    type RegisterHostOpsFn = unsafe extern "C" fn(InterfaceId, u64, *const c_void, usize) -> i32;
    type UnregisterHostOpsFn = unsafe extern "C" fn(InterfaceId, u64, *const c_void) -> u32;
    type RegisterWireBridgeFn =
        unsafe extern "C" fn(InterfaceId, u64, NvDirectWireBridgeFn) -> i32;

    /// Creates a Rust [`DirectHttpEngine`] and registers it into an external `libnv_runtime`
    /// instance via its exported `nv_runtime_register_host_ops` and
    /// `nv_runtime_register_wire_bridge` symbols.
    ///
    /// # Safety
    /// `reg_ops` and `reg_bridge` must be valid function pointers from `libnv_runtime`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn nv_http_runtime_service_register(
        reg_ops: RegisterHostOpsFn,
        reg_bridge: RegisterWireBridgeFn,
        allow_loopback: u8,
    ) -> *mut c_void {
        let allow = allow_loopback != 0;
        let cfg = HttpClientConfig {
            scheme_policy: if allow {
                SchemePolicy::HttpAndHttps
            } else {
                SchemePolicy::HttpsOnly
            },
            ssrf_policy: if allow {
                SsrfPolicy::AllowLoopback
            } else {
                SsrfPolicy::BlockNonGlobal
            },
            ..HttpClientConfig::default()
        };
        let handle = Box::new(HttpRuntimeServiceHandle::with_config(cfg));
        let iface = InterfaceId(NV_MOD_HTTP_SERVICE_ID.0);
        // SAFETY: `handle` remains pinned until `nv_http_runtime_service_unregister` drains leases.
        let reg_rc = unsafe {
            reg_ops(
                iface,
                NV_MOD_HTTP_SCHEMA_HASH,
                handle.ops_ptr(),
                HttpRuntimeServiceHandle::ops_size(),
            )
        };
        if reg_rc != NvModStatus::Ok.as_i32() {
            return core::ptr::null_mut();
        }
        // SAFETY: `wire_bridge()` is a static function pointer valid for this library's lifetime.
        let bridge_rc = unsafe {
            reg_bridge(
                iface,
                NV_MOD_HTTP_SCHEMA_HASH,
                HttpRuntimeServiceHandle::wire_bridge(),
            )
        };
        if bridge_rc != NvModStatus::Ok.as_i32() {
            return core::ptr::null_mut();
        }
        Box::into_raw(handle).cast::<c_void>()
    }

    /// Unregisters a handle previously created by [`nv_http_runtime_service_register`] from
    /// `libnv_runtime` and drops the Rust HTTP engine.
    ///
    /// # Safety
    /// `unreg_ops` must be `libnv_runtime`'s `nv_runtime_unregister_host_ops`, and `handle` must
    /// come from [`nv_http_runtime_service_register`].
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn nv_http_runtime_service_unregister(
        unreg_ops: UnregisterHostOpsFn,
        handle: *mut c_void,
    ) {
        if handle.is_null() {
            return;
        }
        // SAFETY: `handle` came from `Box::into_raw` in `nv_http_runtime_service_register`.
        let boxed = unsafe { Box::from_raw(handle.cast::<HttpRuntimeServiceHandle>()) };
        let iface = InterfaceId(NV_MOD_HTTP_SERVICE_ID.0);
        // SAFETY: Drains all active leases in `libnv_runtime` before `boxed` drops.
        let _ = unsafe { unreg_ops(iface, NV_MOD_HTTP_SCHEMA_HASH, boxed.ops_ptr()) };
        drop(boxed);
    }

    /// JNI entry point registering a Rust [`DirectHttpEngine`] into `libnv_runtime`.
    ///
    /// # Safety
    /// `reg_ops_ptr` and `reg_bridge_ptr` must be valid function pointers from `NativeRuntime`.
    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn Java_io_github_nativeview_http_HttpRuntimeBridge_nativeRegister(
        _env: *mut c_void,
        _cls: *mut c_void,
        reg_ops_ptr: i64,
        reg_bridge_ptr: i64,
        allow_loopback: u8,
    ) -> i64 {
        if reg_ops_ptr == 0 || reg_bridge_ptr == 0 {
            return 0;
        }
        // SAFETY: Caller passes validated function pointers from `NativeRuntime`.
        let reg_ops: RegisterHostOpsFn = unsafe { core::mem::transmute(reg_ops_ptr as usize) };
        // SAFETY: Caller passes validated function pointers from `NativeRuntime`.
        let reg_bridge: RegisterWireBridgeFn =
            unsafe { core::mem::transmute(reg_bridge_ptr as usize) };
        // SAFETY: Delegates to `nv_http_runtime_service_register`.
        let handle = unsafe { nv_http_runtime_service_register(reg_ops, reg_bridge, allow_loopback) };
        handle as usize as i64
    }

    /// JNI entry point unregistering a handle returned by
    /// [`Java_io_github_nativeview_http_HttpRuntimeBridge_nativeRegister`].
    ///
    /// # Safety
    /// `unreg_ops_ptr` and `handle` must be valid pointers from `NativeRuntime` and `nativeRegister`.
    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn Java_io_github_nativeview_http_HttpRuntimeBridge_nativeUnregister(
        _env: *mut c_void,
        _cls: *mut c_void,
        unreg_ops_ptr: i64,
        handle: i64,
    ) {
        if unreg_ops_ptr == 0 || handle == 0 {
            return;
        }
        // SAFETY: Caller passes validated function pointer from `NativeRuntime.unregisterHostOpsPtr()`.
        let unreg_ops: UnregisterHostOpsFn =
            unsafe { core::mem::transmute(unreg_ops_ptr as usize) };
        // SAFETY: `handle` came from `nativeRegister` and is unregistered once.
        unsafe { nv_http_runtime_service_unregister(unreg_ops, handle as usize as *mut c_void) };
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm_impl {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use nativeview_abi::codec::{ByteWriter, NvDecode, NvEncode};
    use nativeview_abi::NvModStatus;
    use nativeview_http::{
        parse_url, validate_header_name, validate_header_value, HttpHybrid, HttpRequest,
        HttpResponse, MAX_URL_BYTES,
    };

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

    nativeview_http::export_http_direct!(WasmFetchHttpService);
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
