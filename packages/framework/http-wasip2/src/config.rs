//! Configuration and operational limits for the WASI Preview 2 HTTP adapter.

use core::time::Duration;

/// Default hard cap on incoming HTTP header entries (guards header-flood DoS).
pub const DEFAULT_MAX_HEADER_COUNT: usize = 100;

/// Default hard cap on total incoming HTTP header name + value bytes (`64 KiB`).
pub const DEFAULT_MAX_HEADER_BYTES: usize = 64 * 1024;

/// Default hard cap on incoming request URI bytes (`8 KiB`).
pub const DEFAULT_MAX_URI_BYTES: usize = 8 * 1024;

/// Default per-iteration chunk size requested from `wasi:io/streams.input-stream.read` (`16 KiB`).
pub const DEFAULT_READ_CHUNK_BYTES: usize = 16 * 1024;

/// Default per-request incoming body read timeout (`30s`).
pub const DEFAULT_BODY_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Operational limits and routing options for [`crate::handle_exchange`] and
/// [`crate::handle_exchange_async`].
///
/// Incoming body byte limits come directly from `nve_server::ServerConfig::max_body_bytes`
/// so server and transport limits never drift.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WasiHttpConfig {
    /// When `true`, assumes an upstream edge router already stripped `ServerConfig::rpc_prefix`
    /// from the incoming path (matching `nve_server::Server::preflight_request(..., true)`).
    pub nested_rpc: bool,
    /// Hard maximum number of header entries accepted before emitting `431`.
    pub max_header_count: usize,
    /// Hard maximum cumulative byte length of incoming header names + values before emitting `431`.
    pub max_header_bytes: usize,
    /// Hard maximum byte length of the reconstructed request target URI before emitting `400`.
    pub max_uri_bytes: usize,
    /// Maximum bytes requested per `input-stream.read` chunk (clamped to `>= 1`).
    pub read_chunk_bytes: usize,
    /// Optional monotonic-clock deadline for reading the incoming request body (`408` on expiry).
    pub body_read_timeout: Option<Duration>,
}

impl WasiHttpConfig {
    /// Creates a top-level WASI HTTP adapter configuration with safe default limits.
    #[inline]
    pub const fn new() -> Self {
        Self {
            nested_rpc: false,
            max_header_count: DEFAULT_MAX_HEADER_COUNT,
            max_header_bytes: DEFAULT_MAX_HEADER_BYTES,
            max_uri_bytes: DEFAULT_MAX_URI_BYTES,
            read_chunk_bytes: DEFAULT_READ_CHUNK_BYTES,
            body_read_timeout: Some(DEFAULT_BODY_READ_TIMEOUT),
        }
    }

    /// Creates a prefix-stripped RPC adapter configuration (`nested_rpc = true`).
    #[inline]
    pub const fn nested() -> Self {
        Self {
            nested_rpc: true,
            ..Self::new()
        }
    }

    #[inline]
    pub const fn with_nested_rpc(mut self, nested_rpc: bool) -> Self {
        self.nested_rpc = nested_rpc;
        self
    }

    #[inline]
    pub const fn with_max_header_count(mut self, max_header_count: usize) -> Self {
        self.max_header_count = max_header_count;
        self
    }

    #[inline]
    pub const fn with_max_header_bytes(mut self, max_header_bytes: usize) -> Self {
        self.max_header_bytes = max_header_bytes;
        self
    }

    #[inline]
    pub const fn with_max_uri_bytes(mut self, max_uri_bytes: usize) -> Self {
        self.max_uri_bytes = max_uri_bytes;
        self
    }

    #[inline]
    pub const fn with_read_chunk_bytes(mut self, read_chunk_bytes: usize) -> Self {
        self.read_chunk_bytes = read_chunk_bytes;
        self
    }

    #[inline]
    pub const fn with_body_read_timeout(mut self, body_read_timeout: Option<Duration>) -> Self {
        self.body_read_timeout = body_read_timeout;
        self
    }
}

impl Default for WasiHttpConfig {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}
