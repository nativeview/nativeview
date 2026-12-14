//! Native plain HTTP/1.1 and prior-knowledge HTTP/2 (`h2c`) `HyperTransport` implementing
//! `nativeview_rpc::Transport` for Skia, Desktop, Headless, and integration tests.

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll};
use core::time::Duration;
use std::sync::Arc;

use bytes::Bytes;
use http::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, COOKIE, ORIGIN};
use http::{HeaderMap, HeaderName, HeaderValue, Method, Request};
use http_body_util::Full;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::Client;
use hyper_util::rt::{TokioExecutor, TokioTimer};
use nativeview_rpc::{
    classify_http_reply, format_rpc_get_url, format_rpc_path_into, validate_bearer_token,
    BoxFuture, CborLimits, Effect, RawCall, RawReply, Transport, TransportError,
    DEFAULT_MAX_GET_QUERY_BYTES, DEFAULT_RPC_PREFIX, HEADER_ERROR_KIND, HEADER_INVALIDATE,
};

use crate::body::{collect_body_limited, BodyReadError};
use crate::{DEFAULT_HTTP2_KEEP_ALIVE_INTERVAL, DEFAULT_HTTP2_KEEP_ALIVE_TIMEOUT};

const HDR_ERROR_KIND: HeaderName = HeaderName::from_static(HEADER_ERROR_KIND);
const HDR_INVALIDATE: HeaderName = HeaderName::from_static(HEADER_INVALIDATE);

/// Default maximum HTTP response size accepted by [`HyperTransport`], aligned with
/// [`CborLimits::DEFAULT`]'s `max_bytes` (`4 MiB`).
pub const DEFAULT_MAX_RESPONSE_BYTES: usize = CborLimits::DEFAULT.max_bytes;

/// Default TCP connect timeout for [`HyperTransport`].
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Default end-to-end request + response body timeout for [`HyperTransport`].
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Default idle keep-alive pool eviction timeout.
pub const DEFAULT_POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// Default maximum idle keep-alive sockets cached per host.
pub const DEFAULT_POOL_MAX_IDLE_PER_HOST: usize = 32;

/// RAII wrapper shutting down an owned background Tokio runtime via `shutdown_background()` so
/// dropping the last [`HyperTransport`] clone from inside an async Tokio task never panics.
struct BackgroundRuntime(Option<tokio::runtime::Runtime>);

impl BackgroundRuntime {
    #[inline]
    fn handle(&self) -> tokio::runtime::Handle {
        self.0
            .as_ref()
            .expect("BackgroundRuntime live until Drop")
            .handle()
            .clone()
    }
}

impl Drop for BackgroundRuntime {
    fn drop(&mut self) {
        if let Some(rt) = self.0.take() {
            rt.shutdown_background();
        }
    }
}

#[derive(Clone)]
enum HyperRuntime {
    Handle(tokio::runtime::Handle),
    Owned(Arc<BackgroundRuntime>),
}

impl HyperRuntime {
    #[inline]
    fn handle(&self) -> tokio::runtime::Handle {
        match self {
            Self::Handle(h) => h.clone(),
            Self::Owned(rt) => rt.handle(),
        }
    }
}

struct AbortOnDropJoinHandle<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for AbortOnDropJoinHandle<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl<T> Future for AbortOnDropJoinHandle<T> {
    type Output = Result<T, tokio::task::JoinError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0).poll(cx)
    }
}

/// Wire protocol used by [`HyperTransport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HttpProtocol {
    /// Plain HTTP/1.1 with bounded keep-alive connection pooling (`http://`).
    #[default]
    Http1,
    /// Prior-knowledge cleartext HTTP/2 (`h2c`) multiplexing concurrent RPC calls over a single
    /// persistent TCP connection (`http://`).
    Http2PriorKnowledge,
}

#[cfg(not(feature = "client-tls"))]
type HyperClient = Client<HttpConnector, Full<Bytes>>;
#[cfg(feature = "client-tls")]
type HyperClient = Client<crate::tls::HttpsConnector, Full<Bytes>>;

