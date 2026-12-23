//! Loadable per-module `cdylib` and `wasm32` Direct-FFI exports for `nativeview-http`.

#[cfg(not(target_arch = "wasm32"))]
mod native_exports {
    use core::sync::atomic::{AtomicU8, Ordering};

    use nativeview_abi::{NvModStatus, RustServiceHandle};

    use crate::client::HttpClient;
    use crate::direct::DirectHttpEngine;
    use crate::runtime_service::{http_runtime_service_with_config, http_service_config};
    use crate::spec::{
        AuthChallengeDecision, DownloadRequest, HttpCapabilities, HttpCookie, HttpHybrid,
        HttpRequest, HttpResponse, HttpSessionConfig, ResumeTransferRequest, TransferInfo,
        UploadRequest,
    };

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
        fn capabilities(&mut self) -> Result<HttpCapabilities, NvModStatus> {
            self.0.capabilities()
        }
        fn create_session(&mut self, config: HttpSessionConfig) -> Result<u64, NvModStatus> {
            self.0.create_session(config)
        }
        fn close_session(&mut self, session_id: u64) -> Result<(), NvModStatus> {
            self.0.close_session(session_id)
        }
        fn send_with_session(
            &mut self,
            request_id: u64,
            session_id: u64,
            req: HttpRequest,
            on_done: impl FnOnce(Result<HttpResponse, NvModStatus>) + Send + 'static,
        ) {
            self.0.send_with_session(request_id, session_id, req, on_done);
        }
        fn send_with_session_cancel(&mut self, request_id: u64) {
            self.0.send_with_session_cancel(request_id);
        }
        fn open_stream(
            &mut self,
            session_id: u64,
            req: HttpRequest,
            initial_read_credits: u32,
        ) -> Result<u64, NvModStatus> {
            self.0.open_stream(session_id, req, initial_read_credits)
        }
        fn grant_read_credits(
            &mut self,
            stream_id: u64,
            additional_bytes: u32,
        ) -> Result<(), NvModStatus> {
            self.0.grant_read_credits(stream_id, additional_bytes)
        }
        fn write_stream_chunk(
            &mut self,
            request_id: u64,
            stream_id: u64,
            data: &[u8],
            eof: bool,
            on_done: impl FnOnce(Result<(), NvModStatus>) + Send + 'static,
        ) {
            self.0
                .write_stream_chunk(request_id, stream_id, data, eof, on_done);
        }
        fn cancel_stream(&mut self, stream_id: u64) -> Result<(), NvModStatus> {
            self.0.cancel_stream(stream_id)
        }
        fn send_beacon(&mut self, session_id: u64, req: HttpRequest) -> Result<bool, NvModStatus> {
            self.0.send_beacon(session_id, req)
        }
        fn start_download(
            &mut self,
            session_id: u64,
            req: DownloadRequest,
        ) -> Result<String, NvModStatus> {
            self.0.start_download(session_id, req)
        }
        fn start_upload(
            &mut self,
            session_id: u64,
            req: UploadRequest,
        ) -> Result<String, NvModStatus> {
            self.0.start_upload(session_id, req)
        }
        fn pause_transfer(
            &mut self,
            request_id: u64,
            transfer_id: &str,
            on_done: impl FnOnce(Result<Option<Vec<u8>>, NvModStatus>) + Send + 'static,
        ) {
            self.0.pause_transfer(request_id, transfer_id, on_done);
        }
        fn resume_transfer(
            &mut self,
            session_id: u64,
            req: ResumeTransferRequest,
        ) -> Result<String, NvModStatus> {
            self.0.resume_transfer(session_id, req)
        }
        fn cancel_transfer(&mut self, transfer_id: &str) -> Result<(), NvModStatus> {
            self.0.cancel_transfer(transfer_id)
        }
        fn list_transfers(&mut self, session_id: u64) -> Result<Vec<TransferInfo>, NvModStatus> {
            self.0.list_transfers(session_id)
        }
        fn ack_background_session(
            &mut self,
            background_session_id: &str,
        ) -> Result<(), NvModStatus> {
            self.0.ack_background_session(background_session_id)
        }
        fn clear_cache(&mut self, session_id: u64) -> Result<(), NvModStatus> {
            self.0.clear_cache(session_id)
        }
        fn get_cookies(
            &mut self,
            session_id: u64,
            url: &str,
        ) -> Result<Vec<HttpCookie>, NvModStatus> {
            self.0.get_cookies(session_id, url)
        }
        fn set_cookie(
            &mut self,
            session_id: u64,
            url: &str,
            cookie: HttpCookie,
        ) -> Result<(), NvModStatus> {
            self.0.set_cookie(session_id, url, cookie)
        }
        fn clear_cookies(&mut self, session_id: u64) -> Result<(), NvModStatus> {
            self.0.clear_cookies(session_id)
        }
        fn respond_auth_challenge(
            &mut self,
            challenge_id: u64,
            decision: AuthChallengeDecision,
        ) -> Result<(), NvModStatus> {
            self.0.respond_auth_challenge(challenge_id, decision)
        }
    }

    export_http_direct!(NativeHttpService);
}

