//! Standalone Direct-FFI outbound HTTP capability module (`interface_id = 0x0023`, `impl = "rust"`).
//!
//! `nativeview-http` v2 provides a pooled, SSRF-hardened HTTP/1.1 + `rustls` client with
//! isolated sessions, credit-gated streaming, zero-RAM file and multipart uploads, resumable
//! disk downloads/uploads, pure-Rust `SseStream` (`EventSource`) and `NdjsonStream` adapters,
//! RFC 9111 HTTP caching, RFC 6265 cookie jar management, W3C trace propagation, and per-phase
//! [`HttpTransactionMetrics`] wired into `http::devtools`.
//!
//! ## Authentication and shared cookies
//!
//! Use `HttpClient::with_auth_handler` to answer a Basic challenge on the request worker. Check the challenge kind, host, port and realm before returning `AuthResponse::Basic`. Return `Decline` to read the refusal or `Cancel` to end the request. Each hop allows up to five replies per side. One-shot uploads are never repeated. Use HTTPS for origin credentials.
//!
//! Sessions created through the Rust Direct service emit `auth_challenge` and accept `respond_auth_challenge`. Session zero stays noninteractive by default. With the `https` feature, the Rust client can also check a host's leaf SPKI digest after normal certificate validation and use an unencrypted PKCS#8 client identity with a PEM certificate chain.
//!
//! A host can pass the WebView's shared `Arc<CookieJar>` to `DirectHttpEngine::with_webview_cookie_jar`. Only sessions explicitly requesting `SharedWithWebView` participate. Without a host jar, the Rust engine refuses that mode. Ephemeral and persistent sessions keep their own jars.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

/// Direct-FFI v2 specification (`HttpSpec`, sessions, streaming, transfers, cache, cookies, metrics).
#[macro_use]
pub mod spec;

/// RFC 9111 HTTP cache and RFC 6265 cookie jar (non-`wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub mod cache;
#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;
/// Unified SSRF-hardened pooled HTTP/1.1 + `rustls` client (non-`wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub mod client;
#[cfg(not(target_arch = "wasm32"))]
mod connect;
/// Opt-in Network DevTools recorder, fault simulator, and runtime NativeView `view!` plugin.
#[cfg(feature = "devtools")]
pub mod devtools;
/// Off-UI Direct-FFI worker-pool engine, [`HttpAsyncBackend`], and wire dispatcher.
pub mod direct;
/// Typed [`HttpError`] and Direct-FFI [`NvModStatus`](nativeview_abi::NvModStatus) mapping.
pub mod error;
#[cfg(not(target_arch = "wasm32"))]
mod framing;
#[cfg(all(feature = "https", target_os = "ios"))]
mod ios_trust;
#[cfg(not(target_arch = "wasm32"))]
#[cfg_attr(
    not(all(windows, feature = "native")),
    allow(dead_code, reason = "only a platform's transport uses all of it")
)]
#[doc(hidden)]
pub mod platform;
/// Single-source [`HTTP_POLICY`](policy::HTTP_POLICY) limits shared across native and Web leaves.
pub mod policy;
#[cfg(not(target_arch = "wasm32"))]
mod pool;
#[cfg(not(target_arch = "wasm32"))]
mod proxy;
/// Optional [`nativeview_rpc::Transport`] adapter over [`HttpAsyncBackend`].
#[cfg(feature = "rpc")]
pub mod rpc_transport;
/// Runtime-router Direct-FFI wire bridge registration (non-`wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub mod runtime_service;
/// Isolated HTTP sessions, capabilities, W3C trace propagation, and transaction metrics (non-`wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub mod session;
/// Target-independent sans-I/O WHATWG EventSource (SSE) parser, reconnect policy, and state types.
pub mod sse;
/// SSRF IPv4/IPv6 CIDR deny-lists and scheme policies.
pub mod ssrf;
/// Credit-gated streaming, zero-RAM request body streaming, SSE, and NDJSON adapters (non-`wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub mod streaming;
/// Resumable disk downloads and streaming disk uploads (non-`wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub mod transfer;
/// Strict HTTP/HTTPS URL parsing, redirect resolution, origin checks, and header validation.
pub mod url;