/// Validates that `base_url` uses a supported URL scheme (`http://`, or `https://` when the
/// `client-tls` Cargo feature is enabled).
pub fn validate_base_url_scheme(base_url: &str) -> Result<(), TransportError> {
    let trimmed = base_url.trim();
    if trimmed
        .as_bytes()
        .get(..7)
        .is_some_and(|head| head.eq_ignore_ascii_case(b"http://"))
    {
        return Ok(());
    }
    if trimmed
        .as_bytes()
        .get(..8)
        .is_some_and(|head| head.eq_ignore_ascii_case(b"https://"))
    {
        #[cfg(feature = "client-tls")]
        {
            return Ok(());
        }
        #[cfg(not(feature = "client-tls"))]
        {
            return Err(TransportError::config(
                "HyperTransport requires the `client-tls` feature for https:// URLs; enable `nativeview-http-hyper/client-tls` or terminate TLS at a proxy",
            ));
        }
    }
    Err(TransportError::config(
        "HyperTransport base_url must start with `http://` (or `https://` with `client-tls`)",
    ))
}

fn build_hyper_client(
    protocol: HttpProtocol,
    connect_timeout: Duration,
    http2_keep_alive_interval: Option<Duration>,
    http2_keep_alive_timeout: Duration,
    #[cfg(feature = "client-tls")] tls_config: Option<&Arc<rustls::ClientConfig>>,
) -> HyperClient {
    let mut connector = HttpConnector::new();
    connector.set_nodelay(true);
    connector.set_connect_timeout(Some(connect_timeout));
    let mut builder = Client::builder(TokioExecutor::new());
    builder
        .timer(TokioTimer::new())
        .pool_timer(TokioTimer::new())
        .pool_idle_timeout(DEFAULT_POOL_IDLE_TIMEOUT)
        .pool_max_idle_per_host(DEFAULT_POOL_MAX_IDLE_PER_HOST);
    if matches!(protocol, HttpProtocol::Http2PriorKnowledge) {
        builder
            .http2_only(true)
            .http2_adaptive_window(true)
            .http2_keep_alive_interval(http2_keep_alive_interval)
            .http2_keep_alive_timeout(http2_keep_alive_timeout)
            .http2_keep_alive_while_idle(true);
    }
    #[cfg(feature = "client-tls")]
    {
        let tls = tls_config
            .map(Arc::clone)
            .unwrap_or_else(|| crate::tls::default_tls_client_config(protocol));
        builder.build(crate::tls::HttpsConnector::new(connector, tls))
    }
    #[cfg(not(feature = "client-tls"))]
    {
        builder.build(connector)
    }
}

/// Native Hyper plain HTTP/1.1 & prior-knowledge HTTP/2 (`h2c`) (`http://`) client implementing
/// [`nativeview_rpc::Transport`].
///
/// Configured with `TCP_NODELAY`, bounded idle pool timer, connect timeout, and per-call request
/// timeout. Call [`Self::new_http2`] or [`Self::with_http2_prior_knowledge`] to multiplex
/// concurrent RPC calls over a single HTTP/2 connection with adaptive flow control and keep-alive
/// pings. For TLS/QUIC over the public internet, pair with an HTTPS reverse proxy or
/// `nativeview-rpc-wire`.
///
/// # Examples
///
/// ```rust
/// use core::time::Duration;
/// use nativeview_http_hyper::{HttpProtocol, HyperTransport};
///
/// let transport = HyperTransport::new("http://127.0.0.1:8080/")
///     .with_rpc_prefix("/rpc")
///     .with_request_timeout(Duration::from_secs(10));
/// assert_eq!(transport.base_url(), "http://127.0.0.1:8080");
/// assert_eq!(transport.protocol(), HttpProtocol::Http1);
///
/// let h2 = HyperTransport::new_http2("http://127.0.0.1:8080/");
/// assert_eq!(h2.protocol(), HttpProtocol::Http2PriorKnowledge);
/// ```
#[derive(Clone)]
pub struct HyperTransport {
    client: HyperClient,
    base_url: String,
    rpc_prefix: String,
    default_headers: HeaderMap,
    max_response_bytes: usize,
    use_get_for_queries: bool,
    max_get_query_bytes: usize,
    connect_timeout: Duration,
    request_timeout: Duration,
    protocol: HttpProtocol,
    http2_keep_alive_interval: Option<Duration>,
    http2_keep_alive_timeout: Duration,
    #[cfg(feature = "client-tls")]
    tls_config: Option<Arc<rustls::ClientConfig>>,
    runtime: Option<HyperRuntime>,
}

