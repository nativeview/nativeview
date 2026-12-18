//! Unified dual-ALPN QUIC (`nv-wire-2`) + HTTP/3 WebTransport (`h3`) + TLS WebSocket (`wss://`)
//! server running on ONE UDP socket + ONE TCP fallback socket with RFC 9221 datagrams, bounded
//! per-peer backpressure, 1-slot coalesced WSS presence mailboxes, and CSWSH upgrade protection.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use bytes::Bytes;
use crossbeam_channel::{unbounded, Receiver};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, Notify};
use tokio_rustls::TlsAcceptor;

use nativeview_wire_core::{
    NvWireChannel, NvWireFrame, NvWireKind, NvWireTransportKind, DEFAULT_WIRE_SCHEMA_VERSION,
    MAX_WIRE_FRAME_BYTES, NV_WIRE_FLAG_DATAGRAM, NV_WIRE_FLAG_XXH64,
};

use super::peers::{handle_quic_or_wt_connection, handle_tcp_ws_connection};
use super::state::{
    PeerDatagramSink, PeerSendStatus, PeerTable, SharedServerState, PEER_EVENTS_CAP,
    SERVER_EVENTS_CAP,
};
use crate::framing::{build_wire_header, encode_wire_frame_bytes};
use crate::tls::{
    build_dual_alpn_quic_server_config_with_transport, build_wss_server_config, NvDevCertificate,
};
use crate::{
    NvWireInboundMessage, NvWirePeerEvent, NvWireServerConfig, NvWireServerEvent,
    NvWireServerMetrics, NvWireTransportError,
};

/// Smallest accepted `NvWireServerConfig::max_frame_bytes` (fits every handshake frame).
pub const MIN_WIRE_FRAME_BYTES: usize = 1024;

pub use super::rpc::NvWireRpcHandle;

/// Live dual-ALPN QUIC/WebTransport + TLS WebSocket (`wss://`) server.
pub struct NvWireServer {
    quic_addr: SocketAddr,
    wss_addr: SocketAddr,
    cert: NvDevCertificate,
    pub(super) state: Arc<SharedServerState>,
    pub(super) inbound_rx: Receiver<NvWireInboundMessage>,
    pub(super) quic_endpoint: quinn::Endpoint,
    runtime_handle: tokio::runtime::Handle,
    runtime: Option<Arc<tokio::runtime::Runtime>>,
    pub(super) _shutdown_tx: tokio::sync::watch::Sender<bool>,
}

