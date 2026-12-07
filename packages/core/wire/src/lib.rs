//! Unified QUIC (`nv-wire-2`) + HTTP/3 WebTransport (`h3`) + TLS WebSocket (`wss://`)
//! Happy-Eyeballs wire transport for Native View Engine.
//!
//! Feature split:
//! - `client`: [`NvWireClient`], [`ReconnectingWireClient`], client TLS SHA-256 pinning (embedded in `nativeview-runtime`).
//! - `server`: [`NvWireServer`], [`NvDevCertificate`], Bearer token generation (`nv pair` CLI / dev servers).
//!
//! `Rpc | Push` channel frames never share the lossy 256-slot UI queue: they ride a lossless
//! bounded lane ([`RpcLane`] on clients, [`NvWirePeerEvent`] + [`NvWireRpcHandle`] on servers)
//! and, when both peers advertise `NV_WIRE_CAP_DEDICATED_RPC_STREAM`, a dedicated second
//! QUIC / WebTransport bidi stream so multi-MB keyframes never head-of-line-block them.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod auth;
#[cfg(feature = "client")]
pub mod client;
#[cfg(feature = "client")]
mod frame_ack;
pub mod framing;
#[cfg(feature = "client")]
pub mod hot_ws;
mod io;
#[cfg(feature = "client")]
pub mod reconnect;
#[cfg(feature = "client")]
pub mod resync;
#[cfg(feature = "client")]
pub mod rpc_lane;
#[cfg(feature = "server")]
pub mod server;
#[cfg(feature = "server")]
pub use server::policy as server_policy;
pub mod tls;

use std::fmt;
#[cfg(feature = "server")]
use std::net::SocketAddr;
#[cfg(feature = "server")]
use std::sync::Arc;
use std::time::Duration;

#[cfg(feature = "server")]
pub use auth::generate_bearer_token;
pub use auth::verify_bearer_token;
#[cfg(feature = "client")]
pub use client::NvWireClient;
#[cfg(feature = "client")]
pub use hot_ws::{BinaryWsClient, BinaryWsConnectHook, PendingReloadAckTracker};
pub use nativeview_wire_core::*;
#[cfg(feature = "client")]
pub use reconnect::{
    ReconnectConfig, ReconnectingWireClient, WireInboundItem, WireWakeCallback,
};
#[cfg(feature = "client")]
pub use resync::WireResyncState;
#[cfg(feature = "client")]
pub use rpc_lane::{RpcLane, RpcLaneEvent, RpcLaneSender, RPC_LANE_EVENTS_CAP, RPC_OUTBOUND_CAP};
#[cfg(feature = "server")]
pub use server::{NvWireRpcHandle, NvWireServer, MIN_WIRE_FRAME_BYTES};
#[cfg(feature = "server")]
pub use server_policy::{
    ws_http, LatestBytesSlot, WsUpgradeDecision, WsUpgradePolicy, WsUpgradeVerifyFuture,
};
#[cfg(feature = "server")]
pub use server::state::{
    DEFAULT_PEER_OUTBOUND_CAP, DEFAULT_SLOW_PEER_TIMEOUT, PEER_EVENTS_CAP, PEER_RPC_OUTBOUND_CAP,
    SERVER_EVENTS_CAP,
};
#[cfg(feature = "server")]
pub use tls::NvDevCertificate;
pub use tls::{
    ensure_crypto_provider, DEFAULT_QUIC_KEEP_ALIVE, DEFAULT_QUIC_MAX_IDLE_TIMEOUT,
    DEV_CERT_VALIDITY_DAYS, NV_WIRE_QUIC_ALPN_BYTES, WEBTRANSPORT_ALPN,
};

/// Default Happy-Eyeballs delay before racing `wss://` alongside QUIC (`250ms`).
pub const DEFAULT_HAPPY_EYEBALLS_DELAY: Duration = Duration::from_millis(250);

/// 1-byte `KeyframeRequest` payload marker identifying an automatic reconnect-init request
/// (deduplicated against `register_peer`'s initial send; empty payload = explicit recovery).
pub(crate) const KEYFRAME_REQ_RECONNECT_INIT: u8 = 1;

