//! Shared streaming HTTP transport backed by `curl --config -` (keeping secret headers off
//! `argv` and out of logs) plus a deterministic [`MockHttpTransport`] for unit tests.

use std::collections::VecDeque;
use std::fmt;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use serde::de::DeserializeOwned;

pub use super::curl::{build_curl_invocation, parse_curl_header_dump, CurlHttpTransport};
use super::{redact_signed_url, SecretValue};

/// Supported HTTP request methods.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMethod {
    /// `GET`
    Get,
    /// `HEAD`
    Head,
    /// `POST`
    Post,
    /// `PUT`
    Put,
    /// `PATCH`
    Patch,
    /// `DELETE`
    Delete,
}

impl HttpMethod {
    /// Canonical uppercase HTTP method token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Head => "HEAD",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }

    /// Returns `true` when retrying this method on transient 429/5xx failures is safe by default.
    #[must_use]
    pub const fn is_idempotent(self) -> bool {
        matches!(self, Self::Get | Self::Head | Self::Put | Self::Delete)
    }
}

/// Request body payload for [`HttpRequest`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum RequestBody {
    /// No request body.
    #[default]
    Empty,
    /// In-memory byte payload.
    Bytes(Vec<u8>),
    /// Stream directly from a file on disk (`--upload-file` for PUT, `--data-binary @path` for POST).
    File(PathBuf),
}

/// Outbound HTTP request with separated non-secret and redacted secret headers.
///
/// Values in [`HttpRequest::secret_headers`], URL query strings, and in-memory byte bodies are
/// redacted in `Debug` output; secret headers are never passed on `curl` command-line arguments
/// and are only delivered over `curl --config -` stdin.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// HTTP method (`GET`, `HEAD`, `POST`, `PUT`, `PATCH`, `DELETE`).
    pub method: HttpMethod,
    /// Full target URL (`https://...` or `http://...`).
    pub url: String,
    /// Non-secret headers (e.g. `Content-Type`, `Accept`, `User-Agent`).
    pub headers: Vec<(String, String)>,
    /// Secret headers (e.g. `Authorization`, `x-amz-security-token`) delivered strictly via stdin.
    pub secret_headers: Vec<(String, SecretValue)>,
    /// Request body (`Empty`, `Bytes`, or streaming `File`).
    pub body: RequestBody,
    /// Optional total transfer timeout.
    pub timeout: Option<Duration>,
    /// Follow HTTP 3xx redirects when `true` (never uses `--location-trusted`).
    pub follow_redirects: bool,
    /// Optional explicit idempotency override for retry decisions.
    pub idempotent_override: Option<bool>,
}

struct RedactedBodyDebug<'a>(&'a RequestBody);

impl fmt::Debug for RedactedBodyDebug<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            RequestBody::Empty => f.write_str("Empty"),
            RequestBody::Bytes(bytes) => write!(f, "<redacted {} bytes>", bytes.len()),
            RequestBody::File(path) => f.debug_tuple("File").field(path).finish(),
        }
    }
}

impl fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &redact_signed_url(&self.url))
            .field("headers", &self.headers)
            .field("secret_headers", &self.secret_headers)
            .field("body", &RedactedBodyDebug(&self.body))
            .field("timeout", &self.timeout)
            .field("follow_redirects", &self.follow_redirects)
            .field("idempotent_override", &self.idempotent_override)
            .finish()
    }
}

impl HttpRequest {
    /// Creates a new [`HttpRequest`] with an empty body and default settings.
    pub fn new(method: HttpMethod, url: impl Into<String>) -> Self {
        Self {
            method,
            url: url.into(),
            headers: Vec::new(),
            secret_headers: Vec::new(),
            body: RequestBody::Empty,
            timeout: None,
            follow_redirects: false,
            idempotent_override: None,
        }
    }

    /// Appends a non-secret HTTP header.
    #[must_use]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Appends a redacted secret HTTP header delivered only via `curl --config -` stdin.
    #[must_use]
    pub fn secret_header(mut self, name: impl Into<String>, value: SecretValue) -> Self {
        self.secret_headers.push((name.into(), value));
        self
    }

    /// Sets an in-memory byte payload.
    #[must_use]
    pub fn body_bytes(mut self, bytes: impl Into<Vec<u8>>) -> Self {
        self.body = RequestBody::Bytes(bytes.into());
        self
    }

