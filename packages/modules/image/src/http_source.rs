//! Off-UI `http://` and `https://` [`nativeview_resources::AssetSource`] for [`crate::ImageCache`].
//!
//! Ships a zero-extra-dependency synchronous HTTP/1.1 transport ([`StdHttpTransport`]) over
//! `std::net::TcpStream` (supporting `Content-Length`, `Transfer-Encoding: chunked`, strict
//! redirect/size caps, and connect/read timeouts) plus optional `rustls` TLS (`https` feature)
//! and an injectable [`HttpImageTransport`] trait for custom OS stacks or deterministic tests.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use nativeview_resources::{AssetError, AssetPayload, AssetSource, DEFAULT_MAX_ASSET_BYTES};
use nativeview_store::strip_prefix_ascii_ci;

use crate::policy::{HTTP_CONNECT_TIMEOUT_MS, HTTP_READ_TIMEOUT_MS, MAX_HTTP_REDIRECTS, MAX_IMAGE_URL_BYTES};

/// Pluggable synchronous HTTP/HTTPS transport used by [`HttpImageAssetSource`].
pub trait HttpImageTransport: Send + Sync + std::fmt::Debug {
    /// Fetches raw encoded image bytes for `url`, refusing responses exceeding `max_bytes`.
    fn fetch(&self, url: &str, max_bytes: usize) -> Result<AssetPayload, AssetError>;
}

/// Synchronous HTTP/1.1 transport backed by `std::net::TcpStream` (and `rustls` when the `https`
/// crate feature is enabled).
#[derive(Debug, Clone)]
pub struct StdHttpTransport {
    connect_timeout: Duration,
    read_timeout: Duration,
    max_redirects: u32,
}

impl Default for StdHttpTransport {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_millis(u64::from(HTTP_CONNECT_TIMEOUT_MS)),
            read_timeout: Duration::from_millis(u64::from(HTTP_READ_TIMEOUT_MS)),
            max_redirects: MAX_HTTP_REDIRECTS,
        }
    }
}

impl StdHttpTransport {
    /// Creates a transport with explicit connect/read timeouts and redirect ceiling.
    pub const fn new(connect_timeout: Duration, read_timeout: Duration, max_redirects: u32) -> Self {
        Self { connect_timeout, read_timeout, max_redirects }
    }
}

impl HttpImageTransport for StdHttpTransport {
    fn fetch(&self, url: &str, max_bytes: usize) -> Result<AssetPayload, AssetError> {
        let mut current = url.trim().to_owned();
        for _ in 0..=self.max_redirects {
            let parsed = parse_http_url(&current)?;
            let resp = self.send_once(&parsed, max_bytes)?;
            if matches!(resp.status, 301 | 302 | 303 | 307 | 308) {
                let Some(loc) = resp.location else {
                    return Err(AssetError::Io(format!("HTTP {} redirect missing Location", resp.status)));
                };
                current = resolve_redirect(&parsed, &loc)?;
                continue;
            }
            if !(200..300).contains(&resp.status) {
                return Err(if resp.status == 404 {
                    AssetError::NotFound
                } else {
                    AssetError::Io(format!("HTTP status {}", resp.status))
                });
            }
            if let Some(ref ct) = resp.content_type
                && is_non_image_error_content_type(ct)
            {
                return Err(AssetError::Unsupported);
            }
            return Ok(match resp.content_type {
                Some(ct) => AssetPayload::with_media_type(resp.body, ct),
                None => AssetPayload::new(resp.body),
            });
        }
        Err(AssetError::Io(format!("HTTP redirect limit ({}) exceeded", self.max_redirects)))
    }
}

impl StdHttpTransport {
    fn send_once(&self, parsed: &ParsedHttpUrl, max_bytes: usize) -> Result<RawHttpResponse, AssetError> {
        let stream = self.connect_tcp(&parsed.host, parsed.port)?;
        let req = format!(
            "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: nativeview-image/0.1\r\nAccept: image/*,*/*;q=0.5\r\nConnection: close\r\n\r\n",
            parsed.path_and_query, parsed.host_header
        );
        if parsed.is_https {
            self.exchange_https(stream, &parsed.host, req.as_bytes(), max_bytes)
        } else {
            exchange_io(stream, req.as_bytes(), max_bytes)
        }
    }

