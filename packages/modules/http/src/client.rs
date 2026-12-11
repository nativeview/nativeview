//! Unified SSRF-hardened synchronous HTTP/1.1 + `rustls` client (`HttpClient`).
//!
//! Shared across `nativeview-http` (`DirectHttpEngine`), `nativeview-image` (`StdHttpTransport`),
//! and Companion manifest / guest asset fetching — eliminating HTTP stack duplication and
//! enforcing consistent SSRF, DNS-rebinding, per-hop redirect, and decompression-bomb defenses.

use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::error::HttpError;
use crate::policy::{DEFAULT_CONNECT_TIMEOUT_MS, DEFAULT_TIMEOUT_MS, MAX_REDIRECTS, MAX_RESPONSE_BYTES, MAX_URL_BYTES};
use crate::spec::{HttpHeader, HttpMethod, HttpRequest, HttpResponse};
use crate::ssrf::{SchemePolicy, SsrfPolicy, validate_resolved_addrs, validate_scheme};
use crate::url::{is_sensitive_redirect_header, parse_url, resolve_redirect, ParsedUrl};
use crate::framing::{CancellableStream, ExchangeParams, exchange_http1};

/// Configuration for [`HttpClient`].
#[derive(Debug, Clone)]
pub struct HttpClientConfig {
    /// SSRF IP allow/deny policy (defaults to [`SsrfPolicy::BlockNonGlobal`]).
    pub ssrf_policy: SsrfPolicy,
    /// Scheme allow policy (defaults to [`SchemePolicy::HttpAndHttps`]).
    pub scheme_policy: SchemePolicy,
    /// TCP connect timeout per dial attempt (default `10 s`).
    pub connect_timeout: Duration,
    /// Default total request timeout when [`HttpRequest::timeout_ms`] is `0` (default `15 s`).
    pub default_timeout: Duration,
    /// Maximum 3xx redirect hops followed when [`HttpRequest::follow_redirects`] is `true`
    /// (clamped to [`MAX_REDIRECTS`]).
    pub max_redirects: u32,
    /// Hard response body ceiling in bytes (clamped to [`MAX_RESPONSE_BYTES`]).
    pub max_response_bytes: usize,
    /// Maximum accepted URL length in bytes (default [`MAX_URL_BYTES`]).
    pub max_url_bytes: usize,
    /// Default `User-Agent` header sent when the caller does not supply one.
    pub user_agent: String,
    /// When `true` (default), advertises `Accept-Encoding: br, gzip, deflate` and transparently
    /// stream-decompresses responses under the active byte cap unless the caller supplies an
    /// explicit `Accept-Encoding` header.
    pub accept_compressed: bool,
}

impl Default for HttpClientConfig {
    fn default() -> Self {
        Self {
            ssrf_policy: SsrfPolicy::BlockNonGlobal,
            scheme_policy: SchemePolicy::HttpAndHttps,
            connect_timeout: Duration::from_millis(u64::from(DEFAULT_CONNECT_TIMEOUT_MS)),
            default_timeout: Duration::from_millis(u64::from(DEFAULT_TIMEOUT_MS)),
            max_redirects: MAX_REDIRECTS,
            max_response_bytes: MAX_RESPONSE_BYTES as usize,
            max_url_bytes: MAX_URL_BYTES as usize,
            user_agent: "nativeview-http/0.1".to_owned(),
            accept_compressed: true,
        }
    }
}

