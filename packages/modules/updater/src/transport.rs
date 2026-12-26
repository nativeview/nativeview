//! Production [`FeedFetcher`] implementation backed by `nativeview_http::HttpClient`.
//!
//! Enforces centralized URL scheme validation (`https://` or explicit loopback
//! `http://127.0.0.1|localhost|[::1]`) on both initial requests and every redirect hop, blocks
//! RFC 1918 / link-local / cloud-metadata SSRF targets, and supports streaming disk downloads
//! with cooperative cancellation and progress reporting.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use nativeview_http::{
    HttpClient, HttpClientConfig, HttpError, HttpRequest, SchemePolicy, SsrfPolicy,
};

use crate::crypto::validate_update_url;
use crate::error::UpdaterError;
use crate::policy::MAX_OTA_ASSET_BYTES;
use crate::spi::FeedFetcher;

/// Default connect timeout for updater feed and payload requests (`15 s`).
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Default idle read timeout for updater streams (`30 s`).
const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Default total timeout for buffered manifest fetches (`30 s`).
const DEFAULT_MANIFEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Streaming read buffer size (`32 KiB`).
const STREAM_CHUNK_BYTES: usize = 32 * 1024;

/// Production HTTP/HTTPS [`FeedFetcher`] using [`nativeview_http::HttpClient`].
#[derive(Debug, Clone)]
pub struct HttpFeedFetcher {
    client: HttpClient,
}

impl Default for HttpFeedFetcher {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpFeedFetcher {
    /// Creates a production [`HttpFeedFetcher`] enforcing `https://` (or explicit loopback
    /// `http://`) across all requests and redirect hops while blocking private/metadata IPs.
    #[must_use]
    pub fn new() -> Self {
        let config = HttpClientConfig {
            ssrf_policy: SsrfPolicy::AllowLoopback,
            scheme_policy: SchemePolicy::HttpsOrLoopbackHttp,
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            read_timeout: Some(DEFAULT_READ_TIMEOUT),
            default_timeout: DEFAULT_MANIFEST_TIMEOUT,
            max_response_bytes: MAX_OTA_ASSET_BYTES as usize,
            user_agent: format!("nativeview-updater/{}", env!("CARGO_PKG_VERSION")),
            ..HttpClientConfig::default()
        };
        Self {
            client: HttpClient::with_config(config),
        }
    }

    /// Creates an [`HttpFeedFetcher`] wrapping a caller-supplied [`HttpClient`].
    ///
    /// Note: callers are still subject to `validate_update_url` on initial and final URLs.
    #[must_use]
    pub fn with_client(client: HttpClient) -> Self {
        Self { client }
    }

