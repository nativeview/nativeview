//! Unified SSRF-hardened pooled HTTP/1.1 + `rustls` client (`HttpClient`) supporting keep-alive
//! connection pooling, dead-socket auto-retry, credit-gated streaming, RFC 9111 caching,
//! RFC 6265 cookies, W3C trace propagation, and per-phase [`HttpTransactionMetrics`].

mod auth;
pub(crate) use auth::Auth;
pub use auth::AuthResponse;
mod dial;
mod execute;
pub(crate) mod h2;
pub(crate) mod hop;
#[cfg(feature = "https")]
pub(crate) mod tls;
#[cfg(feature = "https")]
pub(crate) mod tls_pin;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use crate::cache::{CookieJar, HttpCacheStore};
use crate::error::HttpError;
use crate::framing::{IoGuard, validate_method_token};
use crate::platform::Platform;
use crate::policy::{
    DEFAULT_CONNECT_TIMEOUT_MS, DEFAULT_TIMEOUT_MS, MAX_REDIRECTS, MAX_RESPONSE_BYTES,
    MAX_URL_BYTES,
};
use crate::pool::{
    ConnectionPool, DEFAULT_IDLE_TTL, DEFAULT_MAX_IDLE_PER_HOST, DEFAULT_MAX_IDLE_TOTAL,
};
use crate::proxy::{ProxyEndpoint, ProxySelector, Route};
use crate::session::metrics::inject_w3c_trace_headers;
use crate::session::{build_session_cache, build_session_cookies, merge_session_headers};
use crate::spec::{
    HttpCacheConfig, HttpCachePolicy, HttpCookie, HttpCookieConfig, HttpHeader, HttpProxyConfig,
    HttpRedirectPolicy, HttpRequest, HttpResponse, HttpTracePropagation,
};
use crate::ssrf::{SchemePolicy, SsrfPolicy};
use crate::streaming::reader::HttpResponseStream;
use crate::url::{ParsedUrl, parse_url, validate_header_name, validate_header_value};

#[cfg(feature = "https")]
pub use tls::{tls_config_from_spec, tls_config_with_roots};

const UNBOUNDED_TIMEOUT: Duration = Duration::from_secs(10 * 365 * 86_400);
const TRANSFER_IDLE_TIMEOUT: Duration =
    Duration::from_millis(crate::policy::TRANSFER_IDLE_TIMEOUT_MS as u64);

/// Kind of exchange, selecting which default limits apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExchangeKind {
    /// Response buffered in memory.
    Buffered,
    /// Response delivered incrementally to the caller.
    Stream,
    /// Payload moved to or from a file.
    Transfer,
}

/// Resolved limits of one operation.
#[derive(Debug, Clone, Copy)]
pub(super) struct Timeouts {
    pub deadline: Instant,
    pub connect: Duration,
    /// Idle limit until the response head has been received.
    pub head_idle: Option<Duration>,
    /// Idle limit while the response body is read.
    pub body_idle: Option<Duration>,
}

/// Configuration for [`HttpClient`].
#[derive(Debug, Clone)]
pub struct HttpClientConfig {
    /// SSRF IP allow/deny policy (defaults to [`SsrfPolicy::BlockNonGlobal`]).
    pub ssrf_policy: SsrfPolicy,
    /// Scheme allow policy (defaults to [`SchemePolicy::HttpAndHttps`]).
    pub scheme_policy: SchemePolicy,
    /// TCP connect timeout per dial attempt (default `10 s`).
    pub connect_timeout: Duration,
    /// Optional per-read idle timeout enforced on response reads.
    pub read_timeout: Option<Duration>,
    /// Default total request timeout when [`HttpRequest::timeout_ms`] is `0` (default `15 s`).
    pub default_timeout: Duration,
    /// Default HTTP 3xx redirect policy (`Follow` or `Manual`) when the request sets no override.
    pub default_redirect_policy: HttpRedirectPolicy,
    /// Maximum 3xx redirect hops followed when redirects are enabled (default [`MAX_REDIRECTS`]).
    pub max_redirects: u32,
    /// Hard response body ceiling in bytes (default [`MAX_RESPONSE_BYTES`] = 16 MiB).
    pub max_response_bytes: usize,
    /// Maximum accepted URL length in bytes (default [`MAX_URL_BYTES`]).
    pub max_url_bytes: usize,
    /// Default `User-Agent` header sent when the caller does not supply one.
    pub user_agent: String,
    /// Advertises `Accept-Encoding: br, gzip, deflate` and transparently decompresses responses.
    pub accept_compressed: bool,
    /// Default headers attached to every request unless overridden per request.
    pub default_headers: Vec<HttpHeader>,
    /// Distributed tracing propagation mode (defaults to `Disabled`).
    pub trace_propagation: HttpTracePropagation,
    /// Optional RFC 9111 HTTP cache configuration.
    pub cache_config: Option<HttpCacheConfig>,
    /// Optional RFC 6265 cookie jar configuration.
    pub cookie_config: Option<HttpCookieConfig>,
    /// Maximum idle keep-alive connections retained per host (`0` disables pooling).
    pub pool_max_idle_per_host: usize,
    /// Idle TTL for pooled HTTP/1.1 keep-alive connections.
    pub pool_idle_ttl: Duration,
    /// How requests reach their targets (default: directly).
    pub proxy: HttpProxyConfig,
    /// Optional custom `rustls::ClientConfig`.
    #[cfg(feature = "https")]
    pub tls_config: Option<Arc<rustls::ClientConfig>>,
}

