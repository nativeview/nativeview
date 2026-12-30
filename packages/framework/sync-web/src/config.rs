//! Portable configuration, transport capability selection, typed errors, and deterministic
//! exponential-jitter [`ReconnectBackoff`] for `nativeview-sync-web`.

use core::fmt;

use nativeview_sync::{SyncError, DEFAULT_PRESENCE_TTL_MS};
use nativeview_wire_core::{
    encode_ws_auth_subprotocols, NvWireError, NvWireRejectReason, DEFAULT_MAX_WIRE_FRAME_BYTES,
    NV_WS_SUBPROTOCOL,
};

/// Default base reconnect backoff (`250 ms`).
pub const DEFAULT_RECONNECT_BASE_MS: u64 = 250;
/// Default maximum reconnect backoff cap (`30_000 ms`).
pub const DEFAULT_RECONNECT_MAX_MS: u64 = 30_000;
/// Default transport connect / `HelloAck` handshake timeout (`10_000 ms`).
pub const DEFAULT_HANDSHAKE_TIMEOUT_MS: u64 = 10_000;
/// Default wire keepalive Ping interval (`15_000 ms`).
pub const DEFAULT_HEARTBEAT_INTERVAL_MS: u64 = 15_000;
/// Default wire Pong timeout before triggering reconnect (`10_000 ms`).
pub const DEFAULT_HEARTBEAT_TIMEOUT_MS: u64 = 10_000;
/// Default local remote-presence TTL sweep cadence (`1_000 ms`).
pub const DEFAULT_PRESENCE_SWEEP_INTERVAL_MS: u64 = 1_000;

/// Transport selected by [`WebSyncConfig::select_transport`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActiveTransportKind {
    /// Binary `ArrayBuffer` WebSocket (`ws://` or `wss://`).
    WebSocket = 1,
    /// HTTP/3 WebTransport (`https://`) with bidi stream + optional RFC 9221 datagrams.
    WebTransport = 2,
}

/// Detected runtime transport capabilities of the current browser / test harness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BrowserCapabilities {
    /// Whether binary `WebSocket` is available.
    pub has_websocket: bool,
    /// Whether HTTP/3 `WebTransport` is available.
    pub has_webtransport: bool,
    /// Whether unreliable RFC 9221 WebTransport datagrams are supported.
    pub has_datagrams: bool,
}

impl BrowserCapabilities {
    /// Capabilities representing a browser that supports only `WebSocket`.
    #[inline]
    pub const fn websocket_only() -> Self {
        Self {
            has_websocket: true,
            has_webtransport: false,
            has_datagrams: false,
        }
    }

    /// Capabilities representing a browser with `WebTransport` (including datagrams) and `WebSocket`.
    #[inline]
    pub const fn webtransport_and_websocket() -> Self {
        Self {
            has_websocket: true,
            has_webtransport: true,
            has_datagrams: true,
        }
    }
}

/// Errors returned by [`crate::WebSyncDriver`], [`crate::WireStreamDeframer`], and
/// [`crate::BrowserSyncClient`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebSyncError {
    /// Framing or wire-session error from `nativeview-wire-core`.
    Wire(NvWireError),
    /// CRDT or presence protocol error from `nativeview-sync`.
    Sync(SyncError),
    /// Invalid driver or client configuration.
    InvalidConfig(&'static str),
    /// Neither WebTransport nor WebSocket is both configured and supported by the runtime.
    NoSupportedTransport,
    /// Server explicitly rejected the wire `Hello` handshake.
    Rejected {
        /// Machine-readable rejection code reported by the server.
        reason: NvWireRejectReason,
        /// Human-readable rejection detail string.
        detail: String,
    },
    /// Browser or host transport failure.
    Transport(String),
}

impl From<NvWireError> for WebSyncError {
    #[inline]
    fn from(err: NvWireError) -> Self {
        Self::Wire(err)
    }
}

impl From<SyncError> for WebSyncError {
    #[inline]
    fn from(err: SyncError) -> Self {
        Self::Sync(err)
    }
}

impl fmt::Display for WebSyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wire(e) => write!(f, "web sync wire error: {e}"),
            Self::Sync(e) => write!(f, "web sync protocol error: {e}"),
            Self::InvalidConfig(msg) => write!(f, "invalid web sync config: {msg}"),
            Self::NoSupportedTransport => {
                write!(f, "no supported browser transport (WebTransport/WebSocket) available")
            }
            Self::Rejected { reason, detail } => {
                write!(f, "wire handshake rejected ({reason:?}): {detail}")
            }
            Self::Transport(msg) => write!(f, "browser transport error: {msg}"),
        }
    }
}