    /// Serializes `value` as JSON, attaches `Content-Type: application/json`, and sets the body.
    pub fn body_json<T: serde::Serialize>(mut self, value: &T) -> Result<Self, HttpError> {
        let bytes = serde_json::to_vec(value)
            .map_err(|e| HttpError::InvalidRequest(format!("failed to serialize JSON body: {e}")))?;
        if !self.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
            self.headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
        }
        self.body = RequestBody::Bytes(bytes);
        Ok(self)
    }

    /// Sets a file-backed streaming request body.
    #[must_use]
    pub fn body_file(mut self, path: impl Into<PathBuf>) -> Self {
        self.body = RequestBody::File(path.into());
        self
    }

    /// Sets the transfer timeout.
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Returns whether this request may safely be retried on transient failures.
    #[must_use]
    pub fn is_idempotent(&self) -> bool {
        self.idempotent_override.unwrap_or_else(|| self.method.is_idempotent())
    }
}

/// Decoded HTTP response returned by an [`HttpTransport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// Final HTTP status code (e.g. `200`, `201`, `404`, `429`).
    pub status: u16,
    /// Response headers from the final HTTP status block.
    pub headers: Vec<(String, String)>,
    /// Raw response body bytes.
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// Returns `true` for 2xx HTTP status codes.
    #[must_use]
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// Looks up the first response header matching `name` (ASCII case-insensitive).
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Interprets the response body as UTF-8 text.
    pub fn text(&self) -> Result<&str, std::str::Utf8Error> {
        std::str::from_utf8(&self.body)
    }

    /// Deserializes the response body as JSON.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, HttpError> {
        serde_json::from_slice(&self.body)
            .map_err(|e| HttpError::ResponseParse(format!("invalid JSON response body: {e}")))
    }
}

/// Errors produced by [`HttpTransport`] implementations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    /// Request validation failure (e.g. CRLF injection in headers or missing upload file).
    InvalidRequest(String),
    /// Filesystem or process I/O failure.
    Io(String),
    /// `curl` exited with a non-zero status code.
    CurlFailed {
        /// Exit code returned by `curl`, if available.
        exit_code: Option<i32>,
        /// Sanitized stderr summary from `curl`.
        stderr: String,
    },
    /// Malformed HTTP status line or response payload.
    ResponseParse(String),
    /// Transport-level failure (e.g. mock queue exhausted or connection reset).
    Transport(String),
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRequest(msg) => write!(f, "invalid HTTP request: {msg}"),
            Self::Io(msg) => write!(f, "HTTP I/O error: {msg}"),
            Self::CurlFailed { exit_code, stderr } => match exit_code {
                Some(code) if !stderr.is_empty() => {
                    write!(f, "curl exited with status {code}: {stderr}")
                }
                Some(code) => write!(f, "curl exited with status {code}"),
                None => write!(f, "curl terminated abnormally: {stderr}"),
            },
            Self::ResponseParse(msg) => write!(f, "failed to parse HTTP response: {msg}"),
            Self::Transport(msg) => write!(f, "HTTP transport error: {msg}"),
        }
    }
}

impl std::error::Error for HttpError {}

/// Retry configuration for [`send_with_retry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Total attempts including the initial try (must be `>= 1`).
    pub max_attempts: usize,
    /// Initial exponential backoff delay before attempt 2.
    pub base_delay: Duration,
    /// Upper bound on any single sleep (including `Retry-After` headers).
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 4,
            base_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(30),
        }
    }
}

/// Pluggable synchronous HTTP transport used by release and deployment clients.
pub trait HttpTransport {
    /// Executes a single HTTP request without retries.
    fn send(&mut self, request: &HttpRequest) -> Result<HttpResponse, HttpError>;

    /// Executes `request` with exponential backoff on 429/5xx responses (honoring `Retry-After`)
    /// when `request.is_idempotent()` is `true`.
    fn send_with_retry(
        &mut self,
        request: &HttpRequest,
        policy: &RetryPolicy,
    ) -> Result<HttpResponse, HttpError>
    where
        Self: Sized,
    {
        send_with_retry(self, request, policy, thread::sleep)
    }
}

