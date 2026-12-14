//! Portable `FetchConfig` and `CredentialsMode` configuration (compiles and tests on both native
//! and `wasm32`).

use nativeview_rpc::{
    format_rpc_get_url, format_rpc_path_into, validate_bearer_token, CborLimits, Effect,
    TransportError, DEFAULT_MAX_GET_QUERY_BYTES, DEFAULT_RPC_PREFIX,
};

/// Default browser `fetch` timeout in milliseconds (`30s`).
pub const DEFAULT_FETCH_TIMEOUT_MS: u32 = 30_000;

/// Browser Fetch `credentials` mode.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CredentialsMode {
    /// Sends `HttpOnly; SameSite=Lax` cookies only to the same origin (recommended default).
    #[default]
    SameOrigin = 0,
    /// Sends cookies on cross-origin CORS requests (requires server `CorsPolicy::allow_credentials(true)`).
    Include = 1,
    /// Never sends cookies (recommended when using `Authorization: Bearer`).
    Omit = 2,
}

impl CredentialsMode {
    /// Returns the JavaScript Fetch API string value (`"same-origin"`, `"include"`, or `"omit"`).
    #[inline]
    pub const fn as_js_str(self) -> &'static str {
        match self {
            Self::SameOrigin => "same-origin",
            Self::Include => "include",
            Self::Omit => "omit",
        }
    }
}

/// Browser Fetch `cache` mode for read-only `GET` query RPC requests.
///
/// Defaults to [`FetchCacheMode::NoCache`] so every `GET` query revalidates with the server or
/// CDN via `If-None-Match` / `304 Not Modified`, preventing stale browser-cached `200` responses
/// after mutations emit `Nv-Invalidate`, while preserving `ETag` bandwidth savings, TLS 1.3 /
/// QUIC 0-RTT, and shared CDN edge caching for `QueryCachePolicy::Public` endpoints.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FetchCacheMode {
    /// Browser `cache: "no-cache"` (default): always sends a conditional revalidation request
    /// (`If-None-Match` -> `304 Not Modified`) so `Nv-Invalidate` never reads stale browser cache.
    #[default]
    NoCache = 0,
    /// Browser `cache: "default"`: honors server `Cache-Control: max-age` directly from the
    /// browser HTTP cache without network revalidation until fresh lifetime expires.
    Default = 1,
    /// Browser `cache: "no-store"`: bypasses browser HTTP cache storage completely.
    NoStore = 2,
}

impl FetchCacheMode {
    /// Returns the JavaScript Fetch API string value (`"no-cache"`, `"default"`, or `"no-store"`).
    #[inline]
    pub const fn as_js_str(self) -> &'static str {
        match self {
            Self::NoCache => "no-cache",
            Self::Default => "default",
            Self::NoStore => "no-store",
        }
    }
}

/// Configuration for [`crate::FetchTransport`].
///
/// # Examples
///
/// ```rust
/// use nativeview_http_web::{CredentialsMode, FetchConfig};
///
/// let cfg = FetchConfig::with_base_url("https://api.example.com/")
///     .with_rpc_prefix("/api/rpc")
///     .with_credentials(CredentialsMode::Omit)
///     .with_timeout_ms(10_000);
///
/// assert_eq!(cfg.build_url("demo.v1.Health/Ping"), "https://api.example.com/api/rpc/demo.v1.Health/Ping");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchConfig {
    /// Base origin (empty string `""` for relative same-origin `/rpc/...` calls).
    pub base_url: String,
    /// RPC path prefix (default: `"/rpc"`).
    pub rpc_prefix: String,
    /// Browser `fetch` credentials policy (default: [`CredentialsMode::SameOrigin`]).
    pub credentials: CredentialsMode,
    /// End-to-end request + response body timeout in milliseconds (`0` disables timeout).
    pub timeout_ms: u32,
    /// Hard maximum response body size enforced in JS BEFORE copying into WASM linear memory
    /// (default: `4 MiB`, aligned with [`CborLimits::DEFAULT`]).
    pub max_response_bytes: usize,
    /// When `true` (default), sends read-only `Query` RPCs whose encoded CBOR payload is at most
    /// [`Self::max_get_query_bytes`] via `GET ?q=<base64url(cbor)>` using [`Self::query_cache_mode`],
    /// enabling `ETag`/`304` revalidation, CDN caching, and TLS 1.3 / QUIC 0-RTT early data.
    pub use_get_for_queries: bool,
    /// Browser Fetch `cache` mode for `GET` query RPCs (default: [`FetchCacheMode::NoCache`]).
    pub query_cache_mode: FetchCacheMode,
    /// Maximum raw CBOR byte length for `GET` query requests before falling back to `POST`
    /// (default: [`DEFAULT_MAX_GET_QUERY_BYTES`]).
    pub max_get_query_bytes: usize,
    /// Optional validated `Authorization: Bearer <token>` header value.
    pub(crate) auth_header: Option<String>,
}