/// Errors returned by `nativeview-wire` server/client transport operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NvWireTransportError {
    Wire(NvWireError),
    Tls(String),
    Auth(String),
    Connect(String),
    Backpressure(String),
    Io(String),
}

impl From<NvWireError> for NvWireTransportError {
    fn from(e: NvWireError) -> Self {
        Self::Wire(e)
    }
}

impl fmt::Display for NvWireTransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wire(e) => write!(f, "wire protocol error: {e}"),
            Self::Tls(msg) => write!(f, "TLS error: {msg}"),
            Self::Auth(msg) => write!(f, "authentication error: {msg}"),
            Self::Connect(msg) => write!(f, "connect error: {msg}"),
            Self::Backpressure(msg) => write!(f, "wire backpressure: {msg}"),
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
        }
    }
}

impl std::error::Error for NvWireTransportError {}

/// Custom handshake token check (e.g. per-user tokens in multi-user fullstack apps).
#[cfg(feature = "server")]
pub type TokenVerifier = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Configuration for launching an [`NvWireServer`].
#[cfg(feature = "server")]
#[derive(Clone)]
pub struct NvWireServerConfig {
    pub quic_bind_addr: SocketAddr,
    pub wss_bind_addr: SocketAddr,
    pub bearer_token: String,
    /// Optional custom `Hello` token verifier; `None` keeps the constant-time comparison against
    /// `bearer_token` (`nv pair`).
    pub token_verifier: Option<TokenVerifier>,
    pub cert_sans: Vec<String>,
    /// Per-frame payload limit, clamped to `MIN_WIRE_FRAME_BYTES..=MAX_WIRE_FRAME_BYTES`.
    pub max_frame_bytes: usize,
    /// Allow plain `ws://` strictly on loopback peers (`127.0.0.1` / `::1`) for local browser dev
    /// when a self-signed WSS certificate is not trusted in the OS store.
    pub allow_plain_loopback_ws: bool,
    /// Bounded per-peer reliable outbound channel capacity (default `256`).
    pub peer_outbound_cap: usize,
    /// Evict peers whose reliable writer or full outbound queue stays stalled longer than this.
    pub slow_peer_timeout: Duration,
    /// Optional WebSocket HTTP Upgrade policy (enforces `Origin` / `Sec-Fetch-Site` CSWSH checks
    /// and cookie/Bearer auth via `accept_hdr_async`).
    pub ws_upgrade_policy: Option<Arc<dyn WsUpgradePolicy>>,
    /// QUIC keep-alive interval (default `5s`; preserves NAT mappings across idle windows).
    pub quic_keep_alive_interval: Option<Duration>,
    /// QUIC max idle timeout (default `30s`; bounds detection of silent UDP blackholes).
    pub quic_max_idle_timeout: Option<Duration>,
}

#[cfg(feature = "server")]
impl fmt::Debug for NvWireServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NvWireServerConfig")
            .field("quic_bind_addr", &self.quic_bind_addr)
            .field("wss_bind_addr", &self.wss_bind_addr)
            .field("has_token_verifier", &self.token_verifier.is_some())
            .field("has_ws_upgrade_policy", &self.ws_upgrade_policy.is_some())
            .field("cert_sans", &self.cert_sans)
            .field("max_frame_bytes", &self.max_frame_bytes)
            .field("peer_outbound_cap", &self.peer_outbound_cap)
            .field("slow_peer_timeout", &self.slow_peer_timeout)
            .field("allow_plain_loopback_ws", &self.allow_plain_loopback_ws)
            .finish_non_exhaustive()
    }
}