    fn connect_tcp(&self, host: &str, port: u16) -> Result<TcpStream, AssetError> {
        let addrs: Vec<_> = (host, port)
            .to_socket_addrs()
            .map_err(|e| AssetError::Io(format!("DNS resolution failed for {host}: {e}")))?
            .collect();
        let mut last_err = None;
        for addr in addrs {
            match TcpStream::connect_timeout(&addr, self.connect_timeout) {
                Ok(stream) => {
                    let _ = stream.set_read_timeout(Some(self.read_timeout));
                    let _ = stream.set_write_timeout(Some(self.read_timeout));
                    return Ok(stream);
                }
                Err(err) => last_err = Some(err),
            }
        }
        Err(AssetError::Io(format!(
            "TCP connect to {host}:{port} failed: {}",
            last_err.map_or_else(|| "no resolved addresses".to_owned(), |e| e.to_string())
        )))
    }

    #[cfg(feature = "https")]
    fn exchange_https(
        &self,
        stream: TcpStream,
        host: &str,
        req: &[u8],
        max_bytes: usize,
    ) -> Result<RawHttpResponse, AssetError> {
        use std::sync::OnceLock;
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
        let server_name = rustls::pki_types::ServerName::try_from(host.to_owned())
            .map_err(|_| AssetError::InvalidUri(format!("invalid TLS SNI host '{host}'")))?;
        let conn = rustls::ClientConnection::new(Arc::clone(cfg), server_name)
            .map_err(|e| AssetError::Io(format!("TLS init failed: {e}")))?;
        let tls = rustls::StreamOwned::new(conn, stream);
        exchange_io(tls, req, max_bytes)
    }

    #[cfg(not(feature = "https"))]
    fn exchange_https(
        &self,
        _stream: TcpStream,
        _host: &str,
        _req: &[u8],
        _max_bytes: usize,
    ) -> Result<RawHttpResponse, AssetError> {
        Err(AssetError::Unsupported)
    }
}

struct ParsedHttpUrl {
    is_https: bool,
    host: String,
    port: u16,
    host_header: String,
    path_and_query: String,
}

struct RawHttpResponse {
    status: u16,
    content_type: Option<String>,
    location: Option<String>,
    body: Vec<u8>,
}

fn parse_http_url(url: &str) -> Result<ParsedHttpUrl, AssetError> {
    if url.len() > MAX_IMAGE_URL_BYTES || url.bytes().any(|b| b <= 0x1F || b == 0x7F) {
        return Err(AssetError::InvalidUri("URL contains control chars or exceeds limit".into()));
    }
    let (is_https, rest) = if let Some(r) = strip_prefix_ascii_ci(url, "https://") {
        (true, r)
    } else if let Some(r) = strip_prefix_ascii_ci(url, "http://") {
        (false, r)
    } else {
        return Err(AssetError::Unsupported);
    };
    let rest = rest.split('#').next().unwrap_or(rest);
    let (authority, path_and_query) = match rest.find(['/', '?']) {
        Some(idx) => {
            let (a, tail) = rest.split_at(idx);
            if tail.starts_with('?') {
                (a, format!("/{tail}"))
            } else {
                (a, tail.to_owned())
            }
        }
        None => (rest, "/".to_owned()),
    };
    if authority.is_empty() || authority.contains('@') {
        return Err(AssetError::InvalidUri("missing host or unsupported userinfo".into()));
    }
    let default_port = if is_https { 443 } else { 80 };
    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let Some(close) = after_open.find(']') else {
            return Err(AssetError::InvalidUri("unterminated IPv6 host".into()));
        };
        let host = &after_open[..close];
        let tail = &after_open[close + 1..];
        let port = if let Some(p) = tail.strip_prefix(':') {
            p.parse::<u16>().map_err(|_| AssetError::InvalidUri("invalid port".into()))?
        } else if tail.is_empty() {
            default_port
        } else {
            return Err(AssetError::InvalidUri("invalid authority after IPv6".into()));
        };
        (host, port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        let port = p.parse::<u16>().map_err(|_| AssetError::InvalidUri("invalid port".into()))?;
        (h, port)
    } else {
        (authority, default_port)
    };
    if host.is_empty() {
        return Err(AssetError::InvalidUri("empty host".into()));
    }
    let host_header = if port == default_port {
        if host.contains(':') { format!("[{host}]") } else { host.to_owned() }
    } else if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    Ok(ParsedHttpUrl {
        is_https,
        host: host.to_owned(),
        port,
        host_header,
        path_and_query,
    })
}

fn resolve_redirect(base: &ParsedHttpUrl, location: &str) -> Result<String, AssetError> {
    let loc = location.trim();
    if strip_prefix_ascii_ci(loc, "http://").is_some() || strip_prefix_ascii_ci(loc, "https://").is_some() {
        return Ok(loc.to_owned());
    }
    let scheme = if base.is_https { "https" } else { "http" };
    if let Some(rest) = loc.strip_prefix("//") {
        return Ok(format!("{scheme}://{rest}"));
    }
    if loc.starts_with('/') {
        return Ok(format!("{scheme}://{}{loc}", base.host_header));
    }
    // Reject non-HTTP redirect schemes (e.g. `file://`, `data:`) cleanly.
    if loc.contains(':') {
        return Err(AssetError::Unsupported);
    }
    let base_dir = base.path_and_query.rsplit_once('/').map_or("/", |(d, _)| d);
    Ok(format!("{scheme}://{}{base_dir}/{loc}", base.host_header))
}

