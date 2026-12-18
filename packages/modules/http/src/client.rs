//! Unified SSRF-hardened synchronous HTTP/1.1 + `rustls` client (`HttpClient`).
//!
//! Shared across `nativeview-http` (`DirectHttpEngine`), `nativeview-image` (`StdHttpTransport`),
//! and Companion manifest / guest asset fetching — eliminating HTTP stack duplication and
//! enforcing consistent SSRF, DNS-rebinding, per-hop redirect, and decompression-bomb defenses.

use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
#[cfg(feature = "https")]
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::connect::connect_interruptible;
use crate::error::HttpError;
use crate::framing::{
    CancellableStream, ExchangeParams, downcast_http_io_err, exchange_http1,
};
use crate::policy::{DEFAULT_CONNECT_TIMEOUT_MS, DEFAULT_TIMEOUT_MS, MAX_REDIRECTS, MAX_RESPONSE_BYTES, MAX_URL_BYTES};
use crate::spec::{HttpHeader, HttpMethod, HttpRequest, HttpResponse};
use crate::ssrf::{
    SchemePolicy, SsrfPolicy, is_loopback_ip, validate_resolved_addrs, validate_scheme_for_host,
};
use crate::url::{
    ParsedUrl, is_sensitive_redirect_header, parse_url, resolve_redirect, validate_header_name,
    validate_header_value,
};

/// Upper bound used when a caller supplies an extreme `Duration` (e.g. `Duration::MAX`) that
/// would overflow `Instant::checked_add`.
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
    /// Optional per-read idle timeout enforced on response reads (default `None`; only total
    /// request timeout applies unless set).
    pub read_timeout: Option<Duration>,
    /// Default total request timeout when [`HttpRequest::timeout_ms`] is `0` (default `15 s`).
    pub default_timeout: Duration,
    /// Maximum 3xx redirect hops followed when [`HttpRequest::follow_redirects`] is `true`
    /// (default [`MAX_REDIRECTS`]).
    pub max_redirects: u32,
    /// Hard response body ceiling in bytes (default [`MAX_RESPONSE_BYTES`] = 16 MiB).
    ///
    /// Per-request [`HttpRequest::max_response_bytes`] values are bounded by this ceiling when
    /// non-zero, so Direct-FFI untrusted callers cannot exceed the client's configured cap while
    /// trusted callers (such as `nativeview-image`) can opt into higher limits explicitly.
    pub max_response_bytes: usize,
    /// Maximum accepted URL length in bytes (default [`MAX_URL_BYTES`]).
    pub max_url_bytes: usize,
    /// Default `User-Agent` header sent when the caller does not supply one.
    pub user_agent: String,
    /// When `true` (default), advertises `Accept-Encoding: br, gzip, deflate` and transparently
    /// stream-decompresses responses under the active byte cap unless the caller supplies an
    /// explicit `Accept-Encoding` header.
    pub accept_compressed: bool,
    /// Optional custom `rustls::ClientConfig` (e.g. custom private CA or self-signed test roots).
    /// When `None`, uses the OS system roots with `ring` and `http/1.1` ALPN.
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
            user_agent: "nativeview-http/0.1".to_owned(),
            accept_compressed: true,
            #[cfg(feature = "https")]
            tls_config: None,
        }
    }
}

/// Builds a `rustls::ClientConfig` backed by the `ring` crypto provider, safe default protocol
/// versions (TLS 1.2 + TLS 1.3), `http/1.1` ALPN, and the supplied `roots`.
#[cfg(feature = "https")]
pub fn tls_config_with_roots(
    roots: rustls::RootCertStore,
) -> Result<Arc<rustls::ClientConfig>, HttpError> {
    let builder = tls_builder(ring_provider())?.with_root_certificates(roots);
    Ok(finish_tls_config(builder))
}

#[cfg(feature = "https")]
fn ring_provider() -> Arc<rustls::crypto::CryptoProvider> {
    #[allow(deprecated)]
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

#[cfg(feature = "https")]
fn tls_builder(
    provider: Arc<rustls::crypto::CryptoProvider>,
) -> Result<rustls::ConfigBuilder<rustls::ClientConfig, rustls::WantsVerifier>, HttpError> {
    rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| HttpError::Io(format!("TLS protocol version init failed: {e}")))
}

#[cfg(feature = "https")]
fn finish_tls_config(
    builder: rustls::ConfigBuilder<rustls::ClientConfig, rustls::client::WantsClientCert>,
) -> Arc<rustls::ClientConfig> {
    let mut cfg = builder.with_no_client_auth();
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    Arc::new(cfg)
}

#[cfg(feature = "https")]
fn default_tls_config() -> Result<Arc<rustls::ClientConfig>, HttpError> {
    use std::sync::Mutex;

    static TLS_CONFIG: Mutex<Option<Arc<rustls::ClientConfig>>> = Mutex::new(None);
    {
        let guard = TLS_CONFIG.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cfg) = guard.as_ref() {
            return Ok(Arc::clone(cfg));
        }
    }

    let cfg = platform_tls_config()?;
    let mut guard = TLS_CONFIG.lock().unwrap_or_else(|e| e.into_inner());
    let cached = guard.get_or_insert(cfg);
    Ok(Arc::clone(cached))
}