#[cfg(not(target_arch = "wasm32"))]
pub use cache::{CacheLookup, CookieJar, HttpCacheStore, parse_http_date_ms};
#[cfg(not(target_arch = "wasm32"))]
pub use client::{AuthResponse, HttpClient, HttpClientConfig};
#[cfg(all(feature = "https", not(target_arch = "wasm32")))]
pub use client::{tls_config_from_spec, tls_config_with_roots};
#[cfg(feature = "devtools")]
pub use devtools::{
    DevToolsHttpClient, HttpDevToolsRecorder, HttpFaultConfig, HttpTraceEntry, HttpTraceInput,
    http_devtools_plugin,
};
pub use direct::{DirectHttpEngine, HttpAsyncBackend, HttpDoneFn};
pub use error::{HttpError, http_error_to_status};
pub use policy::{
    BODY_BOUND_HEADERS, DEFAULT_CONNECT_TIMEOUT_MS, DEFAULT_MAX_INFLIGHT, DEFAULT_STREAM_READ_CREDITS,
    DEFAULT_TIMEOUT_MS, DEFAULT_WORKER_THREADS, HTTP_POLICY, MAX_BEACON_BYTES,
    MAX_HEADER_LINE_BYTES, MAX_REDIRECTS, MAX_RESPONSE_BYTES, MAX_RESPONSE_HEADERS, MAX_URL_BYTES,
    ORIGIN_BOUND_HEADERS, PROGRESS_MIN_BYTES_DELTA, PROGRESS_MIN_INTERVAL_MS,
};
#[cfg(feature = "rpc")]
pub use rpc_transport::{HttpRpcConfig, HttpRpcTransport};
#[cfg(not(target_arch = "wasm32"))]
pub use runtime_service::{
    HttpRuntimeServiceHandle, HttpRuntimeServiceOps, http_runtime_service_with_config,
    http_runtime_service_with_engine, http_service_config, register_http_direct_service,
    unregister_http_direct_service, wire_to_direct_http_service,
};
#[cfg(not(target_arch = "wasm32"))]
pub use session::{
    MetricsTracker, default_session_config, generate_traceparent, inject_w3c_trace_headers,
    rust_engine_capabilities,
};
pub use spec::wire::dispatch_http_wire_async;
pub use spec::{
    AuthChallenge, AuthChallengeDecision, BackgroundTransferOptions, DownloadRequest,
    HttpAuthChallengeKind, HttpAuthDecisionKind, HttpBodySource, HttpCacheConfig, HttpCachePolicy,
    HttpCapabilities, HttpClientIdentity, HttpConflictPolicy, HttpCookie, HttpCookieConfig,
    HttpCookieMode, HttpCookieSameSite, HttpEngine, HttpHeader, HttpHostPin, HttpHybrid,
    HttpMethod, HttpMultipartPart, HttpMultipartSource, HttpNetworkConstraints, HttpProtocol,
    HttpProxyConfig, HttpRedirectPolicy, HttpRequest, HttpResponse, HttpResponseHead,
    HttpSchemePolicy, HttpSessionConfig, HttpSsrfPolicy, HttpTlsConfig, HttpTlsVersion,
    HttpTracePropagation, HttpTransactionMetrics, HttpTransferMode, HttpTransferState,
    NV_MOD_HTTP_EVENT_AUTH_CHALLENGE, NV_MOD_HTTP_EVENT_RESPONSE_HEAD,
    NV_MOD_HTTP_EVENT_STREAM_CHUNK, NV_MOD_HTTP_EVENT_STREAM_CLOSED,
    NV_MOD_HTTP_EVENT_TRANSFER_PROGRESS, NV_MOD_HTTP_EVENT_TRANSFER_STATE,
    NV_MOD_HTTP_METHOD_ACK_BACKGROUND_SESSION, NV_MOD_HTTP_METHOD_CANCEL_STREAM,
    NV_MOD_HTTP_METHOD_CANCEL_TRANSFER, NV_MOD_HTTP_METHOD_CAPABILITIES,
    NV_MOD_HTTP_METHOD_CLEAR_CACHE, NV_MOD_HTTP_METHOD_CLEAR_COOKIES,
    NV_MOD_HTTP_METHOD_CLOSE_SESSION, NV_MOD_HTTP_METHOD_CREATE_SESSION,
    NV_MOD_HTTP_METHOD_GET_COOKIES, NV_MOD_HTTP_METHOD_GRANT_READ_CREDITS,
    NV_MOD_HTTP_METHOD_LIST_TRANSFERS, NV_MOD_HTTP_METHOD_OPEN_STREAM,
    NV_MOD_HTTP_METHOD_PAUSE_TRANSFER, NV_MOD_HTTP_METHOD_RESPOND_AUTH_CHALLENGE,
    NV_MOD_HTTP_METHOD_RESUME_TRANSFER, NV_MOD_HTTP_METHOD_SEND, NV_MOD_HTTP_METHOD_SEND_BEACON,
    NV_MOD_HTTP_METHOD_SEND_WITH_SESSION, NV_MOD_HTTP_METHOD_SET_COOKIE,
    NV_MOD_HTTP_METHOD_START_DOWNLOAD, NV_MOD_HTTP_METHOD_START_UPLOAD,
    NV_MOD_HTTP_METHOD_WRITE_STREAM_CHUNK, NV_MOD_HTTP_SCHEMA_HASH, NV_MOD_HTTP_SERVICE_ID,
    NvHybridRawHttpCapabilities, ResumeTransferRequest, TransferInfo, TransferProgress,
    TransferStateEvent, UploadRequest, WebCredentialsMode, WebFetchMode, WebFetchOptions,
    WebFetchPriority,
};
pub use sse::{
    DEFAULT_MAX_SSE_EVENT_BYTES, MAX_SSE_RETRY_DELAY_MS, SseConnectionState, SseEvent, SseParser,
    SseReconnectConfig, SseRetryMs, SseStreamError, is_event_stream_content_type,
    is_retryable_sse_status,
};
pub use ssrf::{
    SchemePolicy, SsrfPolicy, extract_embedded_ipv4, is_ip_allowed, is_loopback_host,
    is_loopback_ip, is_non_global_ipv4, is_non_global_ipv6, validate_ip, validate_resolved_addrs,
    validate_scheme, validate_scheme_for_host,
};
#[cfg(not(target_arch = "wasm32"))]
pub use streaming::{
    DEFAULT_MAX_NDJSON_LINE_BYTES, HttpResponseStream, NdjsonParser, NdjsonStream,
    ReconnectingSseStream, SseCloseHandle, SseStream, SseStreamOptions,
};
#[cfg(not(target_arch = "wasm32"))]
pub use transfer::ResumeToken;
pub use url::{ParsedUrl, parse_url, resolve_redirect, validate_header_name, validate_header_value};

