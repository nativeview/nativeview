/// Single HTTP header name/value pair.
#[nv_hybrid_struct]
pub struct HttpHeader {
    /// Header field name (ASCII token without control characters).
    pub name: String,
    /// Header field value (without CR/LF/NUL).
    pub value: String,
}

/// Capability flags describing what networking features the active host engine supports.
#[nv_hybrid_struct]
pub struct HttpCapabilities {
    /// Whether HTTP/2 multiplexing is supported.
    pub http2: bool,
    /// Whether HTTP/3 over QUIC is supported.
    pub http3: bool,
    /// Whether credit-gated incremental response streaming is supported.
    pub streaming_response: bool,
    /// Whether incremental request body streaming is supported.
    pub streaming_request: bool,
    /// Whether lazy disk-backed multipart upload streaming is supported.
    pub multipart_file_stream: bool,
    /// Whether out-of-process background downloads are supported.
    pub background_download: bool,
    /// Whether out-of-process background uploads are supported.
    pub background_upload: bool,
    /// Whether pausing and resuming file transfers is supported.
    pub pause_resume: bool,
    /// Whether SPKI SHA-256 certificate pinning is supported.
    pub cert_pinning: bool,
    /// Whether OS keystore mutual TLS client identities are supported.
    pub mtls_os_keystore: bool,
    /// Whether OS system/PAC proxy integration is supported.
    pub system_proxy: bool,
    /// Whether interactive authentication challenge callbacks are supported.
    pub auth_challenges: bool,
    /// Whether RFC 9111 HTTP caching is supported.
    pub http_cache: bool,
    /// Whether automatic RFC 6265 cookie jar management is supported.
    pub cookie_jar: bool,
    /// Whether sharing cookies with the platform WebView is supported.
    pub webview_cookie_sync: bool,
    /// Whether per-phase `HttpTransactionMetrics` timing is populated.
    pub transaction_metrics: bool,
    /// Whether lifecycle-safe `send_beacon` delivery is supported.
    pub keepalive_beacon: bool,
    /// Whether deterministic DNS-once IP-pinned SSRF enforcement is supported.
    pub hardened_ssrf: bool,
}

/// SPKI SHA-256 certificate pin set for a host.
#[nv_hybrid_struct]
pub struct HttpHostPin {
    /// Target hostname (ASCII lowercase, without port).
    pub host: String,
    /// Accepted raw 32-byte SPKI SHA-256 digests.
    pub spki_sha256_pins: Vec<Vec<u8>>,
    /// Whether this pin set also applies to subdomains of `host`.
    pub include_subdomains: bool,
}

/// TLS security and authentication settings for an HTTP session.
#[nv_hybrid_struct]
pub struct HttpTlsConfig {
    /// Minimum accepted TLS protocol version.
    pub min_version: HttpTlsVersion,
    /// Maximum accepted TLS protocol version.
    pub max_version: HttpTlsVersion,
    /// Host SPKI SHA-256 certificate pin rules.
    pub spki_sha256_pins: Vec<HttpHostPin>,
    /// Additional PEM-encoded CA certificates trusted for this session.
    pub extra_ca_pem: Vec<Vec<u8>>,
    /// Optional mutual TLS client identity.
    pub client_identity: Option<HttpClientIdentity>,
}

/// RFC 9111 HTTP cache settings for a session.
#[nv_hybrid_struct]
pub struct HttpCacheConfig {
    /// Default cache policy applied to requests in this session.
    pub policy: HttpCachePolicy,
    /// Maximum in-memory cache capacity in bytes (`0` disables in-memory caching).
    pub memory_capacity_bytes: u64,
    /// Maximum on-disk cache capacity in bytes (`0` disables on-disk caching).
    pub disk_capacity_bytes: u64,
    /// Optional directory path for persistent on-disk cache storage.
    pub disk_path: Option<String>,
}