impl HyperTransport {
    /// Creates an HTTP/1.1 transport targeting `base_url` (e.g. `"http://127.0.0.1:8080"`).
    ///
    /// When polled inside an existing Tokio runtime, uses `Handle::try_current()`. When polled
    /// from a non-Tokio UI thread (e.g. Skia's `winit` loop), attach a runtime via
    /// [`Self::with_runtime`] or [`Self::with_background_runtime`].
    pub fn new(base_url: impl Into<String>) -> Self {
        Self::with_protocol_and_url(base_url, HttpProtocol::Http1)
    }

    /// Creates a prior-knowledge HTTP/2 (`h2c`) transport targeting `base_url`, multiplexing
    /// concurrent RPC exchanges over a single TCP connection with adaptive flow control and
    /// keep-alive pings.
    pub fn new_http2(base_url: impl Into<String>) -> Self {
        Self::with_protocol_and_url(base_url, HttpProtocol::Http2PriorKnowledge)
    }

    fn with_protocol_and_url(base_url: impl Into<String>, protocol: HttpProtocol) -> Self {
        let base_url = base_url.into().trim().trim_end_matches('/').to_owned();
        let connect_timeout = DEFAULT_CONNECT_TIMEOUT;
        let http2_keep_alive_interval = Some(DEFAULT_HTTP2_KEEP_ALIVE_INTERVAL);
        let http2_keep_alive_timeout = DEFAULT_HTTP2_KEEP_ALIVE_TIMEOUT;
        let client = build_hyper_client(
            protocol,
            connect_timeout,
            http2_keep_alive_interval,
            http2_keep_alive_timeout,
            #[cfg(feature = "client-tls")]
            None,
        );
        Self {
            client,
            base_url,
            rpc_prefix: DEFAULT_RPC_PREFIX.to_owned(),
            default_headers: HeaderMap::new(),
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
            use_get_for_queries: true,
            max_get_query_bytes: DEFAULT_MAX_GET_QUERY_BYTES,
            connect_timeout,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            protocol,
            http2_keep_alive_interval,
            http2_keep_alive_timeout,
            #[cfg(feature = "client-tls")]
            tls_config: None,
            runtime: None,
        }
    }

    fn rebuild_client(&mut self) {
        self.client = build_hyper_client(
            self.protocol,
            self.connect_timeout,
            self.http2_keep_alive_interval,
            self.http2_keep_alive_timeout,
            #[cfg(feature = "client-tls")]
            self.tls_config.as_ref(),
        );
    }

    /// Configures a custom `rustls::ClientConfig` (e.g. custom CA roots or mTLS client certs)
    /// when the `client-tls` feature is enabled.
    #[cfg(feature = "client-tls")]
    pub fn with_tls_config(mut self, config: Arc<rustls::ClientConfig>) -> Self {
        self.tls_config = Some(config);
        self.rebuild_client();
        self
    }

    /// Selects the HTTP wire protocol ([`HttpProtocol::Http1`] or
    /// [`HttpProtocol::Http2PriorKnowledge`]).
    pub fn with_protocol(mut self, protocol: HttpProtocol) -> Self {
        if self.protocol != protocol {
            self.protocol = protocol;
            self.rebuild_client();
        }
        self
    }

    /// Switches this transport to prior-knowledge HTTP/2 (`h2c`) multiplexing.
    pub fn with_http2_prior_knowledge(self) -> Self {
        self.with_protocol(HttpProtocol::Http2PriorKnowledge)
    }