#[cfg(feature = "server")]
impl NvWireServerConfig {
    pub fn new(
        quic_bind_addr: SocketAddr,
        wss_bind_addr: SocketAddr,
        bearer_token: impl Into<String>,
    ) -> Self {
        Self {
            quic_bind_addr,
            wss_bind_addr,
            bearer_token: bearer_token.into(),
            token_verifier: None,
            cert_sans: Vec::new(),
            max_frame_bytes: DEFAULT_MAX_WIRE_FRAME_BYTES,
            allow_plain_loopback_ws: true,
            peer_outbound_cap: DEFAULT_PEER_OUTBOUND_CAP,
            slow_peer_timeout: DEFAULT_SLOW_PEER_TIMEOUT,
            ws_upgrade_policy: None,
            quic_keep_alive_interval: Some(DEFAULT_QUIC_KEEP_ALIVE),
            quic_max_idle_timeout: Some(DEFAULT_QUIC_MAX_IDLE_TIMEOUT),
        }
    }

    /// Replaces the static Bearer token check with `verifier`.
    pub fn with_token_verifier(mut self, verifier: TokenVerifier) -> Self {
        self.token_verifier = Some(verifier);
        self
    }

    /// Sets the bounded per-peer reliable outbound channel capacity (minimum `1`).
    pub fn with_peer_outbound_cap(mut self, cap: usize) -> Self {
        self.peer_outbound_cap = cap.max(1);
        self
    }

    /// Sets the slow-peer eviction deadline for stalled outbound queues and socket writes.
    pub fn with_slow_peer_timeout(mut self, timeout: Duration) -> Self {
        self.slow_peer_timeout = timeout;
        self
    }

    /// Installs a WebSocket HTTP Upgrade security policy (`CsrfPolicy` + `AuthResolver`).
    pub fn with_ws_upgrade_policy(mut self, policy: Arc<dyn WsUpgradePolicy>) -> Self {
        self.ws_upgrade_policy = Some(policy);
        self
    }

    /// Overrides the QUIC keep-alive interval.
    pub fn with_quic_keep_alive(mut self, interval: Option<Duration>) -> Self {
        self.quic_keep_alive_interval = interval;
        self
    }

    /// Overrides the QUIC max idle timeout.
    pub fn with_quic_idle_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.quic_max_idle_timeout = timeout;
        self
    }
}

/// Peer lifecycle and non-RPC frame event from [`NvWireServer::take_server_events`].
#[cfg(feature = "server")]
#[derive(Debug, Clone)]
pub enum NvWireServerEvent {
    /// A peer completed the `Hello` / `HelloAck` handshake (always precedes its frames).
    PeerConnected {
        session_id: u32,
        transport: NvWireTransportKind,
        bearer_token: String,
        client_capabilities: u32,
        /// Optional auth principal / metadata attached by [`WsUpgradePolicy`].
        upgrade_context: Option<Arc<dyn std::any::Any + Send + Sync>>,
    },
    /// One authenticated non-RPC frame (`UiScene`, `InputEvents`, `StateSync`, `Presence`, `Control`).
    Frame {
        session_id: u32,
        transport: NvWireTransportKind,
        frame: NvWireFrame,
    },
    /// The peer disconnected (clean `Bye`, abrupt drop, or `slow_peer_timeout` eviction).
    PeerDisconnected { session_id: u32 },
}

/// Lossless peer lifecycle and `Rpc | Push` frame event from [`NvWireServer::take_peer_events`].
#[cfg(feature = "server")]
#[derive(Debug, Clone)]
pub enum NvWirePeerEvent {
    /// A peer completed the `Hello` / `HelloAck` handshake (always precedes its frames).
    PeerConnected {
        session_id: u32,
        transport: NvWireTransportKind,
        /// The verified `Hello` Bearer token (resolve per-user principals from it).
        bearer_token: String,
        client_capabilities: u32,
    },
    /// One `NvWireChannel::Rpc | Push` frame, in per-peer order.
    Frame { session_id: u32, frame: NvWireFrame },
    /// The peer disconnected; drop its subscriptions and abort its in-flight RPC tasks.
    PeerDisconnected { session_id: u32 },
}