/// RFC 6265 cookie jar settings for a session.
#[nv_hybrid_struct]
pub struct HttpCookieConfig {
    /// Cookie storage mode.
    pub mode: HttpCookieMode,
    /// Optional file path for persistent cookie storage when `mode` is `Persistent`.
    pub storage_path: Option<String>,
}

/// OS network path constraints applied to requests and transfers.
#[nv_hybrid_struct]
pub struct HttpNetworkConstraints {
    /// Whether cellular radio paths may be used.
    pub allows_cellular: bool,
    /// Whether metered or expensive interfaces may be used.
    pub allows_expensive: bool,
    /// Whether constrained interfaces (such as Low Data Mode) may be used.
    pub allows_constrained: bool,
    /// Whether requests wait for connectivity instead of failing immediately when offline.
    pub waits_for_connectivity: bool,
}

/// Configuration for creating an isolated HTTP session via `create_session`.
#[nv_hybrid_struct]
pub struct HttpSessionConfig {
    /// Backing transport engine.
    pub engine: HttpEngine,
    /// SSRF IP validation policy.
    pub ssrf_policy: HttpSsrfPolicy,
    /// Allowed URL scheme policy.
    pub scheme_policy: HttpSchemePolicy,
    /// TLS configuration.
    pub tls: HttpTlsConfig,
    /// Proxy configuration.
    pub proxy: HttpProxyConfig,
    /// HTTP cache configuration.
    pub cache: HttpCacheConfig,
    /// Cookie jar configuration.
    pub cookies: HttpCookieConfig,
    /// Network interface constraints.
    pub constraints: HttpNetworkConstraints,
    /// Default redirect policy.
    pub redirect_policy: HttpRedirectPolicy,
    /// Default headers attached to every request in the session unless overridden.
    pub default_headers: Vec<HttpHeader>,
    /// Optional default `User-Agent` header value.
    pub user_agent: Option<String>,
    /// Distributed tracing propagation mode.
    pub trace_propagation: HttpTracePropagation,
    /// Optional stable OS background transfer session identifier.
    pub background_session_id: Option<String>,
}

/// One part inside a `multipart/form-data` request body.
#[nv_hybrid_struct]
pub struct HttpMultipartPart {
    /// Form field name (`Content-Disposition` `name` parameter).
    pub name: String,
    /// Optional filename parameter (`Content-Disposition` `filename` parameter).
    pub filename: Option<String>,
    /// Optional MIME `Content-Type` for this part.
    pub content_type: Option<String>,
    /// Additional per-part headers.
    pub headers: Vec<HttpHeader>,
    /// Payload source for this part.
    pub source: HttpMultipartSource,
}

/// Browser-specific `fetch()` options ignored by native OS engines.
#[nv_hybrid_struct]
pub struct WebFetchOptions {
    /// Browser credentials mode.
    pub credentials: WebCredentialsMode,
    /// Browser CORS request mode.
    pub mode: WebFetchMode,
    /// Optional `Referrer-Policy` string (for example `"no-referrer"`).
    pub referrer_policy: Option<String>,
    /// Optional Subresource Integrity hash (for example `"sha384-..."`).
    pub integrity: Option<String>,
    /// Browser fetch scheduling priority hint.
    pub priority: WebFetchPriority,
    /// Whether the request may outlive page unload (`keepalive`).
    pub keepalive: bool,
}

