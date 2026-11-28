//! Unified dual-ALPN QUIC (`nve-wire-2`) + HTTP/3 WebTransport (`h3`) + TLS WebSocket (`wss://`)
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

use nve_wire_core::{
    NveWireChannel, NveWireFrame, NveWireKind, NveWireTransportKind, DEFAULT_WIRE_SCHEMA_VERSION,
    MAX_WIRE_FRAME_BYTES, NVE_WIRE_FLAG_DATAGRAM,
};

use crate::server_peers::{handle_quic_or_wt_connection, handle_tcp_ws_connection};
use crate::server_state::{
    CachedKeyframe, PeerSendStatus, PeerTable, SharedServerState, PEER_EVENTS_CAP,
    SERVER_EVENTS_CAP,
};
use crate::tls::{build_dual_alpn_quic_server_config, build_wss_server_config, NveDevCertificate};
use crate::{
    NveWireInboundMessage, NveWirePeerEvent, NveWireServerConfig, NveWireServerEvent,
    NveWireServerMetrics, NveWireTransportError,
};

/// Smallest accepted `NveWireServerConfig::max_frame_bytes` (fits every handshake frame).
pub const MIN_WIRE_FRAME_BYTES: usize = 1024;

pub use crate::server_rpc::NveWireRpcHandle;

/// Live dual-ALPN QUIC/WebTransport + TLS WebSocket (`wss://`) server.
pub struct NveWireServer {
    quic_addr: SocketAddr,
    wss_addr: SocketAddr,
    cert: NveDevCertificate,
    state: Arc<SharedServerState>,
    inbound_rx: Receiver<NveWireInboundMessage>,
    quic_endpoint: quinn::Endpoint,
    runtime_handle: tokio::runtime::Handle,
    runtime: Option<Arc<tokio::runtime::Runtime>>,
    _shutdown_tx: tokio::sync::watch::Sender<bool>,
}

