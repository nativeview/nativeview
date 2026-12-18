//! Off-UI `http://` and `https://` [`nativeview_resources::AssetSource`] for [`crate::ImageCache`].
//!
//! Delegates all HTTP/1.1 framing, `rustls` TLS (`https` feature), DNS-rebinding defense,
//! redirect validation, streaming decompression, and SSRF filtering to [`nativeview_http::HttpClient`]
//! — eliminating HTTP stack duplication while preserving an injectable [`HttpImageTransport`] trait
//! for custom OS stacks or deterministic tests.

use std::sync::Arc;
use std::time::Duration;

pub use nativeview_http::SsrfPolicy;
use nativeview_http::{
    HttpClient, HttpClientConfig, HttpError, HttpHeader, HttpMethod, HttpRequest,
};
use nativeview_resources::{AssetError, AssetPayload, AssetSource, DEFAULT_MAX_ASSET_BYTES};
use nativeview_abi::strip_prefix_ignore_ascii_case;

use crate::policy::{HTTP_CONNECT_TIMEOUT_MS, HTTP_READ_TIMEOUT_MS, MAX_HTTP_REDIRECTS, MAX_IMAGE_URL_BYTES};

/// Pluggable synchronous HTTP/HTTPS transport used by [`HttpImageAssetSource`].
pub trait HttpImageTransport: Send + Sync + std::fmt::Debug {
    /// Fetches raw encoded image bytes for `url`, refusing responses exceeding `max_bytes`.
    fn fetch(&self, url: &str, max_bytes: usize) -> Result<AssetPayload, AssetError>;
}

/// Synchronous HTTP/1.1 transport backed by [`nativeview_http::HttpClient`] (and `rustls` when
/// the `https` crate feature is enabled).
#[derive(Debug, Clone)]
pub struct StdHttpTransport {
    connect_timeout: Duration,
    read_timeout: Duration,
    max_redirects: u32,
    ssrf_policy: SsrfPolicy,
}

impl Default for StdHttpTransport {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_millis(u64::from(HTTP_CONNECT_TIMEOUT_MS)),
            read_timeout: Duration::from_millis(u64::from(HTTP_READ_TIMEOUT_MS)),
            max_redirects: MAX_HTTP_REDIRECTS,
            // Fail-closed SSRF default: blocks loopback, RFC 1918 LAN, CGNAT, cloud metadata
            // (169.254.169.254), ULA, multicast, and non-HTTP schemes. Local loopback dev servers
            // and tests must opt in explicitly via `with_ssrf_policy(SsrfPolicy::AllowLoopback)`.
            ssrf_policy: SsrfPolicy::BlockNonGlobal,
        }
    }
}

impl StdHttpTransport {
    /// Creates a transport with explicit connect/read timeouts and redirect ceiling.
    ///
    /// Defaults to fail-closed [`SsrfPolicy::BlockNonGlobal`]; opt into loopback explicitly via
    /// [`Self::with_ssrf_policy`] for local dev servers or tests.
    pub const fn new(connect_timeout: Duration, read_timeout: Duration, max_redirects: u32) -> Self {
        Self {
            connect_timeout,
            read_timeout,
            max_redirects,
            ssrf_policy: SsrfPolicy::BlockNonGlobal,
        }
    }

    /// Configures the [`SsrfPolicy`] enforced on every initial request and redirect hop.
    ///
    /// Defaults to [`SsrfPolicy::BlockNonGlobal`]; pass [`SsrfPolicy::AllowLoopback`] for local
    /// loopback tests or explicit local developer servers.
    #[must_use]
    pub const fn with_ssrf_policy(mut self, ssrf_policy: SsrfPolicy) -> Self {
        self.ssrf_policy = ssrf_policy;
        self
    }

    /// Returns the active [`SsrfPolicy`].
    #[must_use]
    pub const fn ssrf_policy(&self) -> SsrfPolicy {
        self.ssrf_policy
    }
}

