//! Unified QUIC (`nv-wire-2`), HTTP/3 WebTransport (`h3`), and TLS WebSocket (`wss://`)
//! Happy-Eyeballs wire transport for Native View Engine.
//!
//! ![Fullstack Wire & RPC Flow](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate (which re-exports this crate as `nativeview::wire` when `rpc-wire` or `sync-server` is
//! enabled). Depend on `nativeview-wire` directly when embedding the native QUIC / WebTransport /
//! WebSocket client or server transport for live device pairing (`nv pair`), multiplayer CRDT
//! rooms, or streaming RPC.
//!
//! ## Quick Start
//!
//! Generate a Bearer token and resolve a pairing URI before launching [`NvWireServer`] or
//! connecting [`NvWireClient`]:
//!
//! ```rust
//! # #[cfg(all(feature = "client", feature = "server"))]
//! # fn main() {
//! use nativeview_wire::{
//!     generate_bearer_token, verify_bearer_token, NvWireTransportKind, PairConnectConfig,
//! };
//!
//! let token = generate_bearer_token();
//! assert!(verify_bearer_token(&token, &token));
//!
//! let cfg = PairConnectConfig::new("127.0.0.1:8091", &token, NvWireTransportKind::Auto);
//! let uri = cfg.resolve_uri().expect("valid pairing URI");
//! assert_eq!(uri.host, "127.0.0.1");
//! assert_eq!(uri.quic_port, Some(8091));
//! # }
//! # #[cfg(not(all(feature = "client", feature = "server")))]
//! # fn main() {}
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Enables |
//! | :--- | :---: | :--- |
//! | `client` | Yes | [`NvWireClient`], [`ReconnectingWireClient`], [`RpcLane`], [`WireResyncState`], client SHA-256 TLS pinning |
//! | `server` | Yes | [`NvWireServer`], [`NvDevCertificate`], [`NvWireRpcHandle`], [`WsUpgradePolicy`], Bearer token generation |
//!
//! ## Architecture & Key Types
//!
//! - [`client`] & [`reconnect`] — Single-connection [`NvWireClient`] and auto-reconnecting
//!   [`ReconnectingWireClient`] with Happy-Eyeballs QUIC-to-WSS racing (`250ms`).
//! - [`server`] — Dual-ALPN (`h3` + `nv-wire-2`) QUIC/WebTransport and WSS [`NvWireServer`] with
//!   bounded per-peer lanes and slow-peer eviction.
//! - [`rpc_lane`] — Lossless `Rpc | Push` channel demuxed off the lossy UI queue (riding a
//!   dedicated QUIC/WebTransport bidi stream when negotiated).
//! - [`tls`] — 13-day ECDSA P-256 self-signed dev certificates (`<= 14 days` browser WebTransport
//!   rule) and constant-time SHA-256 certificate pinning.
//! - Re-exports all sans-I/O framing primitives from [`nativeview_wire_core`].

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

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
    /// Underlying `NvWireFrame` protocol decode/validation error.
    Wire(NvWireError),
    /// TLS configuration, certificate generation, or SHA-256 pin verification failure.
    Tls(String),
    /// Handshake authentication or Bearer-token rejection.
    Auth(String),
    /// Connection establishment, URI validation, or timeout failure.
    Connect(String),
    /// Bounded outbound queue or RPC lane is full.
    Backpressure(String),
    /// Underlying socket, stream, or channel I/O failure.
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
    /// UDP bind address for dual-ALPN QUIC (`nv-wire-2`) and HTTP/3 WebTransport (`h3`).
    pub quic_bind_addr: SocketAddr,
    /// TCP bind address for TLS WebSocket (`wss://`) / loopback `ws://` fallback.
    pub wss_bind_addr: SocketAddr,
    /// Shared Bearer token checked in constant time when `token_verifier` is `None`.
    pub bearer_token: String,
    /// Optional custom `Hello` token verifier; `None` keeps the constant-time comparison against
    /// `bearer_token` (`nv pair`).
    pub token_verifier: Option<TokenVerifier>,
    /// Optional HTTP `Cookie` name checked for zero-RTT WebSocket upgrade authentication.
    pub auth_cookie_name: Option<String>,
    /// Extra Subject Alternative Names (hostnames or LAN IPs) embedded in the dev certificate.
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
            .field("auth_cookie_name", &self.auth_cookie_name)
            .field("has_ws_upgrade_policy", &self.ws_upgrade_policy.is_some())
            .field("cert_sans", &self.cert_sans)
            .field("max_frame_bytes", &self.max_frame_bytes)
            .field("peer_outbound_cap", &self.peer_outbound_cap)
            .field("slow_peer_timeout", &self.slow_peer_timeout)
            .field("allow_plain_loopback_ws", &self.allow_plain_loopback_ws)
            .field("quic_keep_alive_interval", &self.quic_keep_alive_interval)
            .field("quic_max_idle_timeout", &self.quic_max_idle_timeout)
            .finish_non_exhaustive()
    }
}