#[cfg(target_arch = "wasm32")]
mod wasm_exports {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use nativeview_abi::NvModStatus;
    use nativeview_abi::codec::{ByteWriter, NvDecode, NvEncode};

    use crate::policy::MAX_URL_BYTES;
    use crate::spec::{
        AuthChallengeDecision, DownloadRequest, HttpCapabilities, HttpCookie, HttpHybrid,
        HttpRequest, HttpResponse, HttpSessionConfig, ResumeTransferRequest, TransferInfo,
        UploadRequest,
    };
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

        fn capabilities(&mut self) -> Result<HttpCapabilities, NvModStatus> {
            Ok(HttpCapabilities {
                http2: true,
                http3: true,
                streaming_response: false,
                streaming_request: false,
                multipart_file_stream: false,
                background_download: false,
                background_upload: false,
                pause_resume: false,
                cert_pinning: false,
                mtls_os_keystore: false,
                system_proxy: true,
                auth_challenges: false,
                http_cache: true,
                cookie_jar: true,
                webview_cookie_sync: false,
                transaction_metrics: false,
                keepalive_beacon: true,
                hardened_ssrf: false,
            })
        }

        fn create_session(&mut self, _config: HttpSessionConfig) -> Result<u64, NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn close_session(&mut self, _session_id: u64) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn send_with_session(
            &mut self,
            request_id: u64,
            _session_id: u64,
            req: HttpRequest,
            on_done: impl FnOnce(Result<HttpResponse, NvModStatus>) + Send + 'static,
        ) {
            self.send(request_id, req, on_done);
        }
        fn send_with_session_cancel(&mut self, request_id: u64) {
            self.send_cancel(request_id);
        }
        fn open_stream(
            &mut self,
            _session_id: u64,
            _req: HttpRequest,
            _initial_read_credits: u32,
        ) -> Result<u64, NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn grant_read_credits(
            &mut self,
            _stream_id: u64,
            _additional_bytes: u32,
        ) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn write_stream_chunk(
            &mut self,
            _request_id: u64,
            _stream_id: u64,
            _data: &[u8],
            _eof: bool,
            on_done: impl FnOnce(Result<(), NvModStatus>) + Send + 'static,
        ) {
            on_done(Err(NvModStatus::Unsupported));
        }
        fn cancel_stream(&mut self, _stream_id: u64) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn send_beacon(
            &mut self,
            _session_id: u64,
            _req: HttpRequest,
        ) -> Result<bool, NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn start_download(
            &mut self,
            _session_id: u64,
            _req: DownloadRequest,
        ) -> Result<String, NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn start_upload(
            &mut self,
            _session_id: u64,
            _req: UploadRequest,
        ) -> Result<String, NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn pause_transfer(
            &mut self,
            _request_id: u64,
            _transfer_id: &str,
            on_done: impl FnOnce(Result<Option<Vec<u8>>, NvModStatus>) + Send + 'static,
        ) {
            on_done(Err(NvModStatus::Unsupported));
        }
        fn resume_transfer(
            &mut self,
            _session_id: u64,
            _req: ResumeTransferRequest,
        ) -> Result<String, NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn cancel_transfer(&mut self, _transfer_id: &str) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn list_transfers(&mut self, _session_id: u64) -> Result<Vec<TransferInfo>, NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn ack_background_session(
            &mut self,
            _background_session_id: &str,
        ) -> Result<(), NvModStatus> {
            Ok(())
        }
        fn clear_cache(&mut self, _session_id: u64) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn get_cookies(
            &mut self,
            _session_id: u64,
            _url: &str,
        ) -> Result<Vec<HttpCookie>, NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn set_cookie(
            &mut self,
            _session_id: u64,
            _url: &str,
            _cookie: HttpCookie,
        ) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn clear_cookies(&mut self, _session_id: u64) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn respond_auth_challenge(
            &mut self,
            _challenge_id: u64,
            _decision: AuthChallengeDecision,
        ) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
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
