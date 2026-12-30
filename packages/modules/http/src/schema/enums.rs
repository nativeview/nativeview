/// HTTP request method supported by the Direct-FFI `Http` module.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum HttpMethod {
    /// HTTP `GET`.
    Get = 0,
    /// HTTP `POST`.
    Post = 1,
    /// HTTP `PUT`.
    Put = 2,
    /// HTTP `PATCH`.
    Patch = 3,
    /// HTTP `DELETE`.
    Delete = 4,
    /// HTTP `HEAD`.
    Head = 5,
    /// HTTP `OPTIONS`.
    Options = 6,
}

/// Transport stack backing an HTTP session.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum HttpEngine {
    /// Platform-native networking stack (OS URLSession, OkHttp/Cronet, WinHTTP, browser fetch).
    Platform = 0,
    /// Hardened embedded Rust HTTP client with deterministic DNS-once IP-pinned SSRF enforcement.
    HardenedRust = 1,
}

/// SSRF IP filtering policy enforced on DNS resolutions and redirect hops.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum HttpSsrfPolicy {
    /// Permits all resolved IP addresses (typical for platform app networking).
    AllowAll = 0,
    /// Blocks loopback, RFC 1918 private networks, CGNAT, link-local, metadata, and non-global ranges.
    BlockNonGlobal = 1,
    /// Blocks RFC 1918 private, CGNAT, link-local, and ULA ranges while allowing global addresses.
    BlockPrivate = 2,
    /// Blocks non-global ranges except explicit loopback (`127.0.0.0/8`, `::1`).
    AllowLoopback = 3,
}

/// Allowed URL scheme policy for initial requests and redirect targets.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum HttpSchemePolicy {
    /// Permits only `https://`.
    HttpsOnly = 0,
    /// Permits both `http://` and `https://`.
    HttpAndHttps = 1,
    /// Permits `https://` everywhere and `http://` exclusively for loopback hosts.
    HttpsOrLoopbackHttp = 2,
}

/// TLS protocol version bound.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum HttpTlsVersion {
    /// TLS 1.2.
    Tls12 = 0,
    /// TLS 1.3.
    Tls13 = 1,
}

/// RFC 9111 HTTP cache lookup and storage behavior.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum HttpCachePolicy {
    /// Follows standard RFC 9111 `Cache-Control`, `ETag`, `Last-Modified`, and `Vary` semantics.
    UseProtocol = 0,
    /// Bypasses cached entries and fetches fresh data from the origin, updating the cache.
    ReloadIgnoringCache = 1,
    /// Returns any stored entry regardless of freshness, falling back to the network on miss.
    ReturnCacheElseLoad = 2,
    /// Returns a stored entry if present and fails on cache miss without touching the network.
    ReturnCacheDontLoad = 3,
    /// Bypasses the cache on lookup and does not store the response.
    NoStore = 4,
}

/// Session cookie storage mode.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum HttpCookieMode {
    /// Disables automatic cookie storage and transmission.
    Disabled = 0,
    /// Stores cookies in an isolated in-memory jar for the lifetime of the session.
    Ephemeral = 1,
    /// Persists cookies to disk using the configured storage path.
    Persistent = 2,
    /// Shares cookies with the host platform WebView cookie store when supported.
    SharedWithWebView = 3,
}

/// RFC 6265bis `SameSite` cookie attribute.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum HttpCookieSameSite {
    /// Sent on same-site requests and top-level cross-site navigations.
    Lax = 0,
    /// Sent exclusively on same-site requests.
    Strict = 1,
    /// Sent on cross-site requests when `secure` is true (unrestricted cross-site cookie policy).
    CrossSite = 2,
}

/// Distributed tracing header propagation mode.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum HttpTracePropagation {
    /// Does not inject tracing headers automatically.
    Disabled = 0,
    /// Injects W3C `traceparent` and optional `baggage` headers when absent.
    W3cTraceContext = 1,
}

/// Negotiated HTTP wire protocol version.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum HttpProtocol {
    /// Protocol version could not be determined.
    Unknown = 0,
    /// HTTP/1.0.
    Http10 = 1,
    /// HTTP/1.1.
    Http11 = 2,
    /// HTTP/2.
    Http2 = 3,
    /// HTTP/3 over QUIC.
    Http3 = 4,
}

/// Destination file conflict policy for downloads.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum HttpConflictPolicy {
    /// Replaces an existing destination file atomically on completion.
    Overwrite = 0,
    /// Fails immediately if the destination file already exists.
    FailIfExists = 1,
}

/// Lifecycle state of a foreground or background file transfer.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum HttpTransferState {
    /// Accepted and queued awaiting execution.
    Queued = 0,
    /// Paused by the OS or engine until network constraints are satisfied.
    WaitingForConnectivity = 1,
    /// Actively transferring data over the network.
    Running = 2,
    /// Explicitly paused with an optional resume token.
    Paused = 3,
    /// Finished and verified on disk.
    Completed = 4,
    /// Terminated with an error.
    Failed = 5,
    /// Cancelled by the caller.
    Cancelled = 6,
}

/// Authentication challenge scheme delivered to `auth_challenge`.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum HttpAuthChallengeKind {
    /// HTTP Basic authentication.
    Basic = 0,
    /// HTTP Digest authentication.
    Digest = 1,
    /// SPNEGO / Kerberos Negotiate authentication.
    Negotiate = 2,
    /// NTLM authentication.
    Ntlm = 3,
    /// HTTP 407 Proxy authentication.
    Proxy = 4,
    /// Mutual TLS client certificate request.
    ClientCert = 5,
}