impl HttpImageTransport for StdHttpTransport {
    fn fetch(&self, url: &str, max_bytes: usize) -> Result<AssetPayload, AssetError> {
        let total_timeout = self.connect_timeout.saturating_add(self.read_timeout);
        let client = HttpClient::with_config(HttpClientConfig {
            ssrf_policy: self.ssrf_policy,
            connect_timeout: self.connect_timeout,
            read_timeout: Some(self.read_timeout),
            default_timeout: total_timeout,
            max_redirects: self.max_redirects,
            max_response_bytes: max_bytes,
            max_url_bytes: MAX_IMAGE_URL_BYTES,
            user_agent: "nativeview-image/0.1".to_owned(),
            accept_compressed: true,
            ..HttpClientConfig::default()
        });

        let req = HttpRequest {
            method: HttpMethod::Get,
            url: url.trim().to_owned(),
            headers: vec![HttpHeader {
                name: "Accept".to_owned(),
                value: "image/*,*/*;q=0.5".to_owned(),
            }],
            body: Vec::new(),
            // Use `HttpClientConfig::default_timeout` (`connect_timeout + read_timeout`) and
            // `HttpClientConfig::max_response_bytes` (`max_bytes`) directly without `u32` truncation.
            timeout_ms: 0,
            max_response_bytes: 0,
            follow_redirects: true,
        };

        let resp = client.send(&req).map_err(map_http_error)?;
        if !(200..300).contains(&resp.status) {
            return Err(if resp.status == 404 {
                AssetError::NotFound
            } else {
                AssetError::Io(format!("HTTP status {}", resp.status))
            });
        }
        let content_type = resp.header("content-type").map(str::to_owned);
        if let Some(ref ct) = content_type
            && is_non_image_error_content_type(ct)
        {
            return Err(AssetError::Unsupported);
        }
        Ok(match content_type {
            Some(ct) => AssetPayload::with_media_type(resp.body, ct),
            None => AssetPayload::new(resp.body),
        })
    }
}

fn map_http_error(err: HttpError) -> AssetError {
    match err {
        HttpError::InvalidUrl(msg) | HttpError::InvalidHeader(msg) => AssetError::InvalidUri(msg),
        HttpError::SchemeBlocked(_) | HttpError::UnsupportedHttps => AssetError::Unsupported,
        HttpError::SsrfBlocked { host, addr } => {
            AssetError::InvalidUri(format!("SSRF blocked for '{host}' ({addr})"))
        }
        HttpError::ResponseTooLarge { size, limit } => AssetError::TooLarge { size, limit },
        other => AssetError::Io(other.to_string()),
    }
}

fn is_non_image_error_content_type(ct: &str) -> bool {
    let mime = ct.split(';').next().unwrap_or(ct).trim();
    strip_prefix_ignore_ascii_case(mime, "text/html").is_some()
}

/// [`AssetSource`] loading `http://` and `https://` image URLs over an [`HttpImageTransport`].
#[derive(Debug)]
pub struct HttpImageAssetSource {
    transport: Arc<dyn HttpImageTransport>,
    max_bytes: usize,
}

impl Default for HttpImageAssetSource {
    fn default() -> Self {
        Self::new(Arc::new(StdHttpTransport::default()))
    }
}

impl HttpImageAssetSource {
    /// Creates an `http://`/`https://` [`AssetSource`] backed by `transport`.
    pub fn new(transport: Arc<dyn HttpImageTransport>) -> Self {
        Self { transport, max_bytes: DEFAULT_MAX_ASSET_BYTES }
    }

    /// Caps the maximum accepted response body in bytes.
    pub fn with_max_bytes(mut self, max_bytes: usize) -> Self {
        self.max_bytes = max_bytes;
        self
    }
}

impl AssetSource for HttpImageAssetSource {
    fn name(&self) -> &'static str {
        "http-image"
    }

    #[inline]
    fn can_load(&self, uri: &str) -> bool {
        let trimmed = uri.trim();
        strip_prefix_ignore_ascii_case(trimmed, "http://").is_some()
            || strip_prefix_ignore_ascii_case(trimmed, "https://").is_some()
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        self.can_load(uri).then(|| self.transport.fetch(uri.trim(), self.max_bytes))
    }
}