/// Per-phase timing and transfer metrics recorded for a completed HTTP transaction.
#[nv_hybrid_struct]
pub struct HttpTransactionMetrics {
    /// DNS lookup duration in milliseconds.
    pub dns_ms: u32,
    /// TCP connection establishment duration in milliseconds.
    pub connect_ms: u32,
    /// TLS handshake duration in milliseconds.
    pub tls_ms: u32,
    /// Request head and body transmission duration in milliseconds.
    pub request_send_ms: u32,
    /// Time to first response byte in milliseconds after request start.
    pub ttfb_ms: u32,
    /// Response body read duration in milliseconds.
    pub response_read_ms: u32,
    /// End-to-end transaction duration in milliseconds.
    pub total_ms: u32,
    /// Negotiated HTTP wire protocol version.
    pub protocol: HttpProtocol,
    /// Whether an existing pooled keep-alive connection was reused.
    pub reused_connection: bool,
    /// Whether traffic traversed an HTTP or SOCKS proxy.
    pub proxy_used: bool,
    /// Whether the response was served from the HTTP cache.
    pub from_cache: bool,
    /// Total request bytes transmitted on the wire.
    pub request_wire_bytes: u64,
    /// Total raw response bytes received on the wire.
    pub response_wire_bytes: u64,
    /// Total decoded response body bytes delivered to the caller.
    pub response_decoded_bytes: u64,
    /// Resolved remote peer IP address string when available.
    pub remote_ip: Option<String>,
}

/// Outbound HTTP request descriptor passed to `send`, `send_with_session`, `open_stream`, and `send_beacon`.
#[nv_hybrid_struct]
pub struct HttpRequest {
    /// Standard HTTP method.
    pub method: HttpMethod,
    /// Target URL (`https://...` or `http://...`).
    pub url: String,
    /// Request headers.
    pub headers: Vec<HttpHeader>,
    /// Inline request payload bytes (must be empty when `body_source` is set).
    pub body: Vec<u8>,
    /// Total time allowed for the request in milliseconds. `0` allows `DEFAULT_TIMEOUT_MS` for a
    /// buffered request and, for a stream, limits only the wait for the response head.
    pub timeout_ms: u32,
    /// Maximum response body size in bytes (`0` uses `MAX_RESPONSE_BYTES`; clamped to `MAX_RESPONSE_BYTES`).
    pub max_response_bytes: u32,
    /// Whether HTTP 3xx redirects are followed when `redirect_policy_override` is absent.
    pub follow_redirects: bool,
    /// Target session identifier (`0` selects the default session).
    pub session_id: u64,
    /// Optional custom HTTP method token (such as `"PROPFIND"` or `"REPORT"`), overriding `method`.
    pub custom_method: Option<String>,
    /// Optional structured body source (file, lazy multipart, or push stream); supersedes `body`.
    pub body_source: Option<HttpBodySource>,
    /// Optional per-request TCP connect timeout in milliseconds (`0` uses session default).
    pub connect_timeout_ms: u32,
    /// Longest wait for the next bytes from the server in milliseconds (`0` uses session default).
    pub read_timeout_ms: u32,
    /// Optional per-request redirect policy overriding `follow_redirects` and session defaults.
    pub redirect_policy_override: Option<HttpRedirectPolicy>,
    /// Optional per-request cache policy overriding session defaults.
    pub cache_policy_override: Option<HttpCachePolicy>,
    /// Optional browser `fetch()` options.
    pub web_options: Option<WebFetchOptions>,
}

/// Response status, headers, final URL, and protocol emitted at the start of a streaming response.
#[nv_hybrid_struct]
pub struct HttpResponseHead {
    /// HTTP status code (for example `200` or `404`), or `0` for a cross-origin `no-cors` response.
    pub status: u16,
    /// Response headers.
    pub headers: Vec<HttpHeader>,
    /// Final resolved URL after any followed redirects.
    pub final_url: String,
    /// Negotiated HTTP wire protocol version.
    pub protocol: HttpProtocol,
}

/// Buffered HTTP response returned by `send` and `send_with_session`.
#[nv_hybrid_struct]
pub struct HttpResponse {
    /// HTTP status code (for example `200` or `404`), or `0` for a cross-origin `no-cors` response.
    pub status: u16,
    /// Response headers.
    pub headers: Vec<HttpHeader>,
    /// Decoded response payload bytes (bounded by `max_response_bytes`).
    pub body: Vec<u8>,
    /// Final resolved URL after any followed redirects.
    pub final_url: String,
    /// Negotiated HTTP wire protocol version.
    pub protocol: HttpProtocol,
    /// Optional per-phase timing and transfer metrics.
    pub metrics: Option<HttpTransactionMetrics>,
}