/// Configuration for connecting an [`NvWireClient`].
#[cfg(feature = "client")]
#[derive(Debug, Clone)]
pub struct NvWireClientConfig {
    pub bearer_token: String,
    pub client_name: String,
    pub server_name: String,
    pub cert_sha256: Option<[u8; 32]>,
    pub max_frame_bytes: usize,
    pub connect_timeout: Duration,
    pub fallback_delay: Duration,
    /// Optional extra HTTP headers attached on WebSocket (`ws://`/`wss://`) upgrade requests
    /// (e.g. `Origin`, `Sec-Fetch-Site`, `Cookie`).
    pub ws_extra_headers: Vec<(String, String)>,
    /// QUIC keep-alive interval (default `5s`; keeps NAT mappings alive on idle sessions).
    pub quic_keep_alive_interval: Option<Duration>,
    /// QUIC max idle timeout (default `30s`; bounds dead-link detection under hard blackholes).
    pub quic_max_idle_timeout: Option<Duration>,
}

#[cfg(feature = "client")]
impl NvWireClientConfig {
    pub fn new(bearer_token: impl Into<String>, client_name: impl Into<String>) -> Self {
        Self {
            bearer_token: bearer_token.into(),
            client_name: client_name.into(),
            server_name: "localhost".to_owned(),
            cert_sha256: None,
            max_frame_bytes: DEFAULT_MAX_WIRE_FRAME_BYTES,
            connect_timeout: Duration::from_secs(5),
            fallback_delay: DEFAULT_HAPPY_EYEBALLS_DELAY,
            ws_extra_headers: Vec::new(),
            quic_keep_alive_interval: Some(DEFAULT_QUIC_KEEP_ALIVE),
            quic_max_idle_timeout: Some(DEFAULT_QUIC_MAX_IDLE_TIMEOUT),
        }
    }

    pub fn with_cert_sha256(mut self, sha256: [u8; 32]) -> Self {
        self.cert_sha256 = Some(sha256);
        self
    }

    pub fn with_ws_header(
        mut self,
        name: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        self.ws_extra_headers.push((name.into(), value.into()));
        self
    }

    pub fn with_quic_keep_alive(mut self, interval: Option<Duration>) -> Self {
        self.quic_keep_alive_interval = interval;
        self
    }

    pub fn with_quic_idle_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.quic_max_idle_timeout = timeout;
        self
    }
}

/// Inbound frame received by [`NvWireServer`] from an authenticated peer.
#[cfg(feature = "server")]
#[derive(Debug, Clone)]
pub struct NvWireInboundMessage {
    pub session_id: nativeview_wire_core::WireSessionId,
    pub transport: NvWireTransportKind,
    pub frame: NvWireFrame,
}

/// Aggregate telemetry snapshot from [`NvWireServer`].
#[cfg(feature = "server")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NvWireServerMetrics {
    pub connected_peers: usize,
    pub frames_sent: u64,
    pub datagrams_sent: u64,
    pub frames_received: u64,
    pub wire_bytes_tx: u64,
    pub wire_bytes_rx: u64,
    pub rejected_handshakes: u64,
    pub dropped_outbound: u64,
    pub coalesced_presence: u64,
    pub slow_peers_evicted: u64,
}

/// Validates a pairing hostname or bracketed IPv6 literal.
#[cfg(feature = "client")]
pub fn is_valid_pair_host(host: &str) -> bool {
    if host.is_empty() || host.bytes().any(|b| b.is_ascii_whitespace()) {
        return false;
    }
    let bare = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    if bare.is_empty() {
        return false;
    }
    if host.starts_with('[') || host.ends_with(']') || bare.contains(':') {
        return bare.parse::<std::net::Ipv6Addr>().is_ok();
    }
    bare.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && !bare.starts_with('.')
        && !bare.ends_with('.')
        && !bare.starts_with('-')
        && !bare.ends_with('-')
}