fn is_non_image_error_content_type(ct: &str) -> bool {
    let mime = ct.split(';').next().unwrap_or(ct).trim();
    strip_prefix_ascii_ci(mime, "text/html").is_some()
}

fn exchange_io<S: Read + Write>(
    mut stream: S,
    req: &[u8],
    max_bytes: usize,
) -> Result<RawHttpResponse, AssetError> {
    stream.write_all(req).map_err(|e| AssetError::Io(e.to_string()))?;
    stream.flush().map_err(|e| AssetError::Io(e.to_string()))?;
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    let n = reader.read_line(&mut status_line).map_err(|e| AssetError::Io(e.to_string()))?;
    if n == 0 {
        return Err(AssetError::Io("empty HTTP response".into()));
    }
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| AssetError::Io("malformed HTTP status line".into()))?;

    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    let mut content_type: Option<String> = None;
    let mut location: Option<String> = None;
    for _ in 0..128 {
        let mut line = String::new();
        let read = reader.read_line(&mut line).map_err(|e| AssetError::Io(e.to_string()))?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let val = v.trim();
            if k.eq_ignore_ascii_case("content-length") {
                content_length = val.parse::<usize>().ok();
            } else if k.eq_ignore_ascii_case("transfer-encoding")
                && val.as_bytes().windows(7).any(|w| w.eq_ignore_ascii_case(b"chunked"))
            {
                chunked = true;
            } else if k.eq_ignore_ascii_case("content-type") {
                content_type = Some(val.to_owned());
            } else if k.eq_ignore_ascii_case("location") {
                location = Some(val.to_owned());
            }
        }
    }
    if let Some(len) = content_length
        && len > max_bytes
    {
        return Err(AssetError::TooLarge { size: len, limit: max_bytes });
    }
    let body = if matches!(status, 204 | 304) || (300..400).contains(&status) {
        Vec::new()
    } else if chunked {
        read_chunked_body(&mut reader, max_bytes)?
    } else if let Some(len) = content_length {
        let mut buf = vec![0u8; len];
        reader.read_exact(&mut buf).map_err(|e| AssetError::Io(e.to_string()))?;
        buf
    } else {
        read_bounded_eof(&mut reader, max_bytes)?
    };
    Ok(RawHttpResponse { status, content_type, location, body })
}

fn read_chunked_body<R: BufRead>(reader: &mut R, max_bytes: usize) -> Result<Vec<u8>, AssetError> {
    let mut out = Vec::new();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).map_err(|e| AssetError::Io(e.to_string()))?;
        if n == 0 {
            return Err(AssetError::Io("unexpected EOF in chunked HTTP body".into()));
        }
        let hex = line.trim().split(';').next().unwrap_or("");
        let size = usize::from_str_radix(hex, 16)
            .map_err(|_| AssetError::Io("invalid HTTP chunk size".into()))?;
        if size == 0 {
            break;
        }
        let next_len = out.len().saturating_add(size);
        if next_len > max_bytes {
            return Err(AssetError::TooLarge { size: next_len, limit: max_bytes });
        }
        let start = out.len();
        out.resize(next_len, 0);
        reader.read_exact(&mut out[start..]).map_err(|e| AssetError::Io(e.to_string()))?;
        let mut crlf = [0u8; 2];
        reader.read_exact(&mut crlf).map_err(|e| AssetError::Io(e.to_string()))?;
    }
    Ok(out)
}

fn read_bounded_eof<R: Read>(reader: &mut R, max_bytes: usize) -> Result<Vec<u8>, AssetError> {
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = reader.read(&mut chunk).map_err(|e| AssetError::Io(e.to_string()))?;
        if n == 0 {
            break;
        }
        if out.len().saturating_add(n) > max_bytes {
            return Err(AssetError::TooLarge { size: out.len() + n, limit: max_bytes });
        }
        out.extend_from_slice(&chunk[..n]);
    }
    Ok(out)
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
        strip_prefix_ascii_ci(trimmed, "http://").is_some()
            || strip_prefix_ascii_ci(trimmed, "https://").is_some()
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        self.can_load(uri).then(|| self.transport.fetch(uri.trim(), self.max_bytes))
    }
}
