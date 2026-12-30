//! WASM module exports backed by the browser transport of the host page.

mod callbacks;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use nativeview_abi::NvModStatus;
use nativeview_abi::codec::{ByteWriter, NvEncode};

use crate::error::http_error_to_status;
use crate::policy::{MAX_REDIRECTS, MAX_URL_BYTES};
use crate::spec::{
    AuthChallengeDecision, DownloadRequest, HttpBodySource, HttpCapabilities, HttpCookie,
    HttpCookieMode, HttpEngine, HttpHeader, HttpHybrid, HttpNetworkConstraints, HttpProxyConfig,
    HttpRedirectPolicy, HttpRequest, HttpResponse, HttpSessionConfig, HttpSsrfPolicy,
    HttpTlsVersion, HttpTracePropagation, HttpTransferMode, ResumeTransferRequest, TransferInfo,
    UploadRequest, WebCredentialsMode, WebFetchMode, WebFetchOptions, WebFetchPriority,
};
use crate::ssrf::validate_scheme_for_host;
use crate::url::{parse_url, validate_header_name, validate_header_value};

type SendDoneCb = Box<dyn FnOnce(Result<HttpResponse, NvModStatus>) + Send + 'static>;
type UnitDoneCb = Box<dyn FnOnce(Result<(), NvModStatus>) + Send + 'static>;
type PauseDoneCb = Box<dyn FnOnce(Result<Option<Vec<u8>>, NvModStatus>) + Send + 'static>;

thread_local! {
    static INFLIGHT: RefCell<HashMap<u64, SendDoneCb>> = RefCell::new(HashMap::new());
    static INFLIGHT_WRITE: RefCell<HashMap<u64, UnitDoneCb>> = RefCell::new(HashMap::new());
    static INFLIGHT_PAUSE: RefCell<HashMap<u64, PauseDoneCb>> = RefCell::new(HashMap::new());
    static SESSIONS: RefCell<HashMap<u64, Rc<HttpSessionConfig>>> = RefCell::new(HashMap::new());
    static NEXT_SESSION_ID: Cell<u64> = const { Cell::new(1) };
    static NEXT_STREAM_ID: Cell<u64> = const { Cell::new(1) };
    static RESUME_URL: RefCell<String> = const { RefCell::new(String::new()) };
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
    fn open_session(
        session_id: u64,
        omit_credentials: u32,
        scheme_policy: u32,
        policy_ptr: *const u8,
        policy_len: usize,
        id_ptr: *const u8,
        id_len: usize,
    ) -> i32;
    fn ack_background_session(id_ptr: *const u8, id_len: usize) -> i32;
    fn resume_url(token_ptr: *const u8, token_len: usize) -> i32;
    fn random() -> u64;
}

/// Streams have numbers of their own: every number below the last one opened counts as a stream
/// that has ended.
fn next_stream_id() -> u64 {
    NEXT_STREAM_ID.with(|slot| slot.replace(slot.get() + 1))
}