/// Parses an integer `Retry-After` delta-seconds header value into a bounded [`Duration`].
fn parse_retry_after(value: &str, max_delay: Duration) -> Option<Duration> {
    let secs = value.trim().parse::<u64>().ok()?;
    Some(Duration::from_secs(secs).min(max_delay))
}

fn is_retryable_status(status: u16) -> bool {
    status == 429 || (500..=599).contains(&status)
}

fn compute_backoff(policy: &RetryPolicy, attempt_index: usize) -> Duration {
    let shift = attempt_index.min(16) as u32;
    let factor = 1u32.checked_shl(shift).unwrap_or(u32::MAX);
    policy.base_delay.saturating_mul(factor).min(policy.max_delay)
}

/// Sends `request` over `transport` with injectable `sleep_fn` for deterministic retry tests.
///
/// Non-idempotent requests are sent exactly once. Idempotent requests retry up to
/// `policy.max_attempts` on HTTP `429` or `5xx`, honoring integer `Retry-After` headers.
pub fn send_with_retry<T, FSleep>(
    transport: &mut T,
    request: &HttpRequest,
    policy: &RetryPolicy,
    mut sleep_fn: FSleep,
) -> Result<HttpResponse, HttpError>
where
    T: HttpTransport + ?Sized,
    FSleep: FnMut(Duration),
{
    let attempts = if request.is_idempotent() { policy.max_attempts.max(1) } else { 1 };
    let mut attempt = 0usize;
    loop {
        let resp = transport.send(request)?;
        if !is_retryable_status(resp.status) || attempt + 1 >= attempts {
            return Ok(resp);
        }
        let delay = resp
            .header("retry-after")
            .and_then(|v| parse_retry_after(v, policy.max_delay))
            .unwrap_or_else(|| compute_backoff(policy, attempt));
        sleep_fn(delay);
        attempt += 1;
    }
}

/// Snapshot of a request captured by [`MockHttpTransport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedRequest {
    /// HTTP method sent.
    pub method: HttpMethod,
    /// Full URL requested.
    pub url: String,
    /// Non-secret headers sent.
    pub headers: Vec<(String, String)>,
    /// Redacted secret headers sent (values inspectable in tests via `expose_secret()`).
    pub secret_headers: Vec<(String, SecretValue)>,
    /// Request body sent.
    pub body: RequestBody,
}

/// Deterministic in-memory [`HttpTransport`] for unit tests across all deploy providers.
#[derive(Debug, Default)]
pub struct MockHttpTransport {
    responses: VecDeque<Result<HttpResponse, HttpError>>,
    recorded: Vec<RecordedRequest>,
}

impl MockHttpTransport {
    /// Creates an empty [`MockHttpTransport`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues a raw [`HttpResponse`].
    pub fn push_response(&mut self, response: HttpResponse) -> &mut Self {
        self.responses.push_back(Ok(response));
        self
    }

    /// Queues a JSON response with `status` and optional extra headers.
    pub fn push_json(
        &mut self,
        status: u16,
        value: &serde_json::Value,
        extra_headers: Vec<(String, String)>,
    ) -> &mut Self {
        let mut headers = extra_headers;
        headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
        let body = if value.is_null() { Vec::new() } else { value.to_string().into_bytes() };
        self.responses.push_back(Ok(HttpResponse { status, headers, body }));
        self
    }

    /// Queues an [`HttpError`] to simulate network/transport faults.
    pub fn push_error(&mut self, err: HttpError) -> &mut Self {
        self.responses.push_back(Err(err));
        self
    }

    /// Returns all requests recorded so far in invocation order.
    #[must_use]
    pub fn requests(&self) -> &[RecordedRequest] {
        &self.recorded
    }

    /// Returns how many queued responses remain unconsumed.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.responses.len()
    }
}

impl HttpTransport for MockHttpTransport {
    fn send(&mut self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        self.recorded.push(RecordedRequest {
            method: request.method,
            url: request.url.clone(),
            headers: request.headers.clone(),
            secret_headers: request.secret_headers.clone(),
            body: request.body.clone(),
        });
        self.responses.pop_front().unwrap_or_else(|| {
            Err(HttpError::Transport(format!(
                "unexpected HTTP call (mock queue exhausted): {} {}",
                request.method.as_str(),
                request.url
            )))
        })
    }
}

#[cfg(test)]
#[path = "http_tests.rs"]
mod tests;
