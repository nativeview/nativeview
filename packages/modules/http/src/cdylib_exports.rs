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
            self.0
                .send_with_session(request_id, session_id, req, on_done);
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
    use nativeview_abi::codec::{ByteReader, ByteWriter, NvDecode, NvEncode};

    use crate::policy::{MAX_BEACON_BYTES, MAX_URL_BYTES};
    use crate::spec::{
        AuthChallengeDecision, DownloadRequest, HttpBodySource, HttpCapabilities, HttpCookie,
        HttpEngine, HttpHeader, HttpHybrid, HttpRequest, HttpResponse, HttpResponseHead,
        HttpSessionConfig, HttpSsrfPolicy, HttpTransactionMetrics, ResumeTransferRequest,
        TransferInfo, TransferProgress, TransferStateEvent, UploadRequest, push_http_response_head,
        push_http_stream_chunk, push_http_stream_closed, push_http_transfer_progress,
        push_http_transfer_state,
    };
    use crate::url::{parse_url, validate_header_name, validate_header_value};

    type SendDoneCb = Box<dyn FnOnce(Result<HttpResponse, NvModStatus>) + Send + 'static>;
    type UnitDoneCb = Box<dyn FnOnce(Result<(), NvModStatus>) + Send + 'static>;
    type PauseDoneCb = Box<dyn FnOnce(Result<Option<Vec<u8>>, NvModStatus>) + Send + 'static>;

    thread_local! {
        static INFLIGHT: RefCell<HashMap<u64, SendDoneCb>> = RefCell::new(HashMap::new());
        static INFLIGHT_WRITE: RefCell<HashMap<u64, UnitDoneCb>> = RefCell::new(HashMap::new());
        static INFLIGHT_PAUSE: RefCell<HashMap<u64, PauseDoneCb>> = RefCell::new(HashMap::new());
        static SESSIONS: RefCell<HashMap<u64, HttpSessionConfig>> = RefCell::new(HashMap::new());
        static NEXT_ID: RefCell<u64> = const { RefCell::new(1) };
        static LAST_TRANSFERS: RefCell<Option<Result<Vec<TransferInfo>, NvModStatus>>> =
            const { RefCell::new(None) };
    }

    #[link(wasm_import_module = "nv_http_fetch")]
    unsafe extern "C" {
        fn start_fetch(request_id: u64, req_ptr: *const u8, req_len: usize) -> i32;
        fn cancel_fetch(request_id: u64);
        fn open_stream(
            stream_id: u64,
            session_id: u64,
            req_ptr: *const u8,
            req_len: usize,
            credits: u32,
        ) -> i32;
        fn grant_read_credits(stream_id: u64, additional_bytes: u32) -> i32;
        fn write_stream_chunk(
            request_id: u64,
            stream_id: u64,
            data_ptr: *const u8,
            data_len: usize,
            eof: u32,
        ) -> i32;
        fn cancel_stream(stream_id: u64) -> i32;
        fn send_beacon(req_ptr: *const u8, req_len: usize) -> i32;
        fn start_download(session_id: u64, req_ptr: *const u8, req_len: usize) -> i32;
        fn start_upload(session_id: u64, req_ptr: *const u8, req_len: usize) -> i32;
        fn pause_transfer(request_id: u64, id_ptr: *const u8, id_len: usize) -> i32;
        fn resume_transfer(session_id: u64, req_ptr: *const u8, req_len: usize) -> i32;
        fn cancel_transfer(id_ptr: *const u8, id_len: usize) -> i32;
        fn list_transfers(session_id: u64) -> i32;
        fn cancel_session(session_id: u64);
        fn has_background_fetch() -> u32;
    }

    fn next_id() -> u64 {
        NEXT_ID.with(|slot| {
            let mut n = slot.borrow_mut();
            let id = *n;
            *n = id.wrapping_add(1).max(1);
            id
        })
    }

    fn slice_ptr(bytes: &[u8]) -> *const u8 {
        if bytes.is_empty() {
            core::ptr::null()
        } else {
            bytes.as_ptr()
        }
    }

    fn rc_unit(rc: i32) -> Result<(), NvModStatus> {
        if rc == NvModStatus::Ok.as_i32() {
            Ok(())
        } else {
            Err(NvModStatus::from_i32(rc))
        }
    }

    fn encode_wire<T: NvEncode>(v: &T) -> Result<ByteWriter, NvModStatus> {
        let mut w = ByteWriter::new();
        v.encode(&mut w).map_err(|_| NvModStatus::Codec)?;
        Ok(w)
    }

    fn validate_headers(headers: &[HttpHeader]) -> Result<(), NvModStatus> {
        for h in headers {
            if validate_header_name(&h.name).is_err() || validate_header_value(&h.value).is_err() {
                return Err(NvModStatus::InvalidArg);
            }
        }
        Ok(())
    }

    fn ensure_session(session_id: u64) -> Result<(), NvModStatus> {
        if session_id == 0 || SESSIONS.with(|s| s.borrow().contains_key(&session_id)) {
            Ok(())
        } else {
            Err(NvModStatus::NotFound)
        }
    }

    fn prepare_request(session_id: u64, mut req: HttpRequest) -> Result<HttpRequest, NvModStatus> {
        if parse_url(&req.url, MAX_URL_BYTES as usize).is_err() {
            return Err(NvModStatus::InvalidArg);
        }
        validate_headers(&req.headers)?;
        if matches!(req.body_source, Some(HttpBodySource::File { .. })) {
            return Err(NvModStatus::Unsupported);
        }
        if session_id != 0 {
            let cfg = SESSIONS
                .with(|s| s.borrow().get(&session_id).cloned())
                .ok_or(NvModStatus::NotFound)?;
            for h in &cfg.default_headers {
                if !req
                    .headers
                    .iter()
                    .any(|e| e.name.eq_ignore_ascii_case(&h.name))
                {
                    req.headers.push(h.clone());
                }
            }
            if req.redirect_policy_override.is_none() {
                req.redirect_policy_override = Some(cfg.redirect_policy);
            }
            if req.cache_policy_override.is_none() {
                req.cache_policy_override = Some(cfg.cache.policy);
            }
        }
        req.session_id = session_id;
        Ok(req)
    }

    fn alloc_transfer_id(supplied: &mut Option<String>, prefix: &str) -> String {
        if let Some(id) = supplied.as_ref()
            && !id.trim().is_empty()
        {
            return id.trim().to_owned();
        }
        let id = format!("{prefix}-{}", next_id());
        *supplied = Some(id.clone());
        id
    }

    /// WASM32 `HttpHybrid` validating requests with `nativeview-http` rules and delegating
    /// transport to the host `nv_http_fetch` imports.
    #[derive(Default)]
    pub struct WasmFetchHttpService;

    impl HttpHybrid for WasmFetchHttpService {
        fn send(
            &mut self,
            request_id: u64,
            req: HttpRequest,
            on_done: impl FnOnce(Result<HttpResponse, NvModStatus>) + Send + 'static,
        ) {
            let sid = req.session_id;
            self.send_with_session(request_id, sid, req, on_done);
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
            // SAFETY: Stateless host query for Service Worker Background Fetch availability.
            let bg = unsafe { has_background_fetch() } != 0;
            Ok(HttpCapabilities {
                http2: true,
                http3: true,
                streaming_response: true,
                streaming_request: true,
                multipart_file_stream: false,
                background_download: bg,
                background_upload: bg,
                pause_resume: true,
                cert_pinning: false,
                mtls_os_keystore: false,
                system_proxy: true,
                auth_challenges: false,
                http_cache: true,
                cookie_jar: true,
                webview_cookie_sync: false,
                transaction_metrics: true,
                keepalive_beacon: true,
                hardened_ssrf: false,
            })
        }

        fn create_session(&mut self, config: HttpSessionConfig) -> Result<u64, NvModStatus> {
            if config.engine == HttpEngine::HardenedRust
                || matches!(
                    config.ssrf_policy,
                    HttpSsrfPolicy::BlockNonGlobal | HttpSsrfPolicy::BlockPrivate
                )
            {
                return Err(NvModStatus::Unsupported);
            }
            validate_headers(&config.default_headers)?;
            let id = next_id();
            SESSIONS.with(|s| s.borrow_mut().insert(id, config));
            Ok(id)
        }

        fn close_session(&mut self, session_id: u64) -> Result<(), NvModStatus> {
            if session_id == 0 {
                return Err(NvModStatus::InvalidArg);
            }
            SESSIONS
                .with(|s| s.borrow_mut().remove(&session_id))
                .ok_or(NvModStatus::NotFound)?;
            // SAFETY: Host cancels active streams and transfers belonging to `session_id`.
            unsafe { cancel_session(session_id) };
            Ok(())
        }

        fn send_with_session(
            &mut self,
            request_id: u64,
            session_id: u64,
            req: HttpRequest,
            on_done: impl FnOnce(Result<HttpResponse, NvModStatus>) + Send + 'static,
        ) {
            let wire = match prepare_request(session_id, req).and_then(|r| encode_wire(&r)) {
                Ok(w) => w,
                Err(status) => return on_done(Err(status)),
            };
            INFLIGHT.with(|slot| slot.borrow_mut().insert(request_id, Box::new(on_done)));
            let bytes = wire.as_slice();
            // SAFETY: Imported JS `nv_http_fetch.start_fetch` synchronously reads `ptr..len`.
            let rc = unsafe { start_fetch(request_id, slice_ptr(bytes), bytes.len()) };
            if rc != NvModStatus::Ok.as_i32()
                && let Some(done) = INFLIGHT.with(|slot| slot.borrow_mut().remove(&request_id))
            {
                done(Err(NvModStatus::from_i32(rc)));
            }
        }

        fn send_with_session_cancel(&mut self, request_id: u64) {
            self.send_cancel(request_id);
        }

        fn open_stream(
            &mut self,
            session_id: u64,
            req: HttpRequest,
            initial_read_credits: u32,
        ) -> Result<u64, NvModStatus> {
            let wire = encode_wire(&prepare_request(session_id, req)?)?;
            let stream_id = next_id();
            let bytes = wire.as_slice();
            // SAFETY: Host reads `ptr..len` synchronously before returning.
            rc_unit(unsafe {
                open_stream(
                    stream_id,
                    session_id,
                    slice_ptr(bytes),
                    bytes.len(),
                    initial_read_credits,
                )
            })?;
            Ok(stream_id)
        }

        fn grant_read_credits(
            &mut self,
            stream_id: u64,
            additional_bytes: u32,
        ) -> Result<(), NvModStatus> {
            // SAFETY: Scalar import into host JS stream controller.
            rc_unit(unsafe { grant_read_credits(stream_id, additional_bytes) })
        }

        fn write_stream_chunk(
            &mut self,
            request_id: u64,
            stream_id: u64,
            data: &[u8],
            eof: bool,
            on_done: impl FnOnce(Result<(), NvModStatus>) + Send + 'static,
        ) {
            INFLIGHT_WRITE.with(|slot| slot.borrow_mut().insert(request_id, Box::new(on_done)));
            // SAFETY: Host synchronously copies `data` into the upload stream before returning.
            let rc = unsafe {
                write_stream_chunk(
                    request_id,
                    stream_id,
                    slice_ptr(data),
                    data.len(),
                    u32::from(eof),
                )
            };
            if rc != NvModStatus::Ok.as_i32()
                && let Some(done) =
                    INFLIGHT_WRITE.with(|slot| slot.borrow_mut().remove(&request_id))
            {
                done(Err(NvModStatus::from_i32(rc)));
            }
        }

        fn cancel_stream(&mut self, stream_id: u64) -> Result<(), NvModStatus> {
            // SAFETY: Scalar import into host JS stream controller.
            rc_unit(unsafe { cancel_stream(stream_id) })
        }

        fn send_beacon(&mut self, session_id: u64, req: HttpRequest) -> Result<bool, NvModStatus> {
            req.validate_beacon()?;
            let wire = encode_wire(&prepare_request(session_id, req)?)?;
            let bytes = wire.as_slice();
            // SAFETY: Host reads `ptr..len` synchronously (`1` = true, `0` = false, `< 0` = error).
            let rc = unsafe { send_beacon(slice_ptr(bytes), bytes.len()) };
            if rc < 0 {
                Err(NvModStatus::from_i32(rc))
            } else {
                Ok(rc != 0)
            }
        }

        fn start_download(
            &mut self,
            session_id: u64,
            mut req: DownloadRequest,
        ) -> Result<String, NvModStatus> {
            ensure_session(session_id)?;
            if req.dest_path.trim().is_empty()
                || parse_url(&req.url, MAX_URL_BYTES as usize).is_err()
                || req.expected_sha256.as_ref().is_some_and(|s| s.len() != 32)
            {
                return Err(NvModStatus::InvalidArg);
            }
            validate_headers(&req.headers)?;
            let id = alloc_transfer_id(&mut req.transfer_id, "dl");
            let wire = encode_wire(&req)?;
            let bytes = wire.as_slice();
            // SAFETY: Host synchronously reads `ptr..len`.
            rc_unit(unsafe { start_download(session_id, slice_ptr(bytes), bytes.len()) })?;
            Ok(id)
        }

        fn start_upload(
            &mut self,
            session_id: u64,
            mut req: UploadRequest,
        ) -> Result<String, NvModStatus> {
            ensure_session(session_id)?;
            if parse_url(&req.url, MAX_URL_BYTES as usize).is_err()
                || matches!(req.body, HttpBodySource::Stream)
            {
                return Err(NvModStatus::InvalidArg);
            }
            validate_headers(&req.headers)?;
            if matches!(req.body, HttpBodySource::File { .. }) {
                return Err(NvModStatus::Unsupported);
            }
            let id = alloc_transfer_id(&mut req.transfer_id, "ul");
            let wire = encode_wire(&req)?;
            let bytes = wire.as_slice();
            // SAFETY: Host synchronously reads `ptr..len`.
            rc_unit(unsafe { start_upload(session_id, slice_ptr(bytes), bytes.len()) })?;
            Ok(id)
        }

        fn pause_transfer(
            &mut self,
            request_id: u64,
            transfer_id: &str,
            on_done: impl FnOnce(Result<Option<Vec<u8>>, NvModStatus>) + Send + 'static,
        ) {
            INFLIGHT_PAUSE.with(|slot| slot.borrow_mut().insert(request_id, Box::new(on_done)));
            let bytes = transfer_id.as_bytes();
            // SAFETY: Host synchronously reads UTF-8 `transfer_id`.
            let rc = unsafe { pause_transfer(request_id, slice_ptr(bytes), bytes.len()) };
            if rc != NvModStatus::Ok.as_i32()
                && let Some(done) =
                    INFLIGHT_PAUSE.with(|slot| slot.borrow_mut().remove(&request_id))
            {
                done(Err(NvModStatus::from_i32(rc)));
            }
        }

        fn resume_transfer(
            &mut self,
            session_id: u64,
            mut req: ResumeTransferRequest,
        ) -> Result<String, NvModStatus> {
            ensure_session(session_id)?;
            validate_headers(&req.headers)?;
            if req.expected_sha256.as_ref().is_some_and(|s| s.len() != 32) {
                return Err(NvModStatus::InvalidArg);
            }
            let id = alloc_transfer_id(&mut req.transfer_id, "dl");
            let wire = encode_wire(&req)?;
            let bytes = wire.as_slice();
            // SAFETY: Host synchronously reads `ptr..len`.
            rc_unit(unsafe { resume_transfer(session_id, slice_ptr(bytes), bytes.len()) })?;
            Ok(id)
        }

        fn cancel_transfer(&mut self, transfer_id: &str) -> Result<(), NvModStatus> {
            let bytes = transfer_id.as_bytes();
            // SAFETY: Host synchronously reads UTF-8 `transfer_id`.
            rc_unit(unsafe { cancel_transfer(slice_ptr(bytes), bytes.len()) })
        }

        fn list_transfers(&mut self, session_id: u64) -> Result<Vec<TransferInfo>, NvModStatus> {
            ensure_session(session_id)?;
            LAST_TRANSFERS.with(|slot| *slot.borrow_mut() = None);
            // SAFETY: Host synchronously invokes `nv_http_wasm_set_transfer_list` before returning.
            let rc = unsafe { list_transfers(session_id) };
            let out = LAST_TRANSFERS.with(|slot| slot.borrow_mut().take());
            rc_unit(rc)?;
            out.unwrap_or_else(|| Ok(Vec::new()))
        }

        fn ack_background_session(&mut self, _: &str) -> Result<(), NvModStatus> {
            Ok(())
        }
        fn clear_cache(&mut self, _: u64) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn get_cookies(&mut self, _: u64, _: &str) -> Result<Vec<HttpCookie>, NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn set_cookie(&mut self, _: u64, _: &str, _: HttpCookie) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn clear_cookies(&mut self, _: u64) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn respond_auth_challenge(
            &mut self,
            _: u64,
            _: AuthChallengeDecision,
        ) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
    }

    export_http_direct!(WasmFetchHttpService);
    nativeview_abi::export_wasm_direct_alloc!();

    unsafe fn raw_slice<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
        if len == 0 || ptr.is_null() {
            &[]
        } else {
            unsafe { core::slice::from_raw_parts(ptr, len) }
        }
    }

    /// Completes an in-flight WASM `nv_http_fetch` request (`status == 0` + wire `HttpResponse` or `< 0`).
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
            return done(Err(NvModStatus::from_i32(status)));
        }
        done(
            HttpResponse::decode_exact(unsafe { raw_slice(resp_ptr, resp_len) })
                .map_err(|_| NvModStatus::Codec),
        );
    }

    /// Completes an in-flight `write_stream_chunk` call.
    #[unsafe(no_mangle)]
    pub extern "C" fn nv_http_wasm_write_chunk_done(request_id: u64, status: i32) {
        if let Some(done) = INFLIGHT_WRITE.with(|slot| slot.borrow_mut().remove(&request_id)) {
            done(if status < 0 {
                Err(NvModStatus::from_i32(status))
            } else {
                Ok(())
            });
        }
    }

    /// Completes an in-flight `pause_transfer` call with an optional opaque resume token.
    /// # Safety
    /// When `token_len > 0`, `token_ptr` must point to valid linear-memory bytes.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn nv_http_wasm_pause_complete(
        request_id: u64,
        status: i32,
        has_token: u32,
        token_ptr: *const u8,
        token_len: usize,
    ) {
        let Some(done) = INFLIGHT_PAUSE.with(|slot| slot.borrow_mut().remove(&request_id)) else {
            return;
        };
        if status < 0 {
            return done(Err(NvModStatus::from_i32(status)));
        }
        done(Ok((has_token != 0).then(|| {
            unsafe { raw_slice(token_ptr, token_len) }.to_vec()
        })));
    }

    /// Emits `response_head` for `stream_id` from wire-encoded `HttpResponseHead`.
    /// # Safety
    /// When `head_len > 0`, `head_ptr` must point to valid linear-memory bytes.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn nv_http_wasm_emit_response_head(
        stream_id: u64,
        head_ptr: *const u8,
        head_len: usize,
    ) -> i32 {
        match HttpResponseHead::decode_exact(unsafe { raw_slice(head_ptr, head_len) }) {
            Ok(head) => push_http_response_head(stream_id, head).as_i32(),
            Err(_) => NvModStatus::Codec.as_i32(),
        }
    }

    /// Emits `stream_chunk` for `stream_id` directly from linear memory.
    /// # Safety
    /// When `chunk_len > 0`, `chunk_ptr` must point to valid linear-memory bytes.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn nv_http_wasm_emit_stream_chunk(
        stream_id: u64,
        chunk_ptr: *const u8,
        chunk_len: usize,
        eof: u32,
    ) -> i32 {
        push_http_stream_chunk(
            stream_id,
            unsafe { raw_slice(chunk_ptr, chunk_len) },
            eof != 0,
        )
        .as_i32()
    }

    /// Emits `stream_closed` for `stream_id` with optional wire-encoded `HttpTransactionMetrics`.
    /// # Safety
    /// When `metrics_len > 0`, `metrics_ptr` must point to valid linear-memory bytes.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn nv_http_wasm_emit_stream_closed(
        stream_id: u64,
        status: i32,
        has_metrics: u32,
        metrics_ptr: *const u8,
        metrics_len: usize,
    ) -> i32 {
        let metrics = if has_metrics == 0 {
            None
        } else {
            match HttpTransactionMetrics::decode_exact(unsafe {
                raw_slice(metrics_ptr, metrics_len)
            }) {
                Ok(m) => Some(m),
                Err(_) => return NvModStatus::Codec.as_i32(),
            }
        };
        push_http_stream_closed(stream_id, NvModStatus::from_i32(status), metrics).as_i32()
    }

    /// Emits `transfer_progress` from wire-encoded `TransferProgress`.
    /// # Safety
    /// When `len > 0`, `ptr` must point to valid linear-memory bytes.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn nv_http_wasm_emit_transfer_progress(
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        match TransferProgress::decode_exact(unsafe { raw_slice(ptr, len) }) {
            Ok(p) => push_http_transfer_progress(p).as_i32(),
            Err(_) => NvModStatus::Codec.as_i32(),
        }
    }

    /// Emits `transfer_state` from wire-encoded `TransferStateEvent`.
    /// # Safety
    /// When `len > 0`, `ptr` must point to valid linear-memory bytes.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn nv_http_wasm_emit_transfer_state(ptr: *const u8, len: usize) -> i32 {
        match TransferStateEvent::decode_exact(unsafe { raw_slice(ptr, len) }) {
            Ok(ev) => push_http_transfer_state(ev).as_i32(),
            Err(_) => NvModStatus::Codec.as_i32(),
        }
    }

    /// Supplies wire-encoded `Vec<TransferInfo>` during synchronous `list_transfers`.
    /// # Safety
    /// When `len > 0`, `ptr` must point to valid linear-memory bytes.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn nv_http_wasm_set_transfer_list(ptr: *const u8, len: usize) -> i32 {
        let mut r = ByteReader::new(unsafe { raw_slice(ptr, len) });
        let parsed = Vec::<TransferInfo>::decode(&mut r)
            .and_then(|v| {
                r.finish()?;
                Ok(v)
            })
            .map_err(|_| NvModStatus::Codec);
        let ok = parsed.is_ok();
        LAST_TRANSFERS.with(|slot| *slot.borrow_mut() = Some(parsed));
        if ok {
            NvModStatus::Ok.as_i32()
        } else {
            NvModStatus::Codec.as_i32()
        }
    }
}