impl HttpMethod {
    /// Returns the canonical uppercase HTTP method token (e.g. `"GET"`, `"POST"`).
    #[must_use]
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
            Self::Head => "HEAD",
            Self::Options => "OPTIONS",
        }
    }
}

impl HttpRequest {
    /// A request override wins even when the caller disabled following by default.
    /// `None` hands the response to the caller. `Some(0)` refuses the first redirect.
    #[must_use]
    pub fn redirect_limit(&self, default: &HttpRedirectPolicy) -> Option<u32> {
        match self
            .redirect_policy_override
            .as_ref()
            .or_else(|| self.follow_redirects.then_some(default))
        {
            Some(HttpRedirectPolicy::Follow { max_hops }) => Some(*max_hops),
            _ => None,
        }
    }

    /// Constructs a `GET` request with default timeout, default byte ceiling, and redirects enabled.
    #[must_use]
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: HttpMethod::Get,
            url: url.into(),
            headers: Vec::new(),
            body: Vec::new(),
            timeout_ms: 0,
            max_response_bytes: 0,
            follow_redirects: true,
            session_id: 0,
            custom_method: None,
            body_source: None,
            connect_timeout_ms: 0,
            read_timeout_ms: 0,
            redirect_policy_override: None,
            cache_policy_override: None,
            web_options: None,
        }
    }

    /// Constructs a `POST` request with the given body, default timeout, default byte ceiling, and redirects disabled.
    #[must_use]
    pub fn post(url: impl Into<String>, body: Vec<u8>) -> Self {
        Self {
            method: HttpMethod::Post,
            url: url.into(),
            headers: Vec::new(),
            body,
            timeout_ms: 0,
            max_response_bytes: 0,
            follow_redirects: false,
            session_id: 0,
            custom_method: None,
            body_source: None,
            connect_timeout_ms: 0,
            read_timeout_ms: 0,
            redirect_policy_override: None,
            cache_policy_override: None,
            web_options: None,
        }
    }

    /// Attaches a structured [`HttpBodySource`] (`File`, `Multipart`, `Stream`), clearing inline `body`.
    #[must_use]
    pub fn with_body_source(mut self, source: HttpBodySource) -> Self {
        self.body.clear();
        self.body_source = Some(source);
        self
    }

    /// Checks that this request carries at most `MAX_BEACON_BYTES` of in-memory payload, as
    /// `send_beacon` requires.
    pub fn validate_beacon(&self) -> Result<(), nativeview_abi::NvModStatus> {
        let payload_len = match self.body_source.as_ref() {
            None => self.body.len(),
            Some(_) if !self.body.is_empty() => usize::MAX,
            Some(HttpBodySource::Empty) => 0,
            Some(HttpBodySource::Bytes(bytes)) => bytes.len(),
            Some(_) => usize::MAX,
        };
        if payload_len > policy::MAX_BEACON_BYTES as usize {
            return Err(nativeview_abi::NvModStatus::InvalidArg);
        }
        Ok(())
    }
}