/// Shared pairing URI parser and validator used by both `nativeview-runtime` and desktop/native shells.
///
/// Parses `addr` via [`parse_wire_uri`], applies optional transport/token/cert/path overrides,
/// validates host, non-zero port, non-empty Bearer token, and (when `require_cert_pin` is set)
/// TLS SHA-256 certificate pinning for encrypted transports.
#[cfg(feature = "client")]
pub fn resolve_pair_uri(
    addr: &str,
    token_override: &str,
    transport_override: Option<NvWireTransportKind>,
    cert_sha256_override: Option<[u8; 32]>,
    default_ws_path: Option<&str>,
    require_cert_pin: bool,
) -> Result<NvWireUri, NvWireTransportError> {
    let trimmed_addr = addr.trim();
    if trimmed_addr.is_empty() {
        return Err(NvWireTransportError::Connect(
            "pairing URI must not be empty".to_owned(),
        ));
    }
    let mut uri = parse_wire_uri(trimmed_addr)?;
    if let Some(transport) = transport_override
        && transport != NvWireTransportKind::Auto
    {
        uri.transport = transport;
    }
    if !is_valid_pair_host(&uri.host) {
        return Err(NvWireTransportError::Connect(
            "invalid pairing URI host".to_owned(),
        ));
    }
    if uri.quic_port == Some(0) || uri.wss_port == Some(0) {
        return Err(NvWireTransportError::Connect(
            "pairing URI port must be non-zero".to_owned(),
        ));
    }
    if uri.quic_port.is_none() && uri.wss_port.is_none() {
        return Err(NvWireTransportError::Connect(
            "pairing URI must specify host and port".to_owned(),
        ));
    }
    let trimmed_token = token_override.trim();
    if !trimmed_token.is_empty() {
        uri.token = trimmed_token.to_owned();
    }
    if uri.token.trim().is_empty() {
        return Err(NvWireTransportError::Auth(
            "missing pairing token".to_owned(),
        ));
    }
    if let Some(hash) = cert_sha256_override {
        uri.cert_sha256 = Some(hash);
    }
    if uri.path.is_empty()
        && let Some(path) = default_ws_path
    {
        uri.path = path.to_owned();
    }
    let requires_pin = matches!(
        uri.transport,
        NvWireTransportKind::Quic
            | NvWireTransportKind::WebTransport
            | NvWireTransportKind::Wss
            | NvWireTransportKind::Auto
    );
    if require_cert_pin && requires_pin && uri.cert_sha256.is_none() {
        return Err(NvWireTransportError::Tls(
            "TLS-pinned pairing transport requires cert_sha256".to_owned(),
        ));
    }
    Ok(uri)
}

/// Connection parameters for live thin-client pairing mode (`--pair-connect`).
#[cfg(feature = "client")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairConnectConfig {
    /// Target `nv://pair?...` URI, `quic://`, `https://`, `wss://`, `ws://`, or `host:port`.
    pub addr: String,
    /// Shared Bearer token printed by `nv pair`.
    pub token: String,
    /// Wire transport protocol (`auto`, `quic`, `webtransport`, `wss`, or `ws`).
    pub transport: NvWireTransportKind,
    /// Optional pinned SHA-256 leaf certificate digest (auto-parsed from `nv://pair?...`).
    pub cert_sha256: Option<[u8; 32]>,
    /// WebSocket / WebTransport path.
    pub ws_path: String,
    /// Maximum time to wait for Frame 1 on initial connect / `--screenshot`.
    pub initial_frame_timeout: Duration,
}

#[cfg(feature = "client")]
impl PairConnectConfig {
    pub fn new(
        addr: impl Into<String>,
        token: impl Into<String>,
        transport: NvWireTransportKind,
    ) -> Self {
        Self {
            addr: addr.into(),
            token: token.into(),
            transport,
            cert_sha256: None,
            ws_path: DEFAULT_WIRE_WSS_PATH.to_owned(),
            initial_frame_timeout: Duration::from_secs(5),
        }
    }

    pub fn with_cert_sha256(mut self, sha256: [u8; 32]) -> Self {
        self.cert_sha256 = Some(sha256);
        self
    }

    pub fn resolve_uri(&self) -> Result<NvWireUri, NvWireTransportError> {
        resolve_pair_uri(
            &self.addr,
            &self.token,
            Some(self.transport),
            self.cert_sha256,
            Some(&self.ws_path),
            false,
        )
    }
}