/// Scheduling and notification options for background file transfers.
#[nv_hybrid_struct]
pub struct BackgroundTransferOptions {
    /// Allows the OS to defer the transfer for optimal power and network conditions.
    pub discretionary: bool,
    /// Optional earliest execution time as Unix epoch milliseconds.
    pub earliest_begin_unix_ms: Option<i64>,
    /// Requires an unmetered interface (such as Wi-Fi).
    pub requires_unmetered: bool,
    /// Requires external power / charging.
    pub requires_charging: bool,
    /// Optional user-visible notification title for OS background transfer UI.
    pub notification_title: Option<String>,
}

/// File download descriptor passed to `start_download`.
#[nv_hybrid_struct]
pub struct DownloadRequest {
    /// Optional caller-supplied stable transfer identifier; generated automatically when absent.
    pub transfer_id: Option<String>,
    /// Source HTTP/HTTPS URL.
    pub url: String,
    /// HTTP method (typically `Get`).
    pub method: HttpMethod,
    /// Request headers.
    pub headers: Vec<HttpHeader>,
    /// Destination filesystem path (written to a temporary file and renamed atomically).
    pub dest_path: String,
    /// Behavior when `dest_path` already exists.
    pub conflict_policy: HttpConflictPolicy,
    /// Optional expected 32-byte SHA-256 digest verified before atomic rename.
    pub expected_sha256: Option<Vec<u8>>,
    /// Foreground or background transfer execution mode.
    pub mode: HttpTransferMode,
    /// Optional per-transfer network constraints.
    pub constraints: Option<HttpNetworkConstraints>,
    /// Total time allowed for the transfer in milliseconds. `0` sets no total limit; the transfer
    /// still fails after `TRANSFER_IDLE_TIMEOUT_MS` without progress.
    pub timeout_ms: u32,
}

/// File or multipart upload descriptor passed to `start_upload`.
#[nv_hybrid_struct]
pub struct UploadRequest {
    /// Optional caller-supplied stable transfer identifier; generated automatically when absent.
    pub transfer_id: Option<String>,
    /// Target HTTP/HTTPS URL.
    pub url: String,
    /// HTTP method (typically `Post` or `Put`).
    pub method: HttpMethod,
    /// Request headers.
    pub headers: Vec<HttpHeader>,
    /// Upload payload source (typically `File` or `Multipart`).
    pub body: HttpBodySource,
    /// Foreground or background transfer execution mode.
    pub mode: HttpTransferMode,
    /// Optional per-transfer network constraints.
    pub constraints: Option<HttpNetworkConstraints>,
    /// Total time allowed for the transfer in milliseconds. `0` sets no total limit; the transfer
    /// still fails after `TRANSFER_IDLE_TIMEOUT_MS` without progress.
    pub timeout_ms: u32,
}

/// Resume descriptor passed to `resume_transfer` with an opaque `resume_token` from `pause_transfer`.
#[nv_hybrid_struct]
pub struct ResumeTransferRequest {
    /// Optional stable transfer identifier; generated automatically when absent.
    pub transfer_id: Option<String>,
    /// Opaque resume token produced by `pause_transfer`.
    pub resume_token: Vec<u8>,
    /// Optional override destination path; defaults to the path stored in `resume_token`.
    pub dest_path: Option<String>,
    /// Behavior when the destination file already exists.
    pub conflict_policy: HttpConflictPolicy,
    /// Optional expected 32-byte SHA-256 digest verified before atomic rename.
    pub expected_sha256: Option<Vec<u8>>,
    /// Additional request headers attached when resuming.
    pub headers: Vec<HttpHeader>,
    /// Foreground or background transfer execution mode.
    pub mode: HttpTransferMode,
    /// Optional per-transfer network constraints.
    pub constraints: Option<HttpNetworkConstraints>,
    /// Total time allowed for the transfer in milliseconds. `0` sets no total limit; the transfer
    /// still fails after `TRANSFER_IDLE_TIMEOUT_MS` without progress.
    pub timeout_ms: u32,
}