impl std::error::Error for WebSyncError {}

#[cfg(any(test, all(target_arch = "wasm32", target_os = "unknown")))]
impl WebSyncError {
    pub(crate) fn websocket(name: &str, message: &str) -> Self {
        fn summary(s: &str) -> &str {
            s.split(['\n', '\r', '\u{2028}', '\u{2029}']).next().unwrap_or_default().trim()
        }
        let reason = match (summary(name), summary(message)) {
            ("", "") => "connection failed".to_owned(),
            ("", text) | (text, "") => text.to_owned(),
            (kind, text) => format!("{kind}: {text}"),
        };
        Self::Transport(format!("WebSocket: {reason}"))
    }
}

#[test]
fn websocket_errors_show_only_the_exception_summary() {
    for (name, message, summary) in [
        ("SyntaxError", "Invalid URL", "SyntaxError: Invalid URL"),
        (" Error \r\n at fn()", " offline\n    at frame", "Error: offline"),
        ("", "disconnected\rapp.js:9", "disconnected"),
        ("", "blocked\u{2028}at source", "blocked"),
        ("NotAllowedError", " ", "NotAllowedError"),
        ("", "", "connection failed"),
    ] {
        assert_eq!(
            WebSyncError::websocket(name, message).to_string(),
            format!("browser transport error: WebSocket: {summary}")
        );
    }
}

/// Authentication mode for WebSocket (`ws://` / `wss://`) connections.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum WsAuthMode {
    /// Send `bearer_token` inside `NvWireHello` (default; offers `["nv.v2"]`).
    #[default]
    HelloBearer,
    /// Rely on the browser's automatic same-origin `HttpOnly` cookie during HTTP Upgrade;
    /// offers `["nv.v2"]` and sends an empty `bearer_token` in `NvWireHello`.
    Cookie,
    /// Pass an opaque single-use ticket in `Sec-WebSocket-Protocol: nv.v2, nv.auth.<ticket>`
    /// during HTTP Upgrade and send an empty `bearer_token` in `NvWireHello`.
    UpgradeTicket(String),
}

/// Configuration for [`crate::WebSyncDriver`] and [`crate::BrowserSyncClient`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSyncConfig {
    /// WebSocket endpoint URL (`wss://...` or loopback `ws://...`).
    pub ws_url: String,
    /// Optional HTTP/3 WebTransport endpoint URL (`https://...`).
    pub webtransport_url: Option<String>,
    /// Optional SHA-256 certificate hash for self-signed WebTransport development servers.
    pub cert_hash: Option<[u8; 32]>,
    /// Bearer token sent inside `NvWireHello` during handshake authentication.
    pub bearer_token: String,
    /// WebSocket upgrade authentication mode (`HelloBearer`, `Cookie`, or `UpgradeTicket`).
    pub ws_auth_mode: WsAuthMode,
    /// When `true` (default), pipeline initial reliable `SyncFrame` payloads (`JoinRoom`)
    /// immediately behind `NvWireHello` without waiting for `HelloAck` (0 extra RTT).
    pub pipeline_hello: bool,
    /// Client label reported in `NvWireHello`.
    pub client_name: String,
    /// Maximum accepted `NvWireFrame` payload size in bytes.
    pub max_frame_bytes: usize,
    /// Maximum accepted `SyncDelta` payload size in bytes.
    pub max_delta_bytes: usize,
    /// Initial reconnect backoff delay in milliseconds.
    pub reconnect_base_ms: u64,
    /// Maximum reconnect backoff cap in milliseconds.
    pub reconnect_max_ms: u64,
    /// Deterministic PRNG seed for reconnect equal-jitter.
    pub jitter_seed: u64,
    /// Handshake timeout in milliseconds (`0` disables timeout).
    pub handshake_timeout_ms: u64,
    /// Idle heartbeat `Ping` interval in milliseconds (`0` disables keepalive).
    pub heartbeat_interval_ms: u64,
    /// Maximum wait for a `Pong` reply before forcing reconnect, in milliseconds.
    pub heartbeat_timeout_ms: u64,
    /// Cadence for sweeping expired remote presence entries, in milliseconds.
    pub presence_sweep_interval_ms: u64,
    /// Local remote-presence TTL window in milliseconds.
    pub presence_ttl_ms: u64,
    /// When `true`, prefer WebTransport over WebSocket whenever both are available.
    pub prefer_webtransport: bool,
}