#[cfg(all(feature = "https", target_os = "ios"))]
fn platform_tls_config() -> Result<Arc<rustls::ClientConfig>, HttpError> {
    let provider = ring_provider();
    let verifier = crate::ios_trust::IosTrust(provider.signature_verification_algorithms);
    let builder = tls_builder(provider)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier));
    Ok(finish_tls_config(builder))
}

#[cfg(all(feature = "https", not(target_os = "ios")))]
fn platform_tls_config() -> Result<Arc<rustls::ClientConfig>, HttpError> {
    #[cfg(target_os = "android")]
    let roots = android_system_roots(
        std::path::Path::new("/apex/com.android.conscrypt/cacerts"),
        std::path::Path::new("/system/etc/security/cacerts"),
    )?;
    #[cfg(not(target_os = "android"))]
    let roots = native_root_store(rustls_native_certs::load_native_certs())?;
    tls_config_with_roots(roots)
}

#[cfg(all(feature = "https", any(target_os = "android", all(test, not(target_os = "ios")))))]
fn android_system_roots(
    conscrypt: &std::path::Path,
    system: &std::path::Path,
) -> Result<rustls::RootCertStore, HttpError> {
    // Android 14 moved updatable system roots to Conscrypt. Only look in the
    // system partition on devices without the Conscrypt store.
    let directory = match conscrypt.try_exists() {
        Ok(true) => conscrypt,
        Ok(false) => system,
        Err(err) => {
            return Err(HttpError::Io(format!(
                "failed to locate Android TLS roots: {err}"
            )));
        }
    };
    native_root_store(rustls_native_certs::load_certs_from_paths(
        None,
        Some(directory),
    ))
}

#[cfg(all(feature = "https", not(target_os = "ios")))]
fn native_root_store(
    native: rustls_native_certs::CertificateResult,
) -> Result<rustls::RootCertStore, HttpError> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(native.certs);
    if roots.is_empty() {
        let detail = native
            .errors
            .first()
            .map(ToString::to_string)
            .unwrap_or_else(|| "no native root certificates found".to_owned());
        return Err(HttpError::Io(format!(
            "failed to load native TLS root certificates: {detail}"
        )));
    }

    Ok(roots)
}