fn random_word() -> u64 {
    // SAFETY: Stateless host call to Web Crypto.
    unsafe { random() }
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

/// Applies the session's rules to a request for `url` and adds its default headers.
fn admit(
    session_id: u64,
    url: &str,
    headers: &mut Vec<HttpHeader>,
    web: Option<&WebFetchOptions>,
) -> Result<Option<Rc<HttpSessionConfig>>, NvModStatus> {
    ensure_session(session_id)?;
    let url = parse_url(url, MAX_URL_BYTES as usize).map_err(|err| http_error_to_status(&err))?;
    validate_headers(headers)?;
    let config = SESSIONS.with(|s| s.borrow().get(&session_id).cloned());
    if let Some(config) = &config {
        validate_scheme_for_host(url.is_https, &url.host, config.scheme_policy)
            .map_err(|err| http_error_to_status(&err))?;
        for header in &config.default_headers {
            let same = |other: &HttpHeader| other.name.eq_ignore_ascii_case(&header.name);
            if !headers.iter().any(same) {
                headers.push(header.clone());
            }
        }
        let traced = |h: &HttpHeader| h.name.eq_ignore_ascii_case("traceparent");
        if config.trace_propagation == HttpTracePropagation::W3cTraceContext
            && !web.is_some_and(|options| options.mode == WebFetchMode::NoCors)
            && !headers.iter().any(traced)
        {
            let random = || random_word().max(1);
            headers.push(HttpHeader {
                name: "traceparent".to_owned(),
                value: crate::format_traceparent(random(), random(), random()),
            });
        }
    }
    Ok(config)
}

/// Refuses what a page cannot ask the browser for.
fn check_transfer(
    session_id: u64,
    mode: &HttpTransferMode,
    constraints: Option<&HttpNetworkConstraints>,
) -> Result<(), NvModStatus> {
    let has_background_id = SESSIONS.with(|s| {
        let sessions = s.borrow();
        let config = sessions.get(&session_id);
        config.is_some_and(|c| c.background_session_id.is_some())
    });
    let is_unsupported = constraints.is_some_and(HttpNetworkConstraints::restricts)
        || match mode {
            HttpTransferMode::Foreground => false,
            HttpTransferMode::Background(options) => {
                !has_background_id
                    || options.requires_unmetered
                    || options.requires_charging
                    || options.earliest_begin_unix_ms.is_some()
            }
        };
    if is_unsupported {
        return Err(NvModStatus::Unsupported);
    }
    Ok(())
}

/// The redirect policy that a session chose itself. A browser hides the hops of a redirect, so it
/// can only follow one where nobody counts them, and the default must not look like a choice.
fn chosen_redirects(config: &HttpSessionConfig) -> Option<&HttpRedirectPolicy> {
    let default = HttpRedirectPolicy::Follow {
        max_hops: MAX_REDIRECTS,
    };
    Some(&config.redirect_policy).filter(|policy| **policy != default)
}

fn prepare_request(session_id: u64, mut req: HttpRequest) -> Result<HttpRequest, NvModStatus> {
    if req.connect_timeout_ms != 0 {
        // `fetch` does not tell connecting from waiting.
        return Err(NvModStatus::Unsupported);
    }
    let config = admit(
        session_id,
        &req.url,
        &mut req.headers,
        req.web_options.as_ref(),
    )?;
    if matches!(req.body_source, Some(HttpBodySource::File { .. })) {
        return Err(NvModStatus::Unsupported);
    }
    if !req.body.is_empty() && req.body_source.is_some() {
        return Err(NvModStatus::InvalidArg);
    }
    if let Some(cfg) = config {
        if req.follow_redirects && req.redirect_policy_override.is_none() {
            req.redirect_policy_override = chosen_redirects(&cfg).cloned();
        }
        if req.cache_policy_override.is_none() {
            req.cache_policy_override = Some(cfg.cache.policy);
        }
        if cfg.cookies.mode == HttpCookieMode::Disabled {
            req.web_options
                .get_or_insert(WebFetchOptions {
                    credentials: WebCredentialsMode::Omit,
                    mode: WebFetchMode::Cors,
                    referrer_policy: None,
                    integrity: None,
                    priority: WebFetchPriority::Auto,
                    keepalive: false,
                })
                .credentials = WebCredentialsMode::Omit;
        }
    }
    req.session_id = session_id;
    Ok(req)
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
        // SAFETY: Imported JS `nv_http_fetch.cancel_fetch` aborts any in-flight `AbortController`.
        nativeview_abi::cancel_local_inflight(&INFLIGHT, request_id, |id| unsafe {
            cancel_fetch(id)
        });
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
            webview_cookie_sync: true,
            transaction_metrics: true,
            keepalive_beacon: true,
            hardened_ssrf: false,
        })
    }

    fn create_session(&mut self, config: HttpSessionConfig) -> Result<u64, NvModStatus> {
        // The browser decides about these on its own, so asking for them must not appear to work.
        let tls = &config.tls;
        if config.engine == HttpEngine::HardenedRust
            || config.ssrf_policy != HttpSsrfPolicy::AllowAll
            || !tls.spki_sha256_pins.is_empty()
            || !tls.extra_ca_pem.is_empty()
            || tls.client_identity.is_some()
            || tls.min_version != HttpTlsVersion::Tls12
            || tls.max_version != HttpTlsVersion::Tls13
            || config.proxy != HttpProxyConfig::System
            || config.user_agent.is_some()
            // The jar of the page, shared with everything else in it, is the only one there is.
            || !matches!(
                config.cookies.mode,
                HttpCookieMode::SharedWithWebView | HttpCookieMode::Disabled
            )
            || config.constraints.restricts()
        {
            return Err(NvModStatus::Unsupported);
        }
        validate_headers(&config.default_headers)?;
        let id = NEXT_SESSION_ID.with(|slot| slot.replace(slot.get().wrapping_add(1).max(1)));
        let omits_credentials = config.cookies.mode == HttpCookieMode::Disabled;
        let policy = chosen_redirects(&config).map(encode_wire).transpose()?;
        let policy = policy.as_ref().map_or(&[][..], ByteWriter::as_slice);
        let background_id = config.background_session_id.as_deref().unwrap_or_default();
        let bytes = background_id.as_bytes();
        // SAFETY: Host synchronously reads `ptr..len`.
        rc_unit(unsafe {
            open_session(
                id,
                u32::from(omits_credentials),
                config.scheme_policy as u32,
                slice_ptr(policy),
                policy.len(),
                slice_ptr(bytes),
                bytes.len(),
            )
        })?;
        SESSIONS.with(|s| s.borrow_mut().insert(id, Rc::new(config)));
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
        let stream_id = next_stream_id();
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
            && let Some(done) = INFLIGHT_WRITE.with(|slot| slot.borrow_mut().remove(&request_id))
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
        let own_cache_policy = req.cache_policy_override;
        let mut req = prepare_request(session_id, req)?;
        // Nobody reads the answer, so the session's cache has no part in it.
        req.cache_policy_override = own_cache_policy;
        let wire = encode_wire(&req)?;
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
        if req.dest_path.trim().is_empty()
            || req.expected_sha256.as_ref().is_some_and(|s| s.len() != 32)
        {
            return Err(NvModStatus::InvalidArg);
        }
        admit(session_id, &req.url, &mut req.headers, None)?;
        check_transfer(session_id, &req.mode, req.constraints.as_ref())?;
        crate::assign_browser_transfer_id(&mut req.transfer_id, "dl", random_word);
        let wire = encode_wire(&req)?;
        let bytes = wire.as_slice();
        // SAFETY: Host synchronously reads `ptr..len`.
        rc_unit(unsafe { start_download(session_id, slice_ptr(bytes), bytes.len()) })?;
        req.transfer_id.ok_or(NvModStatus::InvalidArg)
    }

    fn start_upload(
        &mut self,
        session_id: u64,
        mut req: UploadRequest,
    ) -> Result<String, NvModStatus> {
        if matches!(req.body, HttpBodySource::Stream) {
            return Err(NvModStatus::InvalidArg);
        }
        admit(session_id, &req.url, &mut req.headers, None)?;
        check_transfer(session_id, &req.mode, req.constraints.as_ref())?;
        if matches!(req.body, HttpBodySource::File { .. }) {
            return Err(NvModStatus::Unsupported);
        }
        crate::assign_browser_transfer_id(&mut req.transfer_id, "ul", random_word);
        let wire = encode_wire(&req)?;
        let bytes = wire.as_slice();
        // SAFETY: Host synchronously reads `ptr..len`.
        rc_unit(unsafe { start_upload(session_id, slice_ptr(bytes), bytes.len()) })?;
        req.transfer_id.ok_or(NvModStatus::InvalidArg)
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
            && let Some(done) = INFLIGHT_PAUSE.with(|slot| slot.borrow_mut().remove(&request_id))
        {
            done(Err(NvModStatus::from_i32(rc)));
        }
    }

    fn resume_transfer(
        &mut self,
        session_id: u64,
        mut req: ResumeTransferRequest,
    ) -> Result<String, NvModStatus> {
        if req.expected_sha256.as_ref().is_some_and(|s| s.len() != 32) {
            return Err(NvModStatus::InvalidArg);
        }
        let token = &req.resume_token;
        // SAFETY: Host synchronously reads the token and calls `nv_http_wasm_set_resume_url`.
        rc_unit(unsafe { resume_url(slice_ptr(token), token.len()) })?;
        let url = RESUME_URL.with(RefCell::take);
        admit(session_id, &url, &mut req.headers, None)?;
        check_transfer(session_id, &req.mode, req.constraints.as_ref())?;
        crate::assign_browser_transfer_id(&mut req.transfer_id, "dl", random_word);
        let wire = encode_wire(&req)?;
        let bytes = wire.as_slice();
        // SAFETY: Host synchronously reads `ptr..len`.
        rc_unit(unsafe { resume_transfer(session_id, slice_ptr(bytes), bytes.len()) })?;
        req.transfer_id.ok_or(NvModStatus::InvalidArg)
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

    fn ack_background_session(&mut self, id: &str) -> Result<(), NvModStatus> {
        // SAFETY: Host synchronously reads `ptr..len`.
        rc_unit(unsafe { ack_background_session(slice_ptr(id.as_bytes()), id.len()) })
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