impl WebSyncConfig {
    /// Creates a new configuration targeting `ws_url` (`wss://...` or loopback `ws://...`).
    pub fn new(ws_url: impl Into<String>) -> Self {
        Self {
            ws_url: ws_url.into(),
            webtransport_url: None,
            cert_hash: None,
            bearer_token: String::new(),
            ws_auth_mode: WsAuthMode::HelloBearer,
            pipeline_hello: true,
            client_name: "nativeview-sync-web".to_owned(),
            max_frame_bytes: DEFAULT_MAX_WIRE_FRAME_BYTES,
            max_delta_bytes: 16 * 1024 * 1024,
            reconnect_base_ms: DEFAULT_RECONNECT_BASE_MS,
            reconnect_max_ms: DEFAULT_RECONNECT_MAX_MS,
            jitter_seed: 0x9E37_79B9_7F4A_7C15,
            handshake_timeout_ms: DEFAULT_HANDSHAKE_TIMEOUT_MS,
            heartbeat_interval_ms: DEFAULT_HEARTBEAT_INTERVAL_MS,
            heartbeat_timeout_ms: DEFAULT_HEARTBEAT_TIMEOUT_MS,
            presence_sweep_interval_ms: DEFAULT_PRESENCE_SWEEP_INTERVAL_MS,
            presence_ttl_ms: DEFAULT_PRESENCE_TTL_MS,
            prefer_webtransport: true,
        }
    }

    /// Configures an HTTP/3 WebTransport endpoint URL (`https://...`).
    pub fn with_webtransport_url(mut self, url: impl Into<String>) -> Self {
        self.webtransport_url = Some(url.into());
        self
    }

    /// Pins a SHA-256 server certificate hash for self-signed WebTransport endpoints.
    pub fn with_cert_hash(mut self, sha256: [u8; 32]) -> Self {
        self.cert_hash = Some(sha256);
        self
    }

    /// Sets the bearer token presented in the wire `Hello` handshake.
    pub fn with_bearer_token(mut self, token: impl Into<String>) -> Self {
        self.bearer_token = token.into();
        self.ws_auth_mode = WsAuthMode::HelloBearer;
        self
    }

    /// Configures same-origin `HttpOnly` cookie WebSocket upgrade authentication (offers `["nv.v2"]`
    /// and sends an empty `bearer_token` in `NvWireHello`).
    pub fn with_cookie_auth(mut self) -> Self {
        self.bearer_token.clear();
        self.ws_auth_mode = WsAuthMode::Cookie;
        self
    }

    /// Configures opaque single-use ticket authentication via `Sec-WebSocket-Protocol`
    /// (`["nv.v2", "nv.auth.<ticket>"]`) and sends an empty `bearer_token` in `NvWireHello`.
    pub fn with_upgrade_ticket(mut self, ticket: impl Into<String>) -> Result<Self, WebSyncError> {
        self.set_upgrade_ticket(ticket)?;
        Ok(self)
    }

    /// Replaces the opaque single-use `Sec-WebSocket-Protocol` upgrade ticket in-place,
    /// validating RFC 6455 token rules and clearing any `Hello` bearer token.
    pub fn set_upgrade_ticket(&mut self, ticket: impl Into<String>) -> Result<(), WebSyncError> {
        let ticket = ticket.into();
        let _ = encode_ws_auth_subprotocols(&ticket)?;
        self.bearer_token.clear();
        self.ws_auth_mode = WsAuthMode::UpgradeTicket(ticket);
        Ok(())
    }

    /// Controls whether initial reliable `SyncFrame` payloads are pipelined immediately behind
    /// `NvWireHello` before `HelloAck` arrives (default `true`).
    pub fn with_pipeline_hello(mut self, pipeline: bool) -> Self {
        self.pipeline_hello = pipeline;
        self
    }

    /// Computes the `Sec-WebSocket-Protocol` list offered when opening a WebSocket.
    pub fn ws_subprotocols(&self) -> Result<Vec<String>, WebSyncError> {
        match &self.ws_auth_mode {
            WsAuthMode::HelloBearer | WsAuthMode::Cookie => Ok(vec![NV_WS_SUBPROTOCOL.to_owned()]),
            WsAuthMode::UpgradeTicket(ticket) => {
                let [p0, p1] = encode_ws_auth_subprotocols(ticket)?;
                Ok(vec![p0, p1])
            }
        }
    }

    /// Returns the `bearer_token` value to encode in `NvWireHello` (`""` for cookie/ticket modes).
    #[inline]
    pub fn hello_bearer_token(&self) -> &str {
        match self.ws_auth_mode {
            WsAuthMode::HelloBearer => &self.bearer_token,
            WsAuthMode::Cookie | WsAuthMode::UpgradeTicket(_) => "",
        }
    }

    /// Sets the client identifier string reported during the wire `Hello` handshake.
    pub fn with_client_name(mut self, name: impl Into<String>) -> Self {
        self.client_name = name.into();
        self
    }