impl Default for HttpClientConfig {
    fn default() -> Self {
        Self {
            ssrf_policy: SsrfPolicy::BlockNonGlobal,
            scheme_policy: SchemePolicy::HttpAndHttps,
            connect_timeout: Duration::from_millis(u64::from(DEFAULT_CONNECT_TIMEOUT_MS)),
            read_timeout: None,
            default_timeout: Duration::from_millis(u64::from(DEFAULT_TIMEOUT_MS)),
            default_redirect_policy: HttpRedirectPolicy::Follow {
                max_hops: MAX_REDIRECTS,
            },
            max_redirects: MAX_REDIRECTS,
            max_response_bytes: MAX_RESPONSE_BYTES as usize,
            max_url_bytes: MAX_URL_BYTES as usize,
            user_agent: "nativeview-http/0.2".to_owned(),
            accept_compressed: true,
            default_headers: Vec::new(),
            trace_propagation: HttpTracePropagation::Disabled,
            cache_config: None,
            cookie_config: None,
            pool_max_idle_per_host: DEFAULT_MAX_IDLE_PER_HOST,
            pool_idle_ttl: DEFAULT_IDLE_TTL,
            proxy: HttpProxyConfig::Direct,
            #[cfg(feature = "https")]
            tls_config: None,
        }
    }
}

/// Unified SSRF-hardened pooled HTTP/1.1 + HTTP/2 + `rustls` client.
#[derive(Debug, Clone)]
pub struct HttpClient {
    pub(super) config: HttpClientConfig,
    pub(crate) auth: Auth,
    pub(super) pool: Arc<ConnectionPool>,
    pub(super) h2_pool: Arc<h2::H2Pool>,
    pub(super) cache: Option<Arc<HttpCacheStore>>,
    pub(super) cookies: Option<Arc<CookieJar>>,
    /// Carries the requests instead of this client's own connections.
    pub(crate) platform: Option<Arc<Platform>>,
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpClient {
    /// Creates an [`HttpClient`] with strict default [`SsrfPolicy::BlockNonGlobal`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(HttpClientConfig::default())
    }

    /// Creates an [`HttpClient`] with explicit [`HttpClientConfig`].
    #[must_use]
    pub fn with_config(config: HttpClientConfig) -> Self {
        let pool = Arc::new(ConnectionPool::new(
            config.pool_max_idle_per_host,
            DEFAULT_MAX_IDLE_TOTAL,
            config.pool_idle_ttl,
        ));
        let cache = build_session_cache(config.cache_config.as_ref());
        let cookies = build_session_cookies(config.cookie_config.as_ref());
        Self {
            config,
            pool,
            h2_pool: Arc::new(h2::H2Pool::new()),
            cache,
            cookies,
            platform: None,
            auth: Auth::None,
        }
    }

    /// Creates an [`HttpClient`] whose requests go through the operating system's HTTP stack.
    pub(crate) fn on_platform(config: HttpClientConfig, platform: Platform) -> Self {
        Self {
            platform: Some(Arc::new(platform)),
            ..Self::with_config(config)
        }
    }

    /// Creates an [`HttpClient`] with the given [`SsrfPolicy`] and default bounds.
    #[must_use]
    pub fn with_ssrf_policy(ssrf_policy: SsrfPolicy) -> Self {
        Self::with_config(HttpClientConfig {
            ssrf_policy,
            ..HttpClientConfig::default()
        })
    }