#[cfg(feature = "server")]
impl NvWireServerConfig {
    /// Creates a server configuration bound to `quic_bind_addr` and `wss_bind_addr` with `bearer_token`.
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
            auth_cookie_name: None,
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

    /// Configures an HTTP `Cookie` name checked for zero-RTT WebSocket upgrade authentication.
    pub fn with_auth_cookie_name(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        self.auth_cookie_name = (!name.is_empty()).then_some(name);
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
        /// Server-assigned session identifier for this peer.
        session_id: u32,
        /// Negotiated transport protocol (`Quic`, `WebTransport`, `Wss`, or `Ws`).
        transport: NvWireTransportKind,
        /// Verified Bearer token presented in the client's `Hello`.
        bearer_token: String,
        /// Capability flags advertised by the client (`NV_WIRE_CAP_*`).
        client_capabilities: u32,
        /// Optional auth principal / metadata attached by [`WsUpgradePolicy`].
        upgrade_context: Option<Arc<dyn std::any::Any + Send + Sync>>,
    },
    /// One authenticated non-RPC frame (`UiScene`, `InputEvents`, `StateSync`, `Presence`, `Control`).
    Frame {
        /// Session identifier of the sending peer.
        session_id: u32,
        /// Transport over which the frame arrived.
        transport: NvWireTransportKind,
        /// Decoded wire frame.
        frame: NvWireFrame,
    },
    /// The peer disconnected (clean `Bye`, abrupt drop, or `slow_peer_timeout` eviction).
    PeerDisconnected {
        /// Session identifier of the disconnected peer.
        session_id: u32,
    },
}

/// Lossless peer lifecycle and `Rpc | Push` frame event from [`NvWireServer::take_peer_events`].
#[cfg(feature = "server")]
#[derive(Debug, Clone)]
pub enum NvWirePeerEvent {
    /// A peer completed the `Hello` / `HelloAck` handshake (always precedes its frames).
    PeerConnected {
        /// Server-assigned session identifier for this peer.
        session_id: u32,
        /// Negotiated transport protocol.
        transport: NvWireTransportKind,
        /// The verified `Hello` Bearer token (resolve per-user principals from it).
        bearer_token: String,
        /// Capability flags advertised by the client (`NV_WIRE_CAP_*`).
        client_capabilities: u32,
    },
    /// One `NvWireChannel::Rpc | Push` frame, in per-peer order.
    Frame {
        /// Session identifier of the sending peer.
        session_id: u32,
        /// Decoded RPC or Push wire frame.
        frame: NvWireFrame,
    },
    /// The peer disconnected; drop its subscriptions and abort its in-flight RPC tasks.
    PeerDisconnected {
        /// Session identifier of the disconnected peer.
        session_id: u32,
    },
}

/// Configuration for connecting an [`NvWireClient`].
#[cfg(feature = "client")]
#[derive(Debug, Clone)]
pub struct NvWireClientConfig {
    /// Bearer token sent inside the initial TLS 1.3 `Hello` frame.
    pub bearer_token: String,
    /// Human-readable client identifier advertised during handshake.
    pub client_name: String,
    /// TLS SNI server name (defaults to `"localhost"`).
    pub server_name: String,
    /// Optional pinned server leaf certificate SHA-256 digest.
    pub cert_sha256: Option<[u8; 32]>,
    /// Maximum accepted inbound frame payload size in bytes.
    pub max_frame_bytes: usize,
    /// Maximum wait time for initial connection + handshake.
    pub connect_timeout: Duration,
    /// Happy-Eyeballs head-start delay before racing `wss://` alongside QUIC.
    pub fallback_delay: Duration,
    /// Optional extra HTTP headers attached on WebSocket (`ws://`/`wss://`) upgrade requests
    /// (e.g. `Origin`, `Sec-Fetch-Site`, `Cookie`).
    pub ws_extra_headers: Vec<(String, String)>,
    /// Optional opaque upgrade ticket offered via `Sec-WebSocket-Protocol: nv.v2, nv.auth.<ticket>`.
    pub ws_auth_ticket: Option<String>,
    /// QUIC keep-alive interval (default `5s`; keeps NAT mappings alive on idle sessions).
    pub quic_keep_alive_interval: Option<Duration>,
    /// QUIC max idle timeout (default `30s`; bounds dead-link detection under hard blackholes).
    pub quic_max_idle_timeout: Option<Duration>,
}