#[cfg(all(test, feature = "https", not(target_os = "ios")))]
#[test]
fn android_roots_prefer_conscrypt_and_fail_closed_when_it_has_no_usable_roots() {
    use nativeview_test_support::loader_common::TempDirGuard;
    use std::fs;

    let tmp = TempDirGuard::new("android-http-trust");
    let system = tmp.path().join("system");
    let conscrypt = tmp.path().join("conscrypt");
    let install_root = |directory: &std::path::Path, subject: &str| {
        let cert = rcgen::generate_simple_self_signed(vec![subject.to_owned()]).unwrap();
        fs::write(directory.join("deadbeef.0"), cert.cert.pem()).unwrap();
        let mut expected = rustls::RootCertStore::empty();
        expected.add(cert.cert.der().clone()).unwrap();
        expected.roots
    };

    assert!(android_system_roots(&conscrypt, &system).is_err());
    fs::create_dir(&system).unwrap();
    let system_roots = install_root(&system, "system.example");
    assert_eq!(
        android_system_roots(&conscrypt, &system).unwrap().roots,
        system_roots
    );

    fs::create_dir(&conscrypt).unwrap();
    assert!(android_system_roots(&conscrypt, &system).is_err());
    fs::write(conscrypt.join("bad.0"), "not a certificate").unwrap();
    assert!(android_system_roots(&conscrypt, &system).is_err());
    let conscrypt_roots = install_root(&conscrypt, "conscrypt.example");
    assert_eq!(
        android_system_roots(&conscrypt, &system).unwrap().roots,
        conscrypt_roots
    );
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
        let now = Instant::now();
        let deadline = now
            .checked_add(total_timeout)
            .or_else(|| now.checked_add(MAX_EFFECTIVE_TIMEOUT))
            .ok_or_else(|| HttpError::Timeout("HTTP timeout exceeds system clock range".into()))?;

        let hard_cap = self.config.max_response_bytes;
        let max_bytes = if req.max_response_bytes == 0 {
            hard_cap
        } else {
            (req.max_response_bytes as usize).min(hard_cap)
        };
        let max_redirects = self.config.max_redirects;

        let mut current = parse_url(&req.url, self.config.max_url_bytes)?;
        // Validate every request header and configured User-Agent before DNS resolution or dialing.
        for h in &req.headers {
            validate_header_name(&h.name)?;
            validate_header_value(&h.value)?;
        }
        if !self.config.user_agent.is_empty() {
            validate_header_value(&self.config.user_agent)?;
        }

        let mut method = req.method;
        let mut headers: Vec<HttpHeader> = req.headers.clone();
        let mut body: &[u8] = &req.body;

        for hop in 0..=max_redirects {
            if cancel.load(Ordering::Acquire) {
                return Err(HttpError::Cancelled);
            }
            validate_scheme_for_host(current.is_https, &current.host, self.config.scheme_policy)?;
            #[cfg(not(feature = "https"))]
            if current.is_https {
                return Err(HttpError::UnsupportedHttps);
            }

            let stream = self.resolve_and_connect(&current, deadline, cancel)?;
            let cancel_stream =
                CancellableStream::new(stream, deadline, self.config.read_timeout, cancel);
            let params = ExchangeParams {
                method,
                parsed: &current,
                headers: &headers,
                body,
                user_agent: &self.config.user_agent,
                accept_compressed: self.config.accept_compressed,
                follow_redirects: req.follow_redirects,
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
                validate_scheme_for_host(next.is_https, &next.host, self.config.scheme_policy)?;

                // Cross-origin redirect: strip credential headers unconditionally.
                if !current.same_origin(&next) {
                    headers.retain(|h| !is_sensitive_redirect_header(&h.name));
                }

                // RFC 9110 §15.4: on 303 (preserving HEAD) or 301/302 POST, switch to GET, drop
                // request body, and strip payload representation headers.
                if raw.status == 303
                    || (matches!(raw.status, 301 | 302) && method == HttpMethod::Post)
                {
                    if method != HttpMethod::Head {
                        method = HttpMethod::Get;
                    }
                    body = &[];
                    headers.retain(|h| {
                        !h.name.eq_ignore_ascii_case("content-type")
                            && !h.name.eq_ignore_ascii_case("content-length")
                            && !h.name.eq_ignore_ascii_case("content-encoding")
                            && !h.name.eq_ignore_ascii_case("content-language")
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
    /// directly to the validated `SocketAddr` (DNS-rebinding defense) with interruptible polling.
    fn resolve_and_connect(
        &self,
        parsed: &ParsedUrl,
        deadline: Instant,
        cancel: &AtomicBool,
    ) -> Result<TcpStream, HttpError> {
        if cancel.load(Ordering::Acquire) {
            return Err(HttpError::Cancelled);
        }
        let addrs: Vec<SocketAddr> = (parsed.host.as_str(), parsed.port)
            .to_socket_addrs()
            .map_err(|e| HttpError::Io(format!("DNS resolution failed for '{}': {e}", parsed.host)))?
            .collect();

        // Validate EVERY resolved IP before connecting to any address.
        validate_resolved_addrs(&parsed.host, &addrs, self.config.ssrf_policy)?;
        if !parsed.is_https && self.config.scheme_policy == SchemePolicy::HttpsOrLoopbackHttp {
            for addr in &addrs {
                if !is_loopback_ip(addr.ip()) {
                    return Err(HttpError::SchemeBlocked(format!(
                        "plaintext http:// resolved '{}' to non-loopback address {}",
                        parsed.host,
                        addr.ip()
                    )));
                }
            }
        }

        let mut last_err = None;
        for addr in addrs {
            if cancel.load(Ordering::Acquire) {
                return Err(HttpError::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(HttpError::Timeout("HTTP connect deadline exceeded".into()));
            }
            match connect_interruptible(addr, self.config.connect_timeout, deadline, cancel) {
                Ok(stream) => {
                    let rem = deadline
                        .checked_duration_since(Instant::now())
                        .unwrap_or(Duration::from_millis(1));
                    // Use a short socket timeout slice so `CancellableStream` checks cooperative
                    // cancellation, per-read timeouts, and total deadlines cleanly even on stalled servers.
                    let max_slice = self
                        .config
                        .read_timeout
                        .map_or(Duration::from_millis(100), |rt| {
                            rt.min(Duration::from_millis(100))
                        });
                    let slice = rem.min(max_slice).max(Duration::from_millis(1));
                    let _ = stream.set_read_timeout(Some(slice));
                    let _ = stream.set_write_timeout(Some(slice));
                    return Ok(stream);
                }
                Err(err) => {
                    if let Some(http_err) = downcast_http_io_err(&err) {
                        return Err(http_err);
                    }
                    if cancel.load(Ordering::Acquire) {
                        return Err(HttpError::Cancelled);
                    }
                    last_err = Some(err);
                }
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
        let cfg = match self.config.tls_config {
            Some(ref custom) => Arc::clone(custom),
            None => default_tls_config()?,
        };
        let server_name = rustls::pki_types::ServerName::try_from(params.parsed.host.clone())
            .map_err(|_| HttpError::InvalidUrl(format!("invalid TLS SNI host '{}'", params.parsed.host)))?;
        let conn = rustls::ClientConnection::new(cfg, server_name)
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