/// Unified SSRF-hardened synchronous HTTP/1.1 + `rustls` client.
#[derive(Debug, Clone)]
pub struct HttpClient {
    config: HttpClientConfig,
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
        Self {
            config: HttpClientConfig::default(),
        }
    }

    /// Creates an [`HttpClient`] with explicit [`HttpClientConfig`].
    #[must_use]
    pub fn with_config(config: HttpClientConfig) -> Self {
        Self { config }
    }

    /// Creates an [`HttpClient`] with the given [`SsrfPolicy`] and default bounds.
    #[must_use]
    pub fn with_ssrf_policy(ssrf_policy: SsrfPolicy) -> Self {
        Self {
            config: HttpClientConfig {
                ssrf_policy,
                ..HttpClientConfig::default()
            },
        }
    }

    /// Returns a reference to the active [`HttpClientConfig`].
    #[must_use]
    pub fn config(&self) -> &HttpClientConfig {
        &self.config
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
        if cancel.load(Ordering::Relaxed) {
            return Err(HttpError::Cancelled);
        }

        let total_timeout = if req.timeout_ms == 0 {
            self.config.default_timeout
        } else {
            Duration::from_millis(u64::from(req.timeout_ms))
        };
        let deadline = Instant::now() + total_timeout;

        let hard_cap = self.config.max_response_bytes.min(MAX_RESPONSE_BYTES as usize);
        let max_bytes = if req.max_response_bytes == 0 {
            hard_cap
        } else {
            (req.max_response_bytes as usize).min(hard_cap)
        };
        let max_redirects = self.config.max_redirects.min(MAX_REDIRECTS);

        let mut current = parse_url(&req.url, self.config.max_url_bytes)?;
        let mut method = req.method;
        let mut headers: Vec<HttpHeader> = req.headers.clone();
        let mut body: &[u8] = &req.body;

        for hop in 0..=max_redirects {
            if cancel.load(Ordering::Relaxed) {
                return Err(HttpError::Cancelled);
            }
            validate_scheme(current.is_https, self.config.scheme_policy)?;
            #[cfg(not(feature = "https"))]
            if current.is_https {
                return Err(HttpError::UnsupportedHttps);
            }

            let stream = self.resolve_and_connect(&current, deadline, cancel)?;
            let cancel_stream = CancellableStream::new(stream, deadline, cancel);
            let params = ExchangeParams {
                method,
                parsed: &current,
                headers: &headers,
                body,
                user_agent: &self.config.user_agent,
                accept_compressed: self.config.accept_compressed,
                max_bytes,
                deadline,
                cancel,
            };

            let raw = if current.is_https {
                self.exchange_https(cancel_stream, &params)?
            } else {
                exchange_http1(cancel_stream, &params)?
            };

            if req.follow_redirects && matches!(raw.status, 301 | 302 | 303 | 307 | 308) {
                if hop == max_redirects {
                    return Err(HttpError::TooManyRedirects { limit: max_redirects });
                }
                let Some(loc) = raw.location.as_deref() else {
                    return Err(HttpError::MalformedResponse(format!(
                        "HTTP {} redirect missing Location header",
                        raw.status
                    )));
                };
                let next = resolve_redirect(&current, loc, self.config.max_url_bytes)?;
                validate_scheme(next.is_https, self.config.scheme_policy)?;

                // Cross-origin redirect: strip credential headers unconditionally.
                if !current.same_origin(&next) {
                    headers.retain(|h| !is_sensitive_redirect_header(&h.name));
                }

                // RFC 9110 §15.4 method/body rewrite on 303 (or 301/302 POST).
                if raw.status == 303
                    || (matches!(raw.status, 301 | 302) && method == HttpMethod::Post)
                {
                    method = HttpMethod::Get;
                    body = &[];
                    headers.retain(|h| {
                        !h.name.eq_ignore_ascii_case("content-type")
                            && !h.name.eq_ignore_ascii_case("content-length")
                    });
                }
                current = next;
                continue;
            }

            return Ok(HttpResponse {
                status: raw.status,
                headers: raw.headers,
                body: raw.body,
                final_url: current.to_url_string(),
            });
        }

        Err(HttpError::TooManyRedirects { limit: max_redirects })
    }

    /// Resolves DNS once, validates EVERY resolved `IpAddr` against [`SsrfPolicy`], and connects
    /// `TcpStream::connect_timeout` directly to the validated `SocketAddr` (DNS-rebinding defense).
    fn resolve_and_connect(
        &self,
        parsed: &ParsedUrl,
        deadline: Instant,
        cancel: &AtomicBool,
    ) -> Result<TcpStream, HttpError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(HttpError::Cancelled);
        }
        let addrs: Vec<SocketAddr> = (parsed.host.as_str(), parsed.port)
            .to_socket_addrs()
            .map_err(|e| HttpError::Io(format!("DNS resolution failed for '{}': {e}", parsed.host)))?
            .collect();

        // Validate EVERY resolved IP before connecting to any address.
        validate_resolved_addrs(&parsed.host, &addrs, self.config.ssrf_policy)?;

        let mut last_err = None;
        for addr in addrs {
            if cancel.load(Ordering::Relaxed) {
                return Err(HttpError::Cancelled);
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Err(HttpError::Timeout("HTTP connect deadline exceeded".into()));
            };
            let connect_wait = remaining.min(self.config.connect_timeout).max(Duration::from_millis(1));
            match TcpStream::connect_timeout(&addr, connect_wait) {
                Ok(stream) => {
                    let rem = deadline
                        .checked_duration_since(Instant::now())
                        .unwrap_or(Duration::from_millis(1));
                    // Use a short socket timeout slice so `CancellableStream` checks cooperative
                    // cancellation and total deadlines cleanly even on stalled servers.
                    let slice = rem.min(Duration::from_millis(100)).max(Duration::from_millis(1));
                    let _ = stream.set_read_timeout(Some(slice));
                    let _ = stream.set_write_timeout(Some(slice));
                    return Ok(stream);
                }
                Err(err) => last_err = Some(err),
            }
        }

        if let Some(err) = last_err {
            if matches!(err.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) {
                return Err(HttpError::Timeout(format!(
                    "TCP connect to {}:{} timed out: {err}",
                    parsed.host, parsed.port
                )));
            }
            return Err(HttpError::Io(format!(
                "TCP connect to {}:{} failed: {err}",
                parsed.host, parsed.port
            )));
        }
        Err(HttpError::Io(format!(
            "TCP connect to {}:{} failed: no resolved addresses",
            parsed.host, parsed.port
        )))
    }

    #[cfg(feature = "https")]
    fn exchange_https(
        &self,
        stream: CancellableStream<'_, TcpStream>,
        params: &ExchangeParams<'_>,
    ) -> Result<crate::framing::RawResponse, HttpError> {
        use std::sync::{Arc, OnceLock};

        static TLS_CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
        let cfg = TLS_CONFIG.get_or_init(|| {
            let mut roots = rustls::RootCertStore::empty();
            for cert in rustls_native_certs::load_native_certs().certs {
                let _ = roots.add(cert);
            }
            Arc::new(
                rustls::ClientConfig::builder()
                    .with_root_certificates(roots)
                    .with_no_client_auth(),
            )
        });
        let server_name = rustls::pki_types::ServerName::try_from(params.parsed.host.clone())
            .map_err(|_| HttpError::InvalidUrl(format!("invalid TLS SNI host '{}'", params.parsed.host)))?;
        let conn = rustls::ClientConnection::new(Arc::clone(cfg), server_name)
            .map_err(|e| HttpError::Io(format!("TLS init failed: {e}")))?;
        let tls = rustls::StreamOwned::new(conn, stream);
        exchange_http1(tls, params)
    }

    #[cfg(not(feature = "https"))]
    fn exchange_https(
        &self,
        _stream: CancellableStream<'_, TcpStream>,
        _params: &ExchangeParams<'_>,
    ) -> Result<crate::framing::RawResponse, HttpError> {
        Err(HttpError::UnsupportedHttps)
    }
}