    /// Sets the maximum accepted `NvWireFrame` size in bytes.
    pub fn with_max_frame_bytes(mut self, max_bytes: usize) -> Self {
        self.max_frame_bytes = max_bytes;
        self
    }

    /// Sets the maximum accepted CRDT `SyncDelta` byte length.
    pub fn with_max_delta_bytes(mut self, max_bytes: usize) -> Self {
        self.max_delta_bytes = max_bytes;
        self
    }

    /// Configures exponential reconnect backoff bounds (`base_ms`..=`max_ms`).
    pub fn with_reconnect_backoff(mut self, base_ms: u64, max_ms: u64) -> Self {
        let base = base_ms.max(1);
        self.reconnect_base_ms = base;
        self.reconnect_max_ms = max_ms.max(base);
        self
    }

    /// Sets the deterministic equal-jitter seed used by [`ReconnectBackoff`].
    pub fn with_jitter_seed(mut self, seed: u64) -> Self {
        self.jitter_seed = seed.max(1);
        self
    }

    /// Sets the handshake timeout in milliseconds (`0` disables timeout).
    pub fn with_handshake_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.handshake_timeout_ms = timeout_ms;
        self
    }

    /// Configures idle `Ping` interval and `Pong` timeout in milliseconds.
    pub fn with_heartbeat(mut self, interval_ms: u64, timeout_ms: u64) -> Self {
        self.heartbeat_interval_ms = interval_ms;
        self.heartbeat_timeout_ms = timeout_ms.max(1);
        self
    }

    /// Sets the local presence TTL sweep interval in milliseconds.
    pub fn with_presence_sweep_interval_ms(mut self, interval_ms: u64) -> Self {
        self.presence_sweep_interval_ms = interval_ms;
        self
    }

    /// Controls whether WebTransport is attempted before falling back to WebSocket.
    pub fn with_prefer_webtransport(mut self, prefer: bool) -> Self {
        self.prefer_webtransport = prefer;
        self
    }

    /// Selects the highest-capability available transport given `caps` and whether a prior
    /// WebTransport connection attempt failed during handshake.
    #[inline]
    pub fn select_transport(
        &self,
        caps: BrowserCapabilities,
        webtransport_failed: bool,
    ) -> Option<ActiveTransportKind> {
        if self.prefer_webtransport
            && !webtransport_failed
            && caps.has_webtransport
            && !matches!(self.ws_auth_mode, WsAuthMode::UpgradeTicket(_))
            && self
                .webtransport_url
                .as_deref()
                .is_some_and(|u| !u.is_empty())
        {
            return Some(ActiveTransportKind::WebTransport);
        }
        if caps.has_websocket && !self.ws_url.is_empty() {
            return Some(ActiveTransportKind::WebSocket);
        }
        None
    }
}

/// Zero-allocation exponential backoff with deterministic SplitMix64 equal-jitter in
/// `[exp / 2, exp]` (strictly bounded by `[1, max_ms]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconnectBackoff {
    base_ms: u64,
    max_ms: u64,
    attempt: u32,
    rng_state: u64,
}

impl ReconnectBackoff {
    /// Creates a deterministic equal-jitter backoff generator clamped to `[1, max_ms]`.
    #[inline]
    pub const fn new(base_ms: u64, max_ms: u64, seed: u64) -> Self {
        let base = if base_ms == 0 { 1 } else { base_ms };
        let max = if max_ms < base { base } else { max_ms };
        let rng = if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        };
        Self {
            base_ms: base,
            max_ms: max,
            attempt: 0,
            rng_state: rng,
        }
    }

    /// Returns the number of consecutive reconnect attempts since the last reset.
    #[inline]
    pub const fn attempt(&self) -> u32 {
        self.attempt
    }

    /// Resets the consecutive attempt counter to `0` after a successful handshake.
    #[inline]
    pub const fn reset(&mut self) {
        self.attempt = 0;
    }

    #[inline]
    fn next_rand(&mut self) -> u64 {
        self.rng_state = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Computes the next backoff delay in milliseconds and advances the attempt counter.
    #[inline]
    pub fn next_delay_ms(&mut self) -> u64 {
        let shift = self.attempt.min(20);
        let exp = self
            .base_ms
            .saturating_mul(1u64 << shift)
            .min(self.max_ms);
        self.attempt = self.attempt.saturating_add(1);
        let half = (exp / 2).max(1);
        let span = exp.saturating_sub(half);
        let jitter = if span == 0 {
            0
        } else {
            self.next_rand() % (span + 1)
        };
        half.saturating_add(jitter).min(self.max_ms).max(1)
    }
}