    /// Returns a reference to the active [`HttpClientConfig`].
    #[must_use]
    pub fn config(&self) -> &HttpClientConfig {
        &self.config
    }

    /// Drops all idle pooled keep-alive and multiplexed HTTP/2 connections.
    pub fn clear_pool(&self) {
        self.pool.clear();
        self.h2_pool.clear();
    }

    /// Purges all cached HTTP responses in this client's cache store.
    pub fn clear_cache(&self) {
        if let Some(ref c) = self.cache {
            c.clear();
        }
    }

    /// Returns stored cookies matching `url` per RFC 6265.
    pub fn get_cookies(&self, url: &str) -> Result<Vec<HttpCookie>, HttpError> {
        let parsed = parse_url(url, self.config.max_url_bytes)?;
        Ok(self
            .cookies
            .as_ref()
            .map_or_else(Vec::new, |jar| jar.get_cookies(&parsed)))
    }

    /// Inserts or updates a cookie scoped to `url`.
    pub fn set_cookie(&self, url: &str, cookie: &HttpCookie) -> Result<(), HttpError> {
        let parsed = parse_url(url, self.config.max_url_bytes)?;
        let Some(ref jar) = self.cookies else {
            return Err(HttpError::Unavailable(
                "cookie jar is disabled on this session".into(),
            ));
        };
        if !jar.set_cookie(&parsed, cookie) {
            return Err(HttpError::InvalidRequest(
                "cookie name or domain is invalid for target URL".into(),
            ));
        }
        Ok(())
    }

    /// Clears all cookies from this client's cookie jar.
    pub fn clear_cookies(&self) {
        if let Some(ref jar) = self.cookies {
            jar.clear();
        }
    }

    /// Executes `req` synchronously with no external cancellation flag.
    pub fn send(&self, req: &HttpRequest) -> Result<HttpResponse, HttpError> {
        let never_cancel = AtomicBool::new(false);
        self.send_cancellable(req, &never_cancel)
    }

    /// Executes `req` synchronously, aborting promptly with [`HttpError::Cancelled`] if `cancel`
    /// becomes `true`.
    pub fn send_cancellable(
        &self,
        req: &HttpRequest,
        cancel: &AtomicBool,
    ) -> Result<HttpResponse, HttpError> {
        self.execute_buffered(req, cancel, ExchangeKind::Buffered, None)
    }

    /// Opens an incremental streaming response without buffering the body in RAM.
    ///
    /// For live cooperative cancellation, use [`Self::open_response_stream_cancellable`].
    pub fn open_response_stream(&self, req: &HttpRequest) -> Result<HttpResponseStream, HttpError> {
        self.open_response_stream_cancellable(req, Arc::new(AtomicBool::new(false)))
    }

    /// Opens an incremental streaming response bound to a shared `Arc<AtomicBool>` cancellation flag.
    pub fn open_response_stream_cancellable(
        &self,
        req: &HttpRequest,
        cancel: Arc<AtomicBool>,
    ) -> Result<HttpResponseStream, HttpError> {
        self.open_exchange(req, cancel, ExchangeKind::Stream, None)
    }

    /// Resolves the limits of one operation.
    ///
    /// Buffered requests always have a total deadline. Streams and transfers have one only when
    /// the caller asks for it, because their duration depends on the payload; a stalled peer is
    /// caught by the idle limits instead.
    pub(super) fn resolve_timeouts(&self, req: &HttpRequest, kind: ExchangeKind) -> Timeouts {
        let non_zero = |ms: u32| (ms != 0).then(|| Duration::from_millis(u64::from(ms)));
        let total = match (non_zero(req.timeout_ms), kind) {
            (Some(explicit), _) => explicit,
            (None, ExchangeKind::Buffered) => self.config.default_timeout,
            (None, ExchangeKind::Stream | ExchangeKind::Transfer) => UNBOUNDED_TIMEOUT,
        };
        let idle = non_zero(req.read_timeout_ms).or(self.config.read_timeout);
        let (head_idle, body_idle) = match kind {
            ExchangeKind::Buffered => (idle, idle),
            // An open event stream may stay silent indefinitely once the server has answered.
            ExchangeKind::Stream => (idle.or(Some(self.config.default_timeout)), idle),
            ExchangeKind::Transfer => {
                let limit = idle.or(Some(TRANSFER_IDLE_TIMEOUT));
                (limit, limit)
            }
        };
        Timeouts {
            deadline: Instant::now() + total.min(UNBOUNDED_TIMEOUT),
            connect: non_zero(req.connect_timeout_ms).unwrap_or(self.config.connect_timeout),
            head_idle,
            body_idle,
        }
    }