/// Background Fetch registrations outlive the page and its counters. Give new transfers
/// 128 random bits even when the previous page's registrations have yet to be discovered.
#[cfg(any(test, all(target_arch = "wasm32", feature = "cdylib", nv_runtime_module)))]
fn assign_browser_transfer_id(
    slot: &mut Option<String>,
    prefix: &str,
    mut random: impl FnMut() -> u64,
) {
    if let Some(id) = slot {
        let trimmed = id.trim();
        if !trimmed.is_empty() {
            if trimmed.len() != id.len() {
                *id = trimmed.to_owned();
            }
            return;
        }
    }
    *slot = Some(format!("{prefix}-{:016x}{:016x}", random(), random()));
}

/// Formats a sampled W3C `traceparent` (`trace_id` = `hi` and `lo`).
#[cfg(any(
    not(target_arch = "wasm32"),
    all(feature = "cdylib", nv_runtime_module)
))]
pub(crate) fn format_traceparent(hi: u64, lo: u64, span: u64) -> String {
    format!("00-{hi:016x}{lo:016x}-{span:016x}-01")
}

#[cfg(any(
    not(target_arch = "wasm32"),
    all(feature = "cdylib", nv_runtime_module)
))]
impl HttpNetworkConstraints {
    /// Whether any network the device could use is excluded, or waiting for one is asked for.
    pub(crate) fn restricts(&self) -> bool {
        !self.allows_cellular
            || !self.allows_expensive
            || !self.allows_constrained
            || self.waits_for_connectivity
    }
}

impl HttpResponse {
    /// Returns the first header value matching `name` ASCII case-insensitively.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        find_header(&self.headers, name)
    }

    /// Iterates over all header values matching `name` ASCII case-insensitively.
    pub fn header_values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.headers
            .iter()
            .filter(move |h| h.name.eq_ignore_ascii_case(name))
            .map(|h| h.value.as_str())
    }
}

impl HttpHeader {
    /// Constructs a new [`HttpHeader`] from name and value strings.
    #[inline]
    #[must_use]
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }
}

impl HttpResponseHead {
    /// Returns the first header value matching `name` ASCII case-insensitively.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        find_header(&self.headers, name)
    }
}

fn find_header<'a>(headers: &'a [HttpHeader], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

#[test]
fn browser_transfer_ids_survive_reloads_and_fit_the_wire() {
    // Even if the first word repeats across module instances, the second distinguishes them.
    let first_id = |prefix, supplied: Option<String>, second| {
        let mut words = [2, second].into_iter();
        let mut slot = supplied;
        assign_browser_transfer_id(&mut slot, prefix, || words.next().unwrap());
        let id = slot.unwrap();
        assert!(id.len() <= nativeview_codec::DEFAULT_MAX_BYTES);
        id
    };
    let restored = first_id("dl", None, 0);
    let next = first_id("dl", None, 1);
    assert_ne!(restored, next);
    assert_eq!(restored, "dl-00000000000000020000000000000000");
    assert_eq!(
        first_id("ul", Some("  ".into()), u64::MAX),
        "ul-0000000000000002ffffffffffffffff"
    );
    for id in ["mine", "  mine  "] {
        let mut supplied = Some(id.to_owned());
        assign_browser_transfer_id(&mut supplied, "dl", || unreachable!());
        assert_eq!(supplied.as_deref(), Some("mine"));
    }
}