impl Default for FetchConfig {
    fn default() -> Self {
        Self::same_origin()
    }
}

impl FetchConfig {
    /// Same-origin relative configuration (`POST /rpc/<Procedure::NAME>`, `credentials: "same-origin"`).
    pub fn same_origin() -> Self {
        Self {
            base_url: String::new(),
            rpc_prefix: DEFAULT_RPC_PREFIX.to_owned(),
            credentials: CredentialsMode::SameOrigin,
            timeout_ms: DEFAULT_FETCH_TIMEOUT_MS,
            max_response_bytes: CborLimits::DEFAULT.max_bytes,
            use_get_for_queries: true,
            query_cache_mode: FetchCacheMode::NoCache,
            max_get_query_bytes: DEFAULT_MAX_GET_QUERY_BYTES,
            auth_header: None,
        }
    }

    /// Explicit base URL configuration (e.g. `"http://localhost:3000"` for cross-origin CORS dev).
    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        let mut cfg = Self::same_origin();
        cfg.base_url = base_url.into().trim().trim_end_matches('/').to_owned();
        cfg
    }

    /// Overrides the RPC URL path prefix (default: `"/rpc"`).
    pub fn with_rpc_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.rpc_prefix = prefix.into();
        self
    }

    /// Sets the browser Fetch `credentials` policy.
    #[inline]
    pub fn with_credentials(mut self, credentials: CredentialsMode) -> Self {
        self.credentials = credentials;
        self
    }

    /// Sets the end-to-end request timeout in milliseconds (`0` disables timeout).
    #[inline]
    pub fn with_timeout_ms(mut self, timeout_ms: u32) -> Self {
        self.timeout_ms = timeout_ms;
        self
    }

    /// Sets the maximum response body size enforced in JavaScript before copying into WASM memory.
    #[inline]
    pub fn with_max_response_bytes(mut self, max_bytes: usize) -> Self {
        self.max_response_bytes = max_bytes;
        self
    }

    /// Enables or disables `GET ?q=<base64url(cbor)>` transport for read-only `Query` RPCs
    /// (default: `true`).
    #[inline]
    pub fn with_get_for_queries(mut self, enabled: bool) -> Self {
        self.use_get_for_queries = enabled;
        self
    }

    /// Sets the browser Fetch `cache` mode for `GET` query RPC requests
    /// (default: [`FetchCacheMode::NoCache`]).
    #[inline]
    pub fn with_query_cache_mode(mut self, mode: FetchCacheMode) -> Self {
        self.query_cache_mode = mode;
        self
    }

    /// Sets the raw CBOR byte threshold above which `Query` RPCs fall back from `GET` to `POST`
    /// (default: [`DEFAULT_MAX_GET_QUERY_BYTES`]).
    #[inline]
    pub fn with_max_get_query_bytes(mut self, max_bytes: usize) -> Self {
        self.max_get_query_bytes = max_bytes;
        self
    }

    /// Returns `true` when an RPC call with `effect` and encoded `body_len` should use `GET`.
    #[inline]
    pub const fn should_use_get(&self, effect: Effect, body_len: usize) -> bool {
        self.use_get_for_queries
            && matches!(effect, Effect::Query)
            && body_len <= self.max_get_query_bytes
    }

    /// Formats the canonical `GET` fetch URL (`<base><prefix>/<proc_name>?q=<b64url>`) for a
    /// read-only `Query` call.
    pub fn build_get_url(&self, proc_name: &str, cbor: &[u8]) -> String {
        format_rpc_get_url(&self.base_url, &self.rpc_prefix, proc_name, cbor)
    }

    /// Attaches a validated `Authorization: Bearer <token>` header (and sets `credentials` to
    /// `Omit` by default unless overridden afterward).
    pub fn with_bearer_token(mut self, token: &str) -> Result<Self, TransportError> {
        validate_bearer_token(token)?;
        let mut hdr = String::with_capacity(7 + token.len());
        hdr.push_str("Bearer ");
        hdr.push_str(token);
        self.auth_header = Some(hdr);
        self.credentials = CredentialsMode::Omit;
        Ok(self)
    }

    /// Formats the target fetch URL for `proc_name` into `out` (clearing `out` first), performing
    /// zero heap allocations once `out` has sufficient capacity.
    pub fn build_url_into(&self, proc_name: &str, out: &mut String) {
        out.clear();
        out.push_str(&self.base_url);
        format_rpc_path_into(&self.rpc_prefix, proc_name, out);
    }

    /// Formats the target fetch URL for `proc_name`.
    pub fn build_url(&self, proc_name: &str) -> String {
        let mut out =
            String::with_capacity(self.base_url.len() + self.rpc_prefix.len() + proc_name.len() + 2);
        self.build_url_into(proc_name, &mut out);
        out
    }

    /// Returns the configured `Authorization: Bearer <token>` header value, if any.
    #[inline]
    pub fn auth_header(&self) -> Option<&str> {
        self.auth_header.as_deref()
    }
}