    /// Overrides the TCP connect timeout (default: [`DEFAULT_CONNECT_TIMEOUT`]).
    pub fn with_connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self.rebuild_client();
        self
    }

    /// Configures client-side HTTP/2 keep-alive `PING` interval and ACK timeout (used when
    /// [`Self::protocol`] is [`HttpProtocol::Http2PriorKnowledge`]).
    pub fn with_http2_keep_alive(
        mut self,
        interval: Option<Duration>,
        timeout: Duration,
    ) -> Self {
        self.http2_keep_alive_interval = interval;
        self.http2_keep_alive_timeout = timeout;
        if matches!(self.protocol, HttpProtocol::Http2PriorKnowledge) {
            self.rebuild_client();
        }
        self
    }

    /// Runs HTTP exchanges on an explicit Tokio runtime handle (safe to poll from non-Tokio UI
    /// threads such as Skia's `winit` event loop).
    pub fn with_runtime(mut self, handle: tokio::runtime::Handle) -> Self {
        self.runtime = Some(HyperRuntime::Handle(handle));
        self
    }

    /// Spawns a dedicated 1-thread background Tokio runtime owned by this transport (cleanly shut
    /// down when the last clone drops), enabling `HyperTransport` on non-Tokio UI threads.
    pub fn with_background_runtime(mut self) -> Result<Self, TransportError> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("nativeview-http-hyper")
            .build()
            .map_err(|err| TransportError::config(format!("failed to start Tokio runtime: {err}")))?;
        self.runtime = Some(HyperRuntime::Owned(Arc::new(BackgroundRuntime(Some(rt)))));
        Ok(self)
    }

    /// Overrides the RPC URL path prefix (default: `"/rpc"`).
    pub fn with_rpc_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.rpc_prefix = prefix.into();
        self
    }

    /// Overrides the maximum accepted response body size in bytes.
    pub fn with_max_response_bytes(mut self, limit: usize) -> Self {
        self.max_response_bytes = limit;
        self
    }

    /// Enables or disables `GET ?q=<base64url(cbor)>` transport for read-only `Query` RPCs
    /// (default: `true`).
    pub fn with_get_for_queries(mut self, enabled: bool) -> Self {
        self.use_get_for_queries = enabled;
        self
    }

    /// Sets the raw CBOR byte threshold above which `Query` RPCs fall back from `GET` to `POST`
    /// (default: [`DEFAULT_MAX_GET_QUERY_BYTES`]).
    pub fn with_max_get_query_bytes(mut self, max_bytes: usize) -> Self {
        self.max_get_query_bytes = max_bytes;
        self
    }

    /// Overrides the end-to-end request and response body timeout.
    pub fn with_request_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = timeout;
        self
    }

    /// Inserts a default HTTP header sent on every outgoing RPC request.
    pub fn with_header(mut self, name: HeaderName, value: HeaderValue) -> Self {
        self.default_headers.insert(name, value);
        self
    }

    /// Validates and attaches an `Authorization: Bearer <token>` header on every outgoing call.
    pub fn with_bearer_token(mut self, token: &str) -> Result<Self, TransportError> {
        validate_bearer_token(token)?;
        let mut s = String::with_capacity(7 + token.len());
        s.push_str("Bearer ");
        s.push_str(token);
        let val = HeaderValue::from_str(&s)
            .map_err(|err| TransportError::config(format!("invalid bearer token: {err}")))?;
        self.default_headers.insert(AUTHORIZATION, val);
        Ok(self)
    }

    /// Attaches a session `Cookie` and matching `Origin` header (does not forge `Sec-Fetch-Site`).
    pub fn with_cookie_and_origin(
        mut self,
        cookie: &str,
        origin: &str,
    ) -> Result<Self, TransportError> {
        let cookie_val = HeaderValue::from_str(cookie)
            .map_err(|err| TransportError::config(format!("invalid cookie header: {err}")))?;
        let origin_val = HeaderValue::from_str(origin)
            .map_err(|err| TransportError::config(format!("invalid origin header: {err}")))?;
        self.default_headers.insert(COOKIE, cookie_val);
        self.default_headers.insert(ORIGIN, origin_val);
        Ok(self)
    }

    /// Returns the normalized base URL configured for this transport.
    #[inline]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Returns the wire protocol configured for this transport.
    #[inline]
    pub fn protocol(&self) -> HttpProtocol {
        self.protocol
    }
}