#[cfg(feature = "client")]
impl NvWireClientConfig {
    /// Creates a client configuration with default timeouts, frame cap, and Happy-Eyeballs delay.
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
            ws_auth_ticket: None,
            quic_keep_alive_interval: Some(DEFAULT_QUIC_KEEP_ALIVE),
            quic_max_idle_timeout: Some(DEFAULT_QUIC_MAX_IDLE_TIMEOUT),
        }
    }

    /// Pins TLS verification to the server certificate with SHA-256 digest `sha256`.
    pub fn with_cert_sha256(mut self, sha256: [u8; 32]) -> Self {
        self.cert_sha256 = Some(sha256);
        self
    }

    /// Appends an HTTP header to WebSocket (`ws://`/`wss://`) upgrade requests.
    pub fn with_ws_header(
        mut self,
        name: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        self.ws_extra_headers.push((name.into(), value.into()));
        self
    }

    /// Configures an opaque upgrade ticket sent via `Sec-WebSocket-Protocol: nv.v2, nv.auth.<ticket>`.
    pub fn with_ws_auth_ticket(mut self, ticket: impl Into<String>) -> Self {
        self.ws_auth_ticket = Some(ticket.into());
        self
    }

    /// Overrides the QUIC keep-alive ping interval (`None` disables QUIC keep-alive pings).
    pub fn with_quic_keep_alive(mut self, interval: Option<Duration>) -> Self {
        self.quic_keep_alive_interval = interval;
        self
    }

    /// Overrides the QUIC maximum idle timeout (`None` disables the QUIC idle timeout).
    pub fn with_quic_idle_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.quic_max_idle_timeout = timeout;
        self
    }
}

/// Inbound frame received by [`NvWireServer`] from an authenticated peer.
#[cfg(feature = "server")]
#[derive(Debug, Clone)]
pub struct NvWireInboundMessage {
    /// Session identifier of the sending peer.
    pub session_id: nativeview_wire_core::WireSessionId,
    /// Transport protocol over which the frame arrived.
    pub transport: NvWireTransportKind,
    /// Decoded wire frame.
    pub frame: NvWireFrame,
}

/// Aggregate telemetry snapshot from [`NvWireServer`].
#[cfg(feature = "server")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NvWireServerMetrics {
    /// Number of currently authenticated active peers.
    pub connected_peers: usize,
    /// Cumulative reliable frames queued/sent across all peers.
    pub frames_sent: u64,
    /// Cumulative unreliable datagrams sent across all peers.
    pub datagrams_sent: u64,
    /// Cumulative authenticated inbound frames received.
    pub frames_received: u64,
    /// Cumulative outbound wire bytes transmitted.
    pub wire_bytes_tx: u64,
    /// Cumulative inbound wire bytes received.
    pub wire_bytes_rx: u64,
    /// Number of handshakes rejected due to auth or schema mismatch.
    pub rejected_handshakes: u64,
    /// Number of outbound frames dropped due to full per-peer bounded queues.
    pub dropped_outbound: u64,
    /// Number of presence updates coalesced/overwritten for WebSocket peers.
    pub coalesced_presence: u64,
    /// Number of stalled peers evicted past `slow_peer_timeout`.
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
    /// Creates a pairing config targeting `addr` with Bearer `token` and preferred `transport`.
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

    /// Pins TLS verification to the server certificate with SHA-256 digest `sha256`.
    pub fn with_cert_sha256(mut self, sha256: [u8; 32]) -> Self {
        self.cert_sha256 = Some(sha256);
        self
    }

    /// Parses and validates the target pairing endpoint URI via [`resolve_pair_uri`].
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