    /// Borrows the underlying [`HttpClient`].
    #[must_use]
    pub fn client(&self) -> &HttpClient {
        &self.client
    }
}

impl FeedFetcher for HttpFeedFetcher {
    fn fetch_bytes(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, UpdaterError> {
        validate_update_url("feed_url", url)?;
        let mut req = HttpRequest::get(url);
        req.max_response_bytes = u32::try_from(max_bytes).unwrap_or(u32::MAX);
        let resp = self.client.send(&req).map_err(|e| map_http_error(e, max_bytes as u64))?;
        validate_update_url("final_url", &resp.final_url)?;
        check_http_status(resp.status, &resp.final_url)?;
        if resp.body.len() > max_bytes {
            return Err(UpdaterError::PayloadTooLarge {
                actual: resp.body.len() as u64,
                max: max_bytes as u64,
            });
        }
        Ok(resp.body)
    }

    fn download_to_file(
        &self,
        url: &str,
        dest: &Path,
        max_bytes: u64,
        cancel: &AtomicBool,
        on_progress: &dyn Fn(u64, Option<u64>),
    ) -> Result<u64, UpdaterError> {
        validate_update_url("download_url", url)?;
        if cancel.load(Ordering::Acquire) {
            return Err(UpdaterError::Cancelled);
        }

        let mut req = HttpRequest::get(url);
        req.max_response_bytes = u32::try_from(max_bytes).unwrap_or(0);
        // Streaming transfers use idle read timeouts rather than buffered 30s total deadlines.
        req.timeout_ms = 0;

        let stream_cancel = Arc::new(AtomicBool::new(false));
        let mut stream = self
            .client
            .open_response_stream_cancellable(&req, Arc::clone(&stream_cancel))
            .map_err(|e| map_http_error(e, max_bytes))?;

        let head = stream.head().clone();
        validate_update_url("final_url", &head.final_url)?;
        check_http_status(head.status, &head.final_url)?;

        let total_hint = head
            .header("content-length")
            .and_then(|v| v.trim().parse::<u64>().ok());
        if let Some(expected_len) = total_hint
            && expected_len > max_bytes
        {
            return Err(UpdaterError::PayloadTooLarge {
                actual: expected_len,
                max: max_bytes,
            });
        }

        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp_path = dest.with_extension("nvdl.tmp");
        let write_result = stream_to_tmp_file(
            &mut stream,
            &tmp_path,
            max_bytes,
            total_hint,
            cancel,
            &stream_cancel,
            on_progress,
        );

        match write_result {
            Ok(written) => {
                fs::rename(&tmp_path, dest)?;
                Ok(written)
            }
            Err(err) => {
                let _ = fs::remove_file(&tmp_path);
                Err(err)
            }
        }
    }
}

fn stream_to_tmp_file(
    stream: &mut nativeview_http::HttpResponseStream,
    tmp_path: &Path,
    max_bytes: u64,
    total_hint: Option<u64>,
    cancel: &AtomicBool,
    stream_cancel: &AtomicBool,
    on_progress: &dyn Fn(u64, Option<u64>),
) -> Result<u64, UpdaterError> {
    let mut file = File::create(tmp_path)?;
    let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
    let mut written = 0u64;

    loop {
        if cancel.load(Ordering::Acquire) {
            stream_cancel.store(true, Ordering::Release);
            return Err(UpdaterError::Cancelled);
        }
        let n = stream
            .read_chunk(&mut buf)
            .map_err(|e| map_http_error(e, max_bytes))?;
        if n == 0 {
            break;
        }
        written = written.saturating_add(n as u64);
        if written > max_bytes {
            stream_cancel.store(true, Ordering::Release);
            return Err(UpdaterError::PayloadTooLarge {
                actual: written,
                max: max_bytes,
            });
        }
        file.write_all(&buf[..n])?;
        on_progress(written, total_hint);
    }

    file.sync_all()?;
    on_progress(written, total_hint.or(Some(written)));
    Ok(written)
}

fn check_http_status(status: u16, url: &str) -> Result<(), UpdaterError> {
    if (200..=299).contains(&status) {
        return Ok(());
    }
    if status == 404 {
        return Err(UpdaterError::NotFound(format!("HTTP 404 for `{url}`")));
    }
    Err(UpdaterError::Io(format!("HTTP status {status} for `{url}`")))
}

fn map_http_error(err: HttpError, max_bytes: u64) -> UpdaterError {
    match err {
        HttpError::Cancelled => UpdaterError::Cancelled,
        HttpError::ResponseTooLarge { size, limit } => UpdaterError::PayloadTooLarge {
            actual: size as u64,
            max: max_bytes.min(limit as u64),
        },
        HttpError::InvalidUrl(msg)
        | HttpError::SchemeBlocked(msg)
        | HttpError::InvalidRequest(msg) => UpdaterError::InvalidArg(msg),
        HttpError::SsrfBlocked { host, addr } => {
            UpdaterError::InvalidArg(format!("blocked SSRF target `{host}` ({addr})"))
        }
        HttpError::UnsupportedHttps => {
            UpdaterError::Unsupported("HTTPS transport requires the `https` feature".into())
        }
        other => UpdaterError::Io(other.to_string()),
    }
}