impl Transport for HyperTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        Box::pin(async move {
            validate_base_url_scheme(&self.base_url)?;

            let use_get = self.use_get_for_queries
                && req.effect == Effect::Query
                && req.body.len() <= self.max_get_query_bytes;

            let (method, url, body_bytes) = if use_get {
                (
                    Method::GET,
                    format_rpc_get_url(&self.base_url, &self.rpc_prefix, req.name, &req.body),
                    Bytes::new(),
                )
            } else {
                let mut url = String::with_capacity(
                    self.base_url.len() + self.rpc_prefix.len() + req.name.len() + 2,
                );
                url.push_str(&self.base_url);
                format_rpc_path_into(&self.rpc_prefix, req.name, &mut url);
                (Method::POST, url, req.body)
            };

            let mut builder = Request::builder().method(method).uri(&url);
            if matches!(self.protocol, HttpProtocol::Http2PriorKnowledge) {
                builder = builder.version(http::Version::HTTP_2);
            }
            let mut http_req = builder
                .body(Full::new(body_bytes))
                .map_err(|err| TransportError::config(format!("failed to build request: {err}")))?;
            if !self.default_headers.is_empty() {
                *http_req.headers_mut() = self.default_headers.clone();
            }
            http_req
                .headers_mut()
                .insert(ACCEPT, HeaderValue::from_static(req.content_type));
            if !use_get {
                http_req
                    .headers_mut()
                    .insert(CONTENT_TYPE, HeaderValue::from_static(req.content_type));
            }

            let max_response_bytes = self.max_response_bytes;
            let request_timeout = self.request_timeout;

            if let Some(rt) = &self.runtime {
                let client = self.client.clone();
                let join = rt.handle().spawn(execute_hyper_exchange(
                    client,
                    http_req,
                    max_response_bytes,
                    request_timeout,
                ));
                return match AbortOnDropJoinHandle(join).await {
                    Ok(res) => res,
                    Err(err) if err.is_cancelled() => {
                        Err(TransportError::cancelled("HTTP request task cancelled"))
                    }
                    Err(err) => Err(TransportError::network(format!(
                        "HTTP request task failed: {err}"
                    ))),
                };
            }

            if tokio::runtime::Handle::try_current().is_err() {
                return Err(TransportError::config(
                    "HyperTransport requires a Tokio runtime; call with_runtime() or with_background_runtime()",
                ));
            }
            execute_hyper_exchange(
                self.client.clone(),
                http_req,
                max_response_bytes,
                request_timeout,
            )
            .await
        })
    }
}

async fn execute_hyper_exchange(
    client: HyperClient,
    http_req: Request<Full<Bytes>>,
    max_response_bytes: usize,
    request_timeout: Duration,
) -> Result<RawReply, TransportError> {
    let exchange = async {
        let resp = client
            .request(http_req)
            .await
            .map_err(|err| TransportError::network(format!("HTTP request failed: {err}")))?;

        let (parts, body) = resp.into_parts();
        let resp_bytes = collect_body_limited(body, max_response_bytes)
            .await
            .map_err(|err| match err {
                BodyReadError::TooLarge { .. } => {
                    TransportError::response_too_large(err.to_string())
                }
                BodyReadError::Timeout { .. } => TransportError::timeout(err.to_string()),
                BodyReadError::Stream(_) => TransportError::network(err.to_string()),
            })?;
        let error_kind = parts.headers.get(&HDR_ERROR_KIND).map(HeaderValue::as_bytes);
        let invalidate = parts
            .headers
            .get_all(&HDR_INVALIDATE)
            .iter()
            .map(HeaderValue::as_bytes);
        Ok(classify_http_reply(
            parts.status.as_u16(),
            error_kind,
            invalidate,
            resp_bytes,
        ))
    };

    match tokio::time::timeout(request_timeout, exchange).await {
        Ok(res) => res,
        Err(_) => Err(TransportError::timeout(format!(
            "HTTP request timed out after {}ms",
            request_timeout.as_millis()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_scheme_validation_respects_client_tls_feature() {
        assert!(validate_base_url_scheme("http://127.0.0.1:8080").is_ok());
        assert!(validate_base_url_scheme("HTTP://example.com").is_ok());
        assert!(validate_base_url_scheme("ftp://example.com").is_err());
        assert!(validate_base_url_scheme("localhost:8080").is_err());

        let https = validate_base_url_scheme("https://example.com");
        let https_upper = validate_base_url_scheme("HTTPS://example.com:8443");
        #[cfg(feature = "client-tls")]
        {
            assert!(https.is_ok(), "https:// must be accepted with client-tls");
            assert!(https_upper.is_ok());
        }
        #[cfg(not(feature = "client-tls"))]
        {
            assert!(https.is_err(), "https:// must be rejected without client-tls");
            assert!(https_upper.is_err());
        }
    }
}