    /// Chooses the proxy for one hop.
    ///
    /// Behind a proxy the client neither resolves nor sees the target's address, so an address
    /// policy cannot be enforced and such requests are refused.
    pub(super) fn select_proxy(
        &self,
        target: &ParsedUrl,
        guard: IoGuard<'_>,
    ) -> Result<Option<ProxyEndpoint>, HttpError> {
        let proxy = match &self.config.proxy {
            // The platform's transport asks `Self::route` instead.
            _ if self.platform.is_some() => None,
            HttpProxyConfig::Direct => None,
            config => ProxySelector::from_config(config)?.select(target, guard)?,
        };
        if proxy.is_some() && self.config.ssrf_policy != SsrfPolicy::AllowAll {
            return Err(HttpError::InvalidRequest(
                "address policies cannot be enforced through a proxy; use SsrfPolicy::AllowAll"
                    .into(),
            ));
        }
        Ok(proxy)
    }

    /// Chooses how the platform's transport reaches `target`.
    pub(super) fn route(&self, target: &ParsedUrl) -> Result<Route, HttpError> {
        ProxySelector::from_config(&self.config.proxy)?.route(target)
    }

    pub(super) fn resolve_redirect_policy(&self, req: &HttpRequest) -> (bool, u32) {
        match req.redirect_policy_override {
            Some(HttpRedirectPolicy::Manual) => (false, 0),
            Some(HttpRedirectPolicy::Follow { max_hops }) => (true, max_hops),
            None => match self.config.default_redirect_policy {
                HttpRedirectPolicy::Manual => (false, 0),
                HttpRedirectPolicy::Follow { max_hops } => {
                    let limit = if self.config.max_redirects != MAX_REDIRECTS {
                        self.config.max_redirects
                    } else {
                        max_hops
                    };
                    (req.follow_redirects, limit)
                }
            },
        }
    }

    pub(super) fn resolve_method(&self, req: &HttpRequest) -> Result<String, HttpError> {
        if let Some(ref custom) = req.custom_method {
            let trimmed = custom.trim();
            validate_method_token(trimmed)?;
            Ok(trimmed.to_owned())
        } else {
            Ok(req.method.as_str().to_owned())
        }
    }

    pub(super) fn prepare_request_headers(
        &self,
        req: &HttpRequest,
        _parsed: &ParsedUrl,
    ) -> Result<Vec<HttpHeader>, HttpError> {
        let mut headers = merge_session_headers(&req.headers, &self.config.default_headers);
        for h in &headers {
            validate_header_name(&h.name)?;
            validate_header_value(&h.value)?;
        }
        if !self.config.user_agent.is_empty() {
            validate_header_value(&self.config.user_agent)?;
        }
        if self.config.trace_propagation == HttpTracePropagation::W3cTraceContext {
            inject_w3c_trace_headers(&mut headers, None);
        }
        Ok(headers)
    }

    pub(super) fn attach_cookies_for_hop(&self, parsed: &ParsedUrl, headers: &mut Vec<HttpHeader>) {
        let Some(ref jar) = self.cookies else {
            return;
        };
        if let Some(jar_val) = jar.cookie_header_for(parsed) {
            if let Some(existing) = headers
                .iter_mut()
                .find(|h| h.name.eq_ignore_ascii_case("cookie"))
            {
                if !existing.value.is_empty() {
                    existing.value.push_str("; ");
                }
                existing.value.push_str(&jar_val);
            } else {
                headers.push(HttpHeader {
                    name: "Cookie".to_owned(),
                    value: jar_val,
                });
            }
        }
    }

    pub(super) fn effective_cache_policy(&self, req: &HttpRequest) -> HttpCachePolicy {
        req.cache_policy_override
            .or_else(|| self.cache.as_ref().map(|c| c.default_policy()))
            .unwrap_or(HttpCachePolicy::NoStore)
    }

    pub(super) fn tls_config_key(&self) -> u64 {
        #[cfg(feature = "https")]
        {
            self.config
                .tls_config
                .as_ref()
                .map_or(0, |arc| Arc::as_ptr(arc) as usize as u64)
        }
        #[cfg(not(feature = "https"))]
        {
            0
        }
    }
}
