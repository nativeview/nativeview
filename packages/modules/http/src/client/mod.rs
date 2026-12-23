//! Unified SSRF-hardened pooled HTTP/1.1 + `rustls` client (`HttpClient`) supporting keep-alive
//! connection pooling, dead-socket auto-retry, credit-gated streaming, RFC 9111 caching,
//! RFC 6265 cookies, W3C trace propagation, and per-phase [`HttpTransactionMetrics`].

mod dial;
mod execute;
#[cfg(feature = "https")]
mod tls;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::cache::{CookieJar, HttpCacheStore};
use crate::error::HttpError;
use crate::framing::validate_method_token;
use crate::policy::{
    DEFAULT_CONNECT_TIMEOUT_MS, DEFAULT_TIMEOUT_MS, MAX_REDIRECTS, MAX_RESPONSE_BYTES,
    MAX_URL_BYTES,
};
use crate::pool::{
    ConnectionPool, DEFAULT_IDLE_TTL, DEFAULT_MAX_IDLE_PER_HOST, DEFAULT_MAX_IDLE_TOTAL,
};
use crate::session::metrics::inject_w3c_trace_headers;
use crate::session::{build_session_cache, build_session_cookies, merge_session_headers};
use crate::spec::{
    HttpCacheConfig, HttpCachePolicy, HttpCookie, HttpCookieConfig, HttpHeader,
    HttpRedirectPolicy, HttpRequest, HttpResponse, HttpTracePropagation,
};
use crate::ssrf::{SchemePolicy, SsrfPolicy};
use crate::streaming::reader::HttpResponseStream;
use crate::url::{ParsedUrl, parse_url, validate_header_name, validate_header_value};

#[cfg(feature = "https")]
pub use tls::tls_config_with_roots;
#[cfg(feature = "https")]
pub(crate) use tls::tls_config_with_extra_pem;

const MAX_EFFECTIVE_TIMEOUT: Duration = Duration::from_secs(365 * 86_400);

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
            #[cfg(feature = "https")]
            tls_config: None,
        }
    }
}

/// Unified SSRF-hardened pooled HTTP/1.1 + `rustls` client.
#[derive(Debug, Clone)]
pub struct HttpClient {
    pub(super) config: HttpClientConfig,
    pub(super) pool: Arc<ConnectionPool>,
    pub(super) cache: Option<Arc<HttpCacheStore>>,
    pub(super) cookies: Option<Arc<CookieJar>>,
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
            cache,
            cookies,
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

    /// Drops all idle pooled keep-alive connections.
    pub fn clear_pool(&self) {
        self.pool.clear();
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
        self.send_cancellable_with_upload_progress(req, cancel, None)
    }

    /// Opens an incremental streaming response without buffering the body in RAM.
    pub fn open_response_stream(
        &self,
        req: &HttpRequest,
        cancel: &AtomicBool,
    ) -> Result<HttpResponseStream, HttpError> {
        let arc_cancel = Arc::new(AtomicBool::new(cancel.load(Ordering::Acquire)));
        self.open_response_stream_internal(req, arc_cancel, None, false)
    }

    /// Opens an incremental streaming response bound to a shared `Arc<AtomicBool>` cancellation flag.
    pub fn open_response_stream_cancellable(
        &self,
        req: &HttpRequest,
        cancel: Arc<AtomicBool>,
    ) -> Result<HttpResponseStream, HttpError> {
        self.open_response_stream_internal(req, cancel, None, false)
    }

    pub(super) fn resolve_timeouts(
        &self,
        req: &HttpRequest,
    ) -> Result<(Instant, Duration, Option<Duration>), HttpError> {
        let total_timeout = if req.timeout_ms == 0 {
            self.config.default_timeout
        } else {
            Duration::from_millis(u64::from(req.timeout_ms))
        };
        let connect_timeout = if req.connect_timeout_ms == 0 {
            self.config.connect_timeout
        } else {
            Duration::from_millis(u64::from(req.connect_timeout_ms))
        };
        let read_timeout = if req.read_timeout_ms == 0 {
            self.config.read_timeout
        } else {
            Some(Duration::from_millis(u64::from(req.read_timeout_ms)))
        };
        let now = Instant::now();
        let deadline = now
            .checked_add(total_timeout)
            .or_else(|| now.checked_add(MAX_EFFECTIVE_TIMEOUT))
            .ok_or_else(|| HttpError::Timeout("HTTP timeout exceeds system clock range".into()))?;
        Ok((deadline, connect_timeout, read_timeout))
    }

    pub(super) fn resolve_redirect_policy(&self, req: &HttpRequest) -> (bool, u32) {
        match req.redirect_policy_override {
            Some(HttpRedirectPolicy::Manual) => (false, 0),
            Some(HttpRedirectPolicy::Follow { max_hops }) => (true, max_hops),
            None => (req.follow_redirects, self.config.max_redirects),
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

    pub(super) fn attach_cookies_for_hop(
        &self,
        parsed: &ParsedUrl,
        headers: &mut Vec<HttpHeader>,
    ) {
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