impl NveWireServer {
    /// Starts a server using an internal multi-threaded Tokio runtime.
    pub fn bind_sync(config: NveWireServerConfig) -> Result<Self, NveWireTransportError> {
        let rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .map_err(|e| NveWireTransportError::Io(e.to_string()))?,
        );
        let mut server = rt.block_on(Self::bind_async(config))?;
        server.runtime = Some(rt);
        Ok(server)
    }

    /// Starts the dual-ALPN QUIC + WSS server on the current Tokio runtime.
    pub async fn bind_async(config: NveWireServerConfig) -> Result<Self, NveWireTransportError> {
        if config.token_verifier.is_none()
            && config.ws_upgrade_policy.is_none()
            && config.bearer_token.trim().is_empty()
        {
            return Err(NveWireTransportError::Auth(
                "server bearer_token must not be empty".to_owned(),
            ));
        }
        let cert = NveDevCertificate::generate(&config.cert_sans)?;
        let quic_server_cfg = build_dual_alpn_quic_server_config(&cert)?;
        let udp_socket = std::net::UdpSocket::bind(config.quic_bind_addr)
            .map_err(|e| NveWireTransportError::Io(format!("UDP bind failed: {e}")))?;
        let ep_cfg = web_transport_quinn::crypto::endpoint_config()
            .map_err(|e| NveWireTransportError::Tls(format!("QUIC endpoint config failed: {e}")))?;
        let quic_endpoint = quinn::Endpoint::new(
            ep_cfg,
            Some(quic_server_cfg),
            udp_socket,
            Arc::new(quinn::TokioRuntime),
        )
        .map_err(|e| NveWireTransportError::Io(format!("QUIC endpoint failed: {e}")))?;
        let quic_addr = quic_endpoint
            .local_addr()
            .map_err(|e| NveWireTransportError::Io(e.to_string()))?;

        let tcp_listener = TcpListener::bind(config.wss_bind_addr)
            .await
            .map_err(|e| NveWireTransportError::Io(format!("TCP/WSS bind failed: {e}")))?;
        let wss_addr = tcp_listener
            .local_addr()
            .map_err(|e| NveWireTransportError::Io(e.to_string()))?;

        let tls_acceptor = TlsAcceptor::from(build_wss_server_config(&cert)?);
        let (inbound_tx, inbound_rx) = unbounded();
        let state = Arc::new(SharedServerState {
            bearer_token: config.bearer_token,
            token_verifier: config.token_verifier,
            ws_upgrade_policy: config.ws_upgrade_policy,
            schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
            max_frame_bytes: config
                .max_frame_bytes
                .clamp(MIN_WIRE_FRAME_BYTES, MAX_WIRE_FRAME_BYTES),
            peer_outbound_cap: config.peer_outbound_cap.max(1),
            slow_peer_timeout: config.slow_peer_timeout,
            next_session_id: AtomicU32::new(1),
            next_kf_seq: AtomicU64::new(1),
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
    /// coexist cleanly on the same `NveWireServer`.
    pub fn take_server_events(&self) -> Option<mpsc::Receiver<NveWireServerEvent>> {
        let (tx, rx) = mpsc::channel(SERVER_EVENTS_CAP);
        self.state.server_events.set(tx).ok().map(|()| rx)
    }

    /// Installs (once) and returns the lossless peer lifecycle + `Rpc | Push` event lane.
    pub fn take_peer_events(&self) -> Option<mpsc::Receiver<NveWirePeerEvent>> {
        let (tx, rx) = mpsc::channel(PEER_EVENTS_CAP);
        self.state.peer_events.set(tx).ok().map(|()| rx)
    }

    /// Cloneable per-peer `Rpc | Push` sender.
    pub fn rpc_handle(&self) -> NveWireRpcHandle {
        NveWireRpcHandle::new(Arc::clone(&self.state), self.runtime_handle.clone())
    }

    pub fn quic_addr(&self) -> SocketAddr {
        self.quic_addr
    }

    pub fn wss_addr(&self) -> SocketAddr {
        self.wss_addr
    }

    pub fn cert_sha256(&self) -> [u8; 32] {
        self.cert.sha256
    }

    pub fn cert_sha256_hex(&self) -> String {
        self.cert.sha256_hex()
    }

    pub fn cert_sha256_base64(&self) -> String {
        self.cert.sha256_base64()
    }

    pub fn dev_certificate(&self) -> &NveDevCertificate {
        &self.cert
    }

    pub fn peer_count(&self) -> usize {
        self.state
            .peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active
            .len()
    }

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
                    NveWireTransportKind::Quic | NveWireTransportKind::WebTransport
                )
            })
    }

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

    pub fn metrics(&self) -> NveWireServerMetrics {
        NveWireServerMetrics {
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

    pub fn take_peer_needs_digest(&self, session_id: u32) -> bool {
        let mut table = self.state.peers.lock().unwrap_or_else(|e| e.into_inner());
        let Some(peer) = table.active.get_mut(&session_id) else {
            return false;
        };
        let flag = peer.needs_digest;
        peer.needs_digest = false;
        flag
    }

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

    /// Broadcasts one `NveWireFrame` to all connected peers (QUIC, WebTransport, and WSS/WS).
    ///
    /// Bounded per-peer reliable channels never grow unboundedly: on `Full`, intermediate
    /// `CommandDelta`s set `needs_keyframe` and trigger a producer `KeyframeRequest`, `CrdtDelta`s
    /// set `needs_digest`, and peers stalled past `slow_peer_timeout` are evicted cleanly.
    pub fn broadcast_frame(&self, frame: &NveWireFrame) -> Result<usize, NveWireTransportError> {
        let encoded = Bytes::from(frame.encode()?);
        let now = Instant::now();
        let mut kf_requests: Vec<(u32, NveWireTransportKind)> = Vec::new();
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
            match frame.kind {
                NveWireKind::SceneKeyframe => {
                    let seq = self.state.next_kf_seq.fetch_add(1, Ordering::Relaxed);
                    *kf_guard = Some(CachedKeyframe {
                        seq,
                        bytes: encoded.clone(),
                    });
                    self.state.had_scene_frame.store(true, Ordering::Release);
                }
                NveWireKind::CommandDelta => {
                    *kf_guard = None;
                    self.state.had_scene_frame.store(true, Ordering::Release);
                }
                _ => {}
            }
            for (&sid, peer) in table.active.iter_mut() {
                match peer.try_enqueue_reliable(
                    frame.kind,
                    encoded.clone(),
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
                    PeerSendStatus::DroppedNeedsDigest | PeerSendStatus::DroppedBackpressure => {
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
        for (sid, transport) in kf_requests {
            self.state.forward_inbound_sync(
                sid,
                transport,
                NveWireFrame::new(NveWireKind::KeyframeRequest, 0, Vec::new()),
            );
        }
        if delivered > 0 {
            self.state
                .frames_sent
                .fetch_add(delivered as u64, Ordering::Relaxed);
            self.state
                .wire_bytes_tx
                .fetch_add((encoded.len() * delivered) as u64, Ordering::Relaxed);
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
        Ok(delivered)
    }

    /// Sends one pre-encoded reliable `NveWireFrame` (`Bytes`) directly to `session_id` without
    /// re-encoding or modifying `latest_keyframe`.
    pub fn send_raw_reliable_to_peer(
        &self,
        session_id: u32,
        kind: NveWireKind,
        encoded: Bytes,
    ) -> Result<bool, NveWireTransportError> {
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
                        NveWireFrame::new(NveWireKind::KeyframeRequest, 0, Vec::new()),
                    );
                }
                Err(NveWireTransportError::Backpressure(
                    "peer reliable outbound queue full (needs keyframe)".to_owned(),
                ))
            }
            PeerSendStatus::DroppedNeedsDigest => {
                self.state.dropped_outbound.fetch_add(1, Ordering::Relaxed);
                Err(NveWireTransportError::Backpressure(
                    "peer reliable outbound queue full (needs digest)".to_owned(),
                ))
            }
            PeerSendStatus::DroppedBackpressure => {
                self.state.dropped_outbound.fetch_add(1, Ordering::Relaxed);
                Err(NveWireTransportError::Backpressure(
                    "peer reliable outbound queue full".to_owned(),
                ))
            }
            PeerSendStatus::EvictedSlowPeer { newly_evicted } => {
                self.state.dropped_outbound.fetch_add(1, Ordering::Relaxed);
                if newly_evicted {
                    self.state.slow_peers_evicted.fetch_add(1, Ordering::Relaxed);
                }
                Err(NveWireTransportError::Backpressure(
                    "slow peer evicted past slow_peer_timeout".to_owned(),
                ))
            }
        }
    }

    /// Sends one `NveWireFrame` directly to a single connected peer identified by `session_id`
    /// without broadcasting to other peers or modifying `latest_keyframe`.
    pub fn send_frame_to_peer(
        &self,
        session_id: u32,
        frame: &NveWireFrame,
    ) -> Result<bool, NveWireTransportError> {
        let encoded = Bytes::from(frame.encode()?);
        self.send_raw_reliable_to_peer(session_id, frame.kind, encoded)
    }

    /// Sends a targeted [`NveWireKind::SceneKeyframe`] to a single peer (e.g. in response to a
    /// `KeyframeRequest`) without resetting other healthy peers.
    pub fn send_scene_keyframe_to_peer(
        &self,
        session_id: u32,
        sequence: u32,
        scene_archive: &[u8],
    ) -> Result<bool, NveWireTransportError> {
        let frame = NveWireFrame::new(NveWireKind::SceneKeyframe, sequence, scene_archive.to_vec())
            .with_channel(NveWireChannel::UiScene);
        self.send_frame_to_peer(session_id, &frame)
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

    /// Sends an unreliable RFC 9221 datagram to a single peer (1-slot coalesced on WSS/WS).
    pub fn send_datagram_to_peer(
        &self,
        session_id: u32,
        frame: &NveWireFrame,
    ) -> Result<bool, NveWireTransportError> {
        let mut dgram_frame = frame.clone();
        dgram_frame.flags |= NVE_WIRE_FLAG_DATAGRAM;
        let encoded = Bytes::from(dgram_frame.encode()?);
        Ok(self.send_raw_datagram_to_peer(session_id, encoded))
    }

    /// Broadcasts one pre-encoded unreliable datagram (`Bytes`) to all connected peers.
    pub fn broadcast_raw_datagram(&self, encoded: Bytes) -> usize {
        let len = encoded.len();
        let sinks: Vec<_> = {
            let table = self.state.peers.lock().unwrap_or_else(|e| e.into_inner());
            table.active.values().map(|p| p.datagram_sink.clone()).collect()
        };
        let mut delivered = 0usize;
        let mut coalesced = 0u64;
        for sink in sinks {
            if sink.send_datagram(encoded.clone()) {
                coalesced += 1;
            }
            delivered += 1;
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

    /// Broadcasts an unreliable RFC 9221 datagram (direct on QUIC/WT, 1-slot coalesced on WSS/WS).
    pub fn broadcast_datagram(&self, frame: &NveWireFrame) -> Result<usize, NveWireTransportError> {
        let mut dgram_frame = frame.clone();
        dgram_frame.flags |= NVE_WIRE_FLAG_DATAGRAM;
        let encoded = Bytes::from(dgram_frame.encode()?);
        Ok(self.broadcast_raw_datagram(encoded))
    }

    pub fn broadcast_scene_keyframe(
        &self,
        sequence: u32,
        nve2_keyframe: &[u8],
    ) -> Result<usize, NveWireTransportError> {
        let frame = NveWireFrame::new(NveWireKind::SceneKeyframe, sequence, nve2_keyframe.to_vec())
            .with_channel(NveWireChannel::UiScene);
        self.broadcast_frame(&frame)
    }

    pub fn broadcast_command_delta(
        &self,
        sequence: u32,
        command_bytes: &[u8],
    ) -> Result<usize, NveWireTransportError> {
        let frame = NveWireFrame::new(NveWireKind::CommandDelta, sequence, command_bytes.to_vec())
            .with_channel(NveWireChannel::UiScene);
        self.broadcast_frame(&frame)
    }

    pub fn try_recv_inbound(&self) -> Option<NveWireInboundMessage> {
        self.inbound_rx.try_recv().ok()
    }

    pub fn recv_inbound_timeout(&self, timeout: Duration) -> Option<NveWireInboundMessage> {
        self.inbound_rx.recv_timeout(timeout).ok()
    }

    pub async fn recv_inbound_async(&self, timeout: Duration) -> Option<NveWireInboundMessage> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.state.inbound_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if let Ok(msg) = self.inbound_rx.try_recv() {
                return Some(msg);
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return self.inbound_rx.try_recv().ok();
            }
        }
    }

    pub fn shutdown(&self) {
        self.state.shutdown.store(true, Ordering::Release);
        self.state.shutdown_notify.notify_waiters();
        let _ = self._shutdown_tx.send(true);
        self.quic_endpoint.close(0u32.into(), b"server shutdown");
    }
}

impl Drop for NveWireServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}