/// Snapshot of a tracked foreground or background transfer returned by `list_transfers`.
#[nv_hybrid_struct]
pub struct TransferInfo {
    /// Stable transfer identifier.
    pub transfer_id: String,
    /// Owning session identifier.
    pub session_id: u64,
    /// Target URL.
    pub url: String,
    /// True for uploads, false for downloads.
    pub is_upload: bool,
    /// Current lifecycle state.
    pub state: HttpTransferState,
    /// Cumulative payload bytes transferred so far.
    pub bytes_transferred: u64,
    /// Expected total payload bytes when known.
    pub total_bytes: Option<u64>,
    /// Destination path for downloads.
    pub dest_path: Option<String>,
    /// Final HTTP status code once received.
    pub status_code: Option<u16>,
    /// Diagnostic error message when `state` is `Failed`.
    pub error_message: Option<String>,
}

/// Throttled progress update emitted via `transfer_progress`.
#[nv_hybrid_struct]
pub struct TransferProgress {
    /// Stable transfer identifier.
    pub transfer_id: String,
    /// Cumulative payload bytes transferred so far.
    pub bytes_transferred: u64,
    /// Expected total payload bytes when known.
    pub total_bytes: Option<u64>,
}

/// Transfer lifecycle transition emitted via `transfer_state`.
#[nv_hybrid_struct]
pub struct TransferStateEvent {
    /// Stable transfer identifier.
    pub transfer_id: String,
    /// New transfer lifecycle state.
    pub state: HttpTransferState,
    /// HTTP status code when available.
    pub status_code: Option<u16>,
    /// Diagnostic error message when `state` is `Failed`.
    pub error_message: Option<String>,
    /// Optional transaction metrics once the transfer completes.
    pub metrics: Option<HttpTransactionMetrics>,
}

/// RFC 6265 HTTP cookie record.
#[nv_hybrid_struct]
pub struct HttpCookie {
    /// Cookie name.
    pub name: String,
    /// Cookie value.
    pub value: String,
    /// Optional cookie domain attribute.
    pub domain: Option<String>,
    /// Optional cookie path attribute.
    pub path: Option<String>,
    /// Optional expiration timestamp as Unix epoch milliseconds.
    pub expires_unix_ms: Option<i64>,
    /// Optional relative lifetime in seconds.
    pub max_age_secs: Option<i64>,
    /// Restricts transmission to HTTPS origins.
    pub secure: bool,
    /// Marks cookie inaccessible to browser script APIs.
    pub http_only: bool,
    /// Cross-site transmission policy.
    pub same_site: HttpCookieSameSite,
}

/// Authentication challenge emitted via `auth_challenge`.
#[nv_hybrid_struct]
pub struct AuthChallenge {
    /// Unique identifier echoed back in `respond_auth_challenge`.
    pub challenge_id: u64,
    /// Owning session identifier.
    pub session_id: u64,
    /// Challenge scheme.
    pub kind: HttpAuthChallengeKind,
    /// Remote host issuing the challenge.
    pub host: String,
    /// Remote port issuing the challenge.
    pub port: u16,
    /// Optional authentication realm string.
    pub realm: Option<String>,
    /// Number of prior failed attempts for this challenge.
    pub previous_failure_count: u32,
}

/// Caller response supplied to `respond_auth_challenge`.
#[nv_hybrid_struct]
pub struct AuthChallengeDecision {
    /// Resolution action.
    pub decision: HttpAuthDecisionKind,
    /// Optional username when `decision` is `UseCredential`.
    pub username: Option<String>,
    /// Optional password when `decision` is `UseCredential`.
    pub password: Option<String>,
    /// Optional client identity for mutual TLS `ClientCert` challenges.
    pub client_identity: Option<HttpClientIdentity>,
}