/// Decision returned via `respond_auth_challenge`.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum HttpAuthDecisionKind {
    /// Supply the credential or client identity in this decision.
    UseCredential = 0,
    /// Defer to default OS/engine handling.
    PerformDefaultHandling = 1,
    /// Cancel the authentication challenge and fail the request.
    CancelProtectionSpace = 2,
    /// Reject the challenge and proceed without authentication.
    Reject = 3,
}

/// Browser `fetch()` credentials mode.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum WebCredentialsMode {
    /// Send cookies and auth headers only for same-origin URLs.
    SameOrigin = 0,
    /// Send cookies and auth headers even for cross-origin requests.
    Include = 1,
    /// Never send or store cookies.
    Omit = 2,
}

/// Browser `fetch()` CORS request mode.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum WebFetchMode {
    /// Standard CORS request.
    Cors = 0,
    /// Same-origin requests return normal responses. Cross-origin responses have status `0`,
    /// no headers and no body. Requires `HttpAndHttps` and the default redirect policy.
    /// Use GET, HEAD or POST with safelisted headers and no streaming request body.
    NoCors = 1,
    /// Restrict to same-origin requests only.
    SameOrigin = 2,
}

/// Browser `fetch()` scheduling priority hint.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum WebFetchPriority {
    /// Browser default scheduling priority.
    Auto = 0,
    /// High priority fetch.
    High = 1,
    /// Low priority background fetch.
    Low = 2,
}

/// Mutual TLS client identity source.
#[nv_hybrid_tagged_enum]
pub enum HttpClientIdentity {
    /// Reference to a non-exportable OS Keychain, AndroidKeyStore, or Windows Cert Store alias.
    #[tag(0)]
    OsKeystoreAlias(String),
    /// PKCS#12 archive bytes and passphrase.
    #[tag(1)]
    Pkcs12 {
        /// Raw PKCS#12 archive bytes.
        data: Vec<u8>,
        /// Passphrase unlocking the PKCS#12 archive.
        passphrase: String,
    },
    /// PEM-encoded client certificate chain and private key.
    #[tag(2)]
    Pem {
        /// PEM-encoded certificate chain bytes.
        cert_pem: Vec<u8>,
        /// PEM-encoded private key bytes.
        key_pem: Vec<u8>,
    },
}

/// Proxy routing configuration for an HTTP session.
#[nv_hybrid_tagged_enum]
pub enum HttpProxyConfig {
    /// Respect OS system proxy settings, PAC scripts, and environment variables.
    #[tag(0)]
    System,
    /// Bypass proxies and connect directly.
    #[tag(1)]
    Direct,
    /// Route through an explicit proxy endpoint with optional credentials and bypass rules.
    #[tag(2)]
    Manual {
        /// Proxy URL (for example `http://proxy.internal:8080` or `socks5://127.0.0.1:1080`).
        url: String,
        /// Optional proxy authentication username.
        username: Option<String>,
        /// Optional proxy authentication password.
        password: Option<String>,
        /// Host patterns bypassing the proxy (such as `localhost` or `.internal`).
        bypass_hosts: Vec<String>,
    },
}

/// HTTP 3xx redirect handling policy.
#[nv_hybrid_tagged_enum]
pub enum HttpRedirectPolicy {
    /// Follow HTTP 3xx redirects up to `max_hops` with per-hop validation.
    #[tag(0)]
    Follow {
        /// Maximum redirect hops followed before failing.
        max_hops: u32,
    },
    /// Do not follow redirects automatically; return the 3xx response directly.
    #[tag(1)]
    Manual,
}

/// Payload source for one `multipart/form-data` part.
#[nv_hybrid_tagged_enum]
pub enum HttpMultipartSource {
    /// Inline in-memory byte slice.
    #[tag(0)]
    Bytes(Vec<u8>),
    /// Disk file streamed directly without buffering the whole file in memory.
    #[tag(1)]
    File {
        /// Filesystem path to stream from.
        path: String,
        /// Starting byte offset inside the file.
        offset: u64,
        /// Optional byte count limit; when absent streams through end-of-file.
        length: Option<u64>,
    },
}

/// Request body source supporting inline payloads, disk streaming, lazy multipart, and push streams.
#[nv_hybrid_tagged_enum]
pub enum HttpBodySource {
    /// Empty request body.
    #[tag(0)]
    Empty,
    /// Small in-memory payload bytes.
    #[tag(1)]
    Bytes(Vec<u8>),
    /// Disk file streamed directly without buffering the entire file in RAM.
    #[tag(2)]
    File {
        /// Filesystem path to stream from.
        path: String,
        /// Starting byte offset inside the file.
        offset: u64,
        /// Optional byte count limit; when absent streams through end-of-file.
        length: Option<u64>,
    },
    /// Lazily assembled `multipart/form-data` body streaming file parts straight from disk.
    #[tag(3)]
    Multipart {
        /// Optional explicit multipart boundary string; generated automatically when absent.
        boundary: Option<String>,
        /// Ordered multipart parts.
        parts: Vec<HttpMultipartPart>,
    },
    /// Caller pushes body chunks incrementally via `write_stream_chunk`.
    #[tag(4)]
    Stream,
}

/// Execution mode for file downloads and uploads.
#[nv_hybrid_tagged_enum]
pub enum HttpTransferMode {
    /// Runs in-process, streaming directly between network socket and disk.
    #[tag(0)]
    Foreground,
    /// Delegates to the OS background transfer daemon or persistent background worker.
    #[tag(1)]
    Background(BackgroundTransferOptions),
}