impl NvWireServer {
    /// Starts a server using an internal multi-threaded Tokio runtime.
    pub fn bind_sync(config: NvWireServerConfig) -> Result<Self, NvWireTransportError> {
        let rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .map_err(|e| NvWireTransportError::Io(e.to_string()))?,
        );
        let mut server = rt.block_on(Self::bind_async(config))?;
        server.runtime = Some(rt);
        Ok(server)
    }

    /// Starts the dual-ALPN QUIC + WSS server on the current Tokio runtime.
    pub async fn bind_async(config: NvWireServerConfig) -> Result<Self, NvWireTransportError> {
        if config.token_verifier.is_none()
            && config.ws_upgrade_policy.is_none()
            && config.bearer_token.trim().is_empty()
        {
            return Err(NvWireTransportError::Auth(
                "server bearer_token must not be empty".to_owned(),
            ));
        }
        let cert = NvDevCertificate::generate(&config.cert_sans)?;
        let quic_server_cfg = build_dual_alpn_quic_server_config_with_transport(
            &cert,
            config.quic_keep_alive_interval,
            config.quic_max_idle_timeout,
        )?;
        let udp_socket = std::net::UdpSocket::bind(config.quic_bind_addr)
            .map_err(|e| NvWireTransportError::Io(format!("UDP bind failed: {e}")))?;
        let ep_cfg = web_transport_quinn::crypto::endpoint_config()
            .map_err(|e| NvWireTransportError::Tls(format!("QUIC endpoint config failed: {e}")))?;
        let quic_endpoint = quinn::Endpoint::new(
            ep_cfg,
            Some(quic_server_cfg),
            udp_socket,
            Arc::new(quinn::TokioRuntime),
        )
        .map_err(|e| NvWireTransportError::Io(format!("QUIC endpoint failed: {e}")))?;
        let quic_addr = quic_endpoint
            .local_addr()
            .map_err(|e| NvWireTransportError::Io(e.to_string()))?;

        let tcp_listener = TcpListener::bind(config.wss_bind_addr)
            .await
            .map_err(|e| NvWireTransportError::Io(format!("TCP/WSS bind failed: {e}")))?;
        let wss_addr = tcp_listener
            .local_addr()
            .map_err(|e| NvWireTransportError::Io(e.to_string()))?;

        let tls_acceptor = TlsAcceptor::from(build_wss_server_config(&cert)?);
        let (inbound_tx, inbound_rx) = unbounded();
        let state = Arc::new(SharedServerState {
            bearer_token: config.bearer_token,
            token_verifier: config.token_verifier,
            auth_cookie_name: config.auth_cookie_name,
            ws_upgrade_policy: config.ws_upgrade_policy,
            schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
            max_frame_bytes: config
                .max_frame_bytes
                .clamp(MIN_WIRE_FRAME_BYTES, MAX_WIRE_FRAME_BYTES),
            peer_outbound_cap: config.peer_outbound_cap.max(1),
            slow_peer_timeout: config.slow_peer_timeout,
            next_session_id: AtomicU32::new(1),
            had_scene_frame: AtomicBool::new(false),
            latest_keyframe: Mutex::new(None),
            peers: Mutex::new(PeerTable::default()),
            inbound_tx,
            inbound_notify: Arc::new(Notify::new()),
            peer_events: OnceLock::new(),
            server_events: OnceLock::new(),
            frames_sent: AtomicU64::new(0),
            datagrams_sent: AtomicU64::new(0),
            frames_received: AtomicU64::new(0),
            wire_bytes_tx: AtomicU64::new(0),
            wire_bytes_rx: AtomicU64::new(0),
            rejected_handshakes: AtomicU64::new(0),
            dropped_outbound: AtomicU64::new(0),
            coalesced_presence: AtomicU64::new(0),
            slow_peers_evicted: AtomicU64::new(0),
            shutdown: AtomicBool::new(false),
            shutdown_notify: Arc::new(Notify::new()),
        });

        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

        let ep_clone = quic_endpoint.clone();
        let state_quic = Arc::clone(&state);
        let mut shutdown_quic = shutdown_rx.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown_quic.changed() => break,
                    incoming = ep_clone.accept() => {
                        let Some(incoming) = incoming else { break };
                        let st = Arc::clone(&state_quic);
                        tokio::spawn(async move {
                            if let Ok(conn) = incoming.await {
                                handle_quic_or_wt_connection(conn, st).await;
                            }
                        });
                    }
                }
            }
        });

        let state_wss = Arc::clone(&state);
        let mut shutdown_wss = shutdown_rx;
        let allow_plain_loopback_ws = config.allow_plain_loopback_ws;
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown_wss.changed() => break,
                    accepted = tcp_listener.accept() => {
                        let Ok((stream, peer_addr)) = accepted else { break };
                        let st = Arc::clone(&state_wss);
                        let acc = tls_acceptor.clone();
                        tokio::spawn(async move {
                            handle_tcp_ws_connection(
                                stream,
                                peer_addr,
                                acc,
                                allow_plain_loopback_ws,
                                st,
                            )
                            .await;
                        });
                    }
                }
            }
        });

        Ok(Self {
            quic_addr,
            wss_addr,
            cert,
            state,
            inbound_rx,
            quic_endpoint,
            runtime_handle: tokio::runtime::Handle::current(),
            runtime: None,
            _shutdown_tx: shutdown_tx,
        })
    }

    /// Tokio runtime driving the wire server's peer tasks.
    pub fn runtime_handle(&self) -> &tokio::runtime::Handle {
        &self.runtime_handle
    }

    /// Effective per-frame payload limit (`max_frame_bytes` clamped to `1 KiB..=64 MiB`).
    pub fn max_frame_bytes(&self) -> usize {
        self.state.max_frame_bytes
    }

    /// Installs (once) and returns the unified lifecycle + non-RPC frame event lane
    /// (`PeerConnected`, `Frame`, `PeerDisconnected`).
    ///
    /// Independent from [`Self::take_peer_events`] so `SyncWireServer` and `WireRpcServer` can
    /// coexist cleanly on the same `NvWireServer`.
    pub fn take_server_events(&self) -> Option<mpsc::Receiver<NvWireServerEvent>> {
        let (tx, rx) = mpsc::channel(SERVER_EVENTS_CAP);
        self.state.server_events.set(tx).ok().map(|()| rx)
    }

    /// Installs (once) and returns the lossless peer lifecycle + `Rpc | Push` event lane.
    pub fn take_peer_events(&self) -> Option<mpsc::Receiver<NvWirePeerEvent>> {
        let (tx, rx) = mpsc::channel(PEER_EVENTS_CAP);
        self.state.peer_events.set(tx).ok().map(|()| rx)
    }

    /// Cloneable per-peer `Rpc | Push` sender.
    pub fn rpc_handle(&self) -> NvWireRpcHandle {
        NvWireRpcHandle::new(Arc::clone(&self.state), self.runtime_handle.clone())
    }

    /// Returns the bound UDP socket address for QUIC / HTTP/3 WebTransport connections.
    pub fn quic_addr(&self) -> SocketAddr {
        self.quic_addr
    }

    /// Returns the bound TCP socket address for WSS / loopback WS connections.
    pub fn wss_addr(&self) -> SocketAddr {
        self.wss_addr
    }

    /// Returns the server leaf certificate's raw 32-byte SHA-256 fingerprint.
    pub fn cert_sha256(&self) -> [u8; 32] {
        self.cert.sha256
    }

    /// Returns the server leaf certificate's SHA-256 fingerprint as 64 lowercase hex chars.
    pub fn cert_sha256_hex(&self) -> String {
        self.cert.sha256_hex()
    }

    /// Returns the server leaf certificate's SHA-256 fingerprint encoded as standard Base64.
    pub fn cert_sha256_base64(&self) -> String {
        self.cert.sha256_base64()
    }

    /// Returns the generated [`NvDevCertificate`] used by both QUIC and WSS listeners.
    pub fn dev_certificate(&self) -> &NvDevCertificate {
        &self.cert
    }

    /// Live remote socket address for `session_id` (reflects QUIC NAT-rebinding migrations).
    pub fn peer_remote_addr(&self, session_id: u32) -> Option<SocketAddr> {
        self.state.peer_remote_addr(session_id)
    }

    /// Returns the number of currently connected authenticated peers.
    pub fn peer_count(&self) -> usize {
        self.state
            .peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active
            .len()
    }

    /// Returns `true` if at least one connected peer uses QUIC or WebTransport.
    pub fn has_quic_peers(&self) -> bool {
        self.state
            .peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active
            .values()
            .any(|p| {
                matches!(
                    p.transport,
                    NvWireTransportKind::Quic | NvWireTransportKind::WebTransport
                )
            })
    }

    /// Polls until at least `min_peers` peers are connected or `timeout` elapses.
    pub fn wait_for_peers(&self, min_peers: usize, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if self.peer_count() >= min_peers {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        self.peer_count() >= min_peers
    }

    /// Returns an aggregate snapshot of server traffic and peer telemetry counters.
    pub fn metrics(&self) -> NvWireServerMetrics {
        NvWireServerMetrics {
            connected_peers: self.peer_count(),
            frames_sent: self.state.frames_sent.load(Ordering::Relaxed),
            datagrams_sent: self.state.datagrams_sent.load(Ordering::Relaxed),
            frames_received: self.state.frames_received.load(Ordering::Relaxed),
            wire_bytes_tx: self.state.wire_bytes_tx.load(Ordering::Relaxed),
            wire_bytes_rx: self.state.wire_bytes_rx.load(Ordering::Relaxed),
            rejected_handshakes: self.state.rejected_handshakes.load(Ordering::Relaxed),
            dropped_outbound: self.state.dropped_outbound.load(Ordering::Relaxed),
            coalesced_presence: self.state.coalesced_presence.load(Ordering::Relaxed),
            slow_peers_evicted: self.state.slow_peers_evicted.load(Ordering::Relaxed),
        }
    }

    /// Checks and clears the one-shot `needs_digest` flag for `session_id`.
    pub fn take_peer_needs_digest(&self, session_id: u32) -> bool {
        let mut table = self.state.peers.lock().unwrap_or_else(|e| e.into_inner());
        let Some(peer) = table.active.get_mut(&session_id) else {
            return false;
        };
        let flag = peer.needs_digest;
        peer.needs_digest = false;
        flag
    }

    /// Returns `true` if `session_id` is currently waiting for a fresh `SceneKeyframe`.
    pub fn peer_needs_keyframe(&self, session_id: u32) -> bool {
        self.state
            .peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active
            .get(&session_id)
            .is_some_and(|p| p.needs_keyframe)
    }

    /// Returns `true` when `session_id` is connected and its bounded reliable channel has free space.
    pub fn peer_has_reliable_capacity(&self, session_id: u32) -> bool {
        self.state
            .peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active
            .get(&session_id)
            .is_some_and(|p| p.reliable_tx.capacity() > 0)
    }

    /// Sweeps peers whose bounded reliable lane has remained stalled past `slow_peer_timeout`.
    pub fn evict_stalled_peers_if_expired(&self) -> u64 {
        self.state.evict_stalled_peers_if_expired()
    }

    /// Forcefully evicts `session_id`, causing its peer task to exit and emit `PeerDisconnected`.
    pub fn evict_peer(&self, session_id: u32) -> bool {
        let table = self.state.peers.lock().unwrap_or_else(|e| e.into_inner());
        let Some(peer) = table.active.get(&session_id) else {
            return false;
        };
        peer.evict_notify.notify_one();
        true
    }

    /// Broadcasts one `NvWireFrame` to all connected peers (QUIC, WebTransport, and WSS/WS).
    ///
    /// Bounded per-peer reliable channels never grow unboundedly: on `Full`, intermediate
    /// `CommandDelta`s set `needs_keyframe` and trigger a producer `KeyframeRequest`, `CrdtDelta`s
    /// set `needs_digest`, and peers stalled past `slow_peer_timeout` are evicted cleanly.
    pub fn broadcast_frame(&self, frame: &NvWireFrame) -> Result<usize, NvWireTransportError> {
        let header = frame.header()?;
        let encoded = encode_wire_frame_bytes(header, &frame.payload)?;
        Ok(self.broadcast_encoded_reliable(frame.kind, encoded))
    }

    pub(super) fn mark_command_delta_without_peers(&self) {
        let mut kf_guard = self
            .state
            .latest_keyframe
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *kf_guard = None;
        self.state.had_scene_frame.store(true, Ordering::Release);
    }

    pub(super) fn broadcast_encoded_reliable(&self, kind: NvWireKind, encoded: Bytes) -> usize {
        let encoded_len = encoded.len();
        let now = Instant::now();
        let mut kf_requests: Vec<(u32, NvWireTransportKind)> = Vec::new();
        let mut delivered = 0usize;
        let mut dropped = 0u64;
        let mut evicted = 0u64;
        {
            let mut kf_guard = self
                .state
                .latest_keyframe
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut table = self.state.peers.lock().unwrap_or_else(|e| e.into_inner());
            let peer_count = table.active.len();
            let mut remaining = Some(encoded);
            match kind {
                NvWireKind::SceneKeyframe => {
                    *kf_guard = if peer_count == 0 {
                        remaining.take()
                    } else {
                        remaining.as_ref().cloned()
                    };
                    self.state.had_scene_frame.store(true, Ordering::Release);
                }
                NvWireKind::CommandDelta => {
                    *kf_guard = None;
                    self.state.had_scene_frame.store(true, Ordering::Release);
                }
                _ => {}
            }
            if let Some(payload) = remaining {
                let mut left = peer_count;
                let mut owned = Some(payload);
                for (&sid, peer) in table.active.iter_mut() {
                    left -= 1;
                    let frame_bytes = if left == 0 {
                        owned.take().unwrap_or_default()
                    } else {
                        owned.as_ref().cloned().unwrap_or_default()
                    };
                    match peer.try_enqueue_reliable(
                        kind,
                        frame_bytes,
                        self.state.slow_peer_timeout,
                        now,
                    ) {
                        PeerSendStatus::Sent => delivered += 1,
                        PeerSendStatus::DroppedNeedsKeyframe { emit_kf_request } => {
                            dropped += 1;
                            if emit_kf_request {
                                kf_requests.push((sid, peer.transport));
                            }
                        }
                        PeerSendStatus::DroppedNeedsDigest
                        | PeerSendStatus::DroppedBackpressure => {
                            dropped += 1;
                        }
                        PeerSendStatus::EvictedSlowPeer { newly_evicted } => {
                            dropped += 1;
                            if newly_evicted {
                                evicted += 1;
                            }
                        }
                        PeerSendStatus::PeerGone => {}
                    }
                }
            }
        }
        for (sid, transport) in kf_requests {
            self.state.forward_inbound_sync(
                sid,
                transport,
                NvWireFrame::new(NvWireKind::KeyframeRequest, 0, Vec::new()),
            );
        }
        if delivered > 0 {
            self.state
                .frames_sent
                .fetch_add(delivered as u64, Ordering::Relaxed);
            self.state
                .wire_bytes_tx
                .fetch_add((encoded_len * delivered) as u64, Ordering::Relaxed);
        }
        if dropped > 0 {
            self.state
                .dropped_outbound
                .fetch_add(dropped, Ordering::Relaxed);
        }
        if evicted > 0 {
            self.state
                .slow_peers_evicted
                .fetch_add(evicted, Ordering::Relaxed);
        }
        delivered
    }

    /// Sends one pre-encoded reliable `NvWireFrame` (`Bytes`) directly to `session_id` without
    /// re-encoding or modifying `latest_keyframe`.
    pub fn send_raw_reliable_to_peer(
        &self,
        session_id: u32,
        kind: NvWireKind,
        encoded: Bytes,
    ) -> Result<bool, NvWireTransportError> {
        let len = encoded.len() as u64;
        let now = Instant::now();
        let (status, transport) = {
            let mut table = self.state.peers.lock().unwrap_or_else(|e| e.into_inner());
            let Some(peer) = table.active.get_mut(&session_id) else {
                return Ok(false);
            };
            let transport = peer.transport;
            let status =
                peer.try_enqueue_reliable(kind, encoded, self.state.slow_peer_timeout, now);
            (status, transport)
        };

        match status {
            PeerSendStatus::Sent => {
                self.state.frames_sent.fetch_add(1, Ordering::Relaxed);
                self.state.wire_bytes_tx.fetch_add(len, Ordering::Relaxed);
                Ok(true)
            }
            PeerSendStatus::PeerGone => Ok(false),
            PeerSendStatus::DroppedNeedsKeyframe { emit_kf_request } => {
                self.state.dropped_outbound.fetch_add(1, Ordering::Relaxed);
                if emit_kf_request {
                    self.state.forward_inbound_sync(
                        session_id,
                        transport,
                        NvWireFrame::new(NvWireKind::KeyframeRequest, 0, Vec::new()),
                    );
                }
                Err(NvWireTransportError::Backpressure(
                    "peer reliable outbound queue full (needs keyframe)".to_owned(),
                ))
            }
            PeerSendStatus::DroppedNeedsDigest => {
                self.state.dropped_outbound.fetch_add(1, Ordering::Relaxed);
                Err(NvWireTransportError::Backpressure(
                    "peer reliable outbound queue full (needs digest)".to_owned(),
                ))
            }
            PeerSendStatus::DroppedBackpressure => {
                self.state.dropped_outbound.fetch_add(1, Ordering::Relaxed);
                Err(NvWireTransportError::Backpressure(
                    "peer reliable outbound queue full".to_owned(),
                ))
            }
            PeerSendStatus::EvictedSlowPeer { newly_evicted } => {
                self.state.dropped_outbound.fetch_add(1, Ordering::Relaxed);
                if newly_evicted {
                    self.state.slow_peers_evicted.fetch_add(1, Ordering::Relaxed);
                }
                Err(NvWireTransportError::Backpressure(
                    "slow peer evicted past slow_peer_timeout".to_owned(),
                ))
            }
        }
    }

    /// Sends one `NvWireFrame` directly to a single connected peer identified by `session_id`
    /// without broadcasting to other peers or modifying `latest_keyframe`.
    pub fn send_frame_to_peer(
        &self,
        session_id: u32,
        frame: &NvWireFrame,
    ) -> Result<bool, NvWireTransportError> {
        let header = frame.header()?;
        let encoded = encode_wire_frame_bytes(header, &frame.payload)?;
        self.send_raw_reliable_to_peer(session_id, frame.kind, encoded)
    }

    /// Sends a targeted [`NvWireKind::SceneKeyframe`] to a single peer (e.g. in response to a
    /// `KeyframeRequest`) without resetting other healthy peers or copying into an intermediate `Vec`.
    pub fn send_scene_keyframe_to_peer(
        &self,
        session_id: u32,
        sequence: u32,
        scene_archive: &[u8],
    ) -> Result<bool, NvWireTransportError> {
        let header = build_wire_header(
            NvWireChannel::UiScene,
            NvWireKind::SceneKeyframe,
            NV_WIRE_FLAG_XXH64,
            sequence,
            scene_archive.len(),
        )?;
        if !self
            .state
            .peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active
            .contains_key(&session_id)
        {
            return Ok(false);
        }
        let encoded = encode_wire_frame_bytes(header, scene_archive)?;
        self.send_raw_reliable_to_peer(session_id, NvWireKind::SceneKeyframe, encoded)
    }

    /// Sends a targeted [`NvWireKind::DispatchOutcome`] reply strictly to `session_id` (never
    /// broadcast to other peers) carrying the app's [`nativeview_abi::DispatchResult`] for
    /// `event_sequence`.
    pub fn send_dispatch_outcome_to_peer(
        &self,
        session_id: u32,
        sequence: u32,
        event_sequence: u32,
        outcome: nativeview_wire_core::DispatchResult,
    ) -> Result<bool, NvWireTransportError> {
        let wire =
            nativeview_wire_core::encode_dispatch_outcome_frame(sequence, event_sequence, outcome)?;
        self.send_raw_reliable_to_peer(
            session_id,
            NvWireKind::DispatchOutcome,
            Bytes::copy_from_slice(&wire),
        )
    }

    /// Sends one pre-encoded unreliable datagram directly to `session_id` (direct
    /// `conn.send_datagram` on QUIC/WebTransport, 1-slot coalesced `LatestBytesSlot` on WSS/WS).
    pub fn send_raw_datagram_to_peer(&self, session_id: u32, encoded: Bytes) -> bool {
        let len = encoded.len() as u64;
        let sink = {
            let table = self.state.peers.lock().unwrap_or_else(|e| e.into_inner());
            table.active.get(&session_id).map(|p| p.datagram_sink.clone())
        };
        let Some(sink) = sink else {
            return false;
        };
        if sink.send_datagram(encoded) {
            self.state
                .coalesced_presence
                .fetch_add(1, Ordering::Relaxed);
        }
        self.state.datagrams_sent.fetch_add(1, Ordering::Relaxed);
        self.state.wire_bytes_tx.fetch_add(len, Ordering::Relaxed);
        true
    }

    /// Sends an unreliable RFC 9221 datagram to a single peer (1-slot coalesced on WSS/WS)
    /// without cloning `frame`.
    pub fn send_datagram_to_peer(
        &self,
        session_id: u32,
        frame: &NvWireFrame,
    ) -> Result<bool, NvWireTransportError> {
        let mut header = frame.header()?;
        header.flags |= NV_WIRE_FLAG_DATAGRAM;
        let encoded = encode_wire_frame_bytes(header, &frame.payload)?;
        Ok(self.send_raw_datagram_to_peer(session_id, encoded))
    }

    /// Broadcasts one pre-encoded unreliable datagram (`Bytes`) to all connected peers.
    pub fn broadcast_raw_datagram(&self, encoded: Bytes) -> usize {
        const INLINE_SINKS: usize = 8;
        let len = encoded.len();
        let mut inline: [Option<PeerDatagramSink>; INLINE_SINKS] = [const { None }; INLINE_SINKS];
        let mut inline_len = 0usize;
        let mut overflow: Vec<PeerDatagramSink> = Vec::new();
        {
            let table = self.state.peers.lock().unwrap_or_else(|e| e.into_inner());
            if table.active.len() <= INLINE_SINKS {
                for p in table.active.values() {
                    inline[inline_len] = Some(p.datagram_sink.clone());
                    inline_len += 1;
                }
            } else {
                overflow = table
                    .active
                    .values()
                    .map(|p| p.datagram_sink.clone())
                    .collect();
            }
        }
        let mut delivered = 0usize;
        let mut coalesced = 0u64;
        if overflow.is_empty() {
            for sink in inline[..inline_len].iter_mut().filter_map(Option::take) {
                if sink.send_datagram(encoded.clone()) {
                    coalesced += 1;
                }
                delivered += 1;
            }
        } else {
            for sink in overflow {
                if sink.send_datagram(encoded.clone()) {
                    coalesced += 1;
                }
                delivered += 1;
            }
        }
        if delivered > 0 {
            self.state
                .datagrams_sent
                .fetch_add(delivered as u64, Ordering::Relaxed);
            self.state
                .wire_bytes_tx
                .fetch_add((len * delivered) as u64, Ordering::Relaxed);
        }
        if coalesced > 0 {
            self.state
                .coalesced_presence
                .fetch_add(coalesced, Ordering::Relaxed);
        }
        delivered
    }
}
