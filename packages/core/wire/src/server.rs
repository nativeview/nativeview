//! Unified dual-ALPN QUIC (`nve-wire-2`) + HTTP/3 WebTransport (`h3`) + TLS WebSocket (`wss://`)
//! server running on ONE UDP socket + ONE TCP fallback socket with RFC 9221 datagrams.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use bytes::Bytes;
use crossbeam_channel::{unbounded, Receiver};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;

use nve_wire_core::{
    NveWireChannel, NveWireFrame, NveWireKind, NveWireTransportKind, DEFAULT_WIRE_SCHEMA_VERSION,
    MAX_WIRE_FRAME_BYTES, NVE_WIRE_FLAG_DATAGRAM,
};

use crate::server_peers::{handle_quic_or_wt_connection, handle_tcp_ws_connection};
use crate::server_state::{
    CachedKeyframe, OutboundCommand, SharedServerState, PEER_EVENTS_CAP,
};
use crate::tls::{build_dual_alpn_quic_server_config, build_wss_server_config, NveDevCertificate};
use crate::{
    NveWireInboundMessage, NveWirePeerEvent, NveWireServerConfig, NveWireServerMetrics,
    NveWireTransportError,
};

/// Smallest accepted `NveWireServerConfig::max_frame_bytes` (fits every handshake frame).
pub const MIN_WIRE_FRAME_BYTES: usize = 1024;

/// Cloneable handle for sending lossless `Rpc | Push` frames to individual peers from any task
/// (each peer owns a bounded `PEER_RPC_OUTBOUND_CAP` queue; no mutex is held across `.await`).
#[derive(Clone)]
pub struct NveWireRpcHandle {
    state: Arc<SharedServerState>,
    runtime: tokio::runtime::Handle,
}

impl NveWireRpcHandle {
    /// Non-blocking send: `Backpressure` when the peer's bounded RPC queue is full, `Io` when the
    /// peer is gone.
    pub fn try_send_to_peer(&self, session_id: u32, frame: Bytes) -> Result<(), NveWireTransportError> {
        let tx = self.peer_sender(session_id)?;
        let len = frame.len() as u64;
        tx.try_send(frame).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => {
                NveWireTransportError::Backpressure("peer RPC outbound queue full".to_owned())
            }
            mpsc::error::TrySendError::Closed(_) => peer_gone(),
        })?;
        self.record_sent(len);
        Ok(())
    }

    /// Lossless send awaiting queue capacity (replies must never be dropped).
    pub async fn send_to_peer(&self, session_id: u32, frame: Bytes) -> Result<(), NveWireTransportError> {
        let tx = self.peer_sender(session_id)?;
        let len = frame.len() as u64;
        tx.send(frame).await.map_err(|_| peer_gone())?;
        self.record_sent(len);
        Ok(())
    }

    /// Tokio runtime driving the wire server's peer tasks.
    pub fn runtime(&self) -> &tokio::runtime::Handle {
        &self.runtime
    }

    /// Configured clamped per-frame payload limit (`1024..=MAX_WIRE_FRAME_BYTES`) enforced by
    /// this wire server.
    #[inline]
    pub fn max_frame_bytes(&self) -> usize {
        self.state.max_frame_bytes
    }

    fn peer_sender(&self, session_id: u32) -> Result<mpsc::Sender<Bytes>, NveWireTransportError> {
        self.state.peer_rpc_sender(session_id).ok_or_else(peer_gone)
    }

    fn record_sent(&self, len: u64) {
        self.state.frames_sent.fetch_add(1, Ordering::Relaxed);
        self.state.wire_bytes_tx.fetch_add(len, Ordering::Relaxed);
    }
}

fn peer_gone() -> NveWireTransportError {
    NveWireTransportError::Io("wire peer disconnected".to_owned())
}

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
        if config.token_verifier.is_none() && config.bearer_token.trim().is_empty() {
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
            schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
            max_frame_bytes: config
                .max_frame_bytes
                .clamp(MIN_WIRE_FRAME_BYTES, MAX_WIRE_FRAME_BYTES),
            next_session_id: AtomicU32::new(1),
            next_kf_seq: AtomicU64::new(1),
            had_scene_frame: AtomicBool::new(false),
            latest_keyframe: Mutex::new(None),
            peers: Mutex::new(HashMap::new()),
            inbound_tx,
            inbound_notify: Arc::new(tokio::sync::Notify::new()),
            peer_events: OnceLock::new(),
            frames_sent: AtomicU64::new(0),
            datagrams_sent: AtomicU64::new(0),
            frames_received: AtomicU64::new(0),
            wire_bytes_tx: AtomicU64::new(0),
            wire_bytes_rx: AtomicU64::new(0),
            rejected_handshakes: AtomicU64::new(0),
            shutdown: AtomicBool::new(false),
            shutdown_notify: Arc::new(tokio::sync::Notify::new()),
        });

        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

        let ep_clone = quic_endpoint.clone();
        let state_quic = state.clone();
        let mut shutdown_quic = shutdown_rx.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown_quic.changed() => break,
                    incoming = ep_clone.accept() => {
                        let Some(incoming) = incoming else { break };
                        let st = state_quic.clone();
                        tokio::spawn(async move {
                            if let Ok(conn) = incoming.await {
                                handle_quic_or_wt_connection(conn, st).await;
                            }
                        });
                    }
                }
            }
        });

        let state_wss = state.clone();
        let mut shutdown_wss = shutdown_rx;
        let allow_plain_loopback_ws = config.allow_plain_loopback_ws;
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown_wss.changed() => break,
                    accepted = tcp_listener.accept() => {
                        let Ok((stream, peer_addr)) = accepted else { break };
                        let st = state_wss.clone();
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

    /// Effective per-frame payload limit (`max_frame_bytes` clamped to `1 KiB..=64 MiB`).
    pub fn max_frame_bytes(&self) -> usize {
        self.state.max_frame_bytes
    }

    /// Installs (once) and returns the lossless peer lifecycle + `Rpc | Push` event lane.
    ///
    /// Events are emitted only after this call, so attach consumers before peers connect. Peer
    /// readers await lane capacity (`PEER_EVENTS_CAP`), never dropping RPC frames.
    pub fn take_peer_events(&self) -> Option<mpsc::Receiver<NveWirePeerEvent>> {
        let (tx, rx) = mpsc::channel(PEER_EVENTS_CAP);
        self.state.peer_events.set(tx).ok().map(|()| rx)
    }

    /// Cloneable per-peer `Rpc | Push` sender.
    pub fn rpc_handle(&self) -> NveWireRpcHandle {
        NveWireRpcHandle {
            state: self.state.clone(),
            runtime: self.runtime_handle.clone(),
        }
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

    pub fn peer_count(&self) -> usize {
        self.state
            .peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    pub fn has_quic_peers(&self) -> bool {
        self.state
            .peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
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
        }
    }

    /// Broadcasts one `NveWireFrame` to all connected peers (QUIC, WebTransport, and WSS/WS).
    ///
    /// Locks `latest_keyframe` before `peers` consistently with `register_peer`. Genuine
    /// [`NveWireKind::SceneKeyframe`] frames refresh `latest_keyframe`; [`NveWireKind::CommandDelta`]
    /// frames invalidate `latest_keyframe` (`None`) so late-joining or reconnecting peers never
    /// roll back to a stale Frame-1 snapshot.
    pub fn broadcast_frame(&self, frame: &NveWireFrame) -> Result<usize, NveWireTransportError> {
        let encoded = Bytes::from(frame.encode()?);
        let mut kf_guard = self
            .state
            .latest_keyframe
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut peers = self.state.peers.lock().unwrap_or_else(|e| e.into_inner());
        let is_keyframe = match frame.kind {
            NveWireKind::SceneKeyframe => {
                let seq = self.state.next_kf_seq.fetch_add(1, Ordering::Relaxed);
                *kf_guard = Some(CachedKeyframe {
                    seq,
                    bytes: encoded.clone(),
                });
                self.state.had_scene_frame.store(true, Ordering::Release);
                true
            }
            NveWireKind::CommandDelta | NveWireKind::NodePatchDelta => {
                *kf_guard = None;
                self.state.had_scene_frame.store(true, Ordering::Release);
                false
            }
            _ => false,
        };
        let mut delivered = 0usize;
        for peer in peers.values_mut() {
            if peer.tx.send(OutboundCommand::Stream(encoded.clone())).is_ok() {
                delivered += 1;
                if is_keyframe {
                    peer.join_sent_kf_seq = 0;
                    peer.pending_kf_request = false;
                } else if matches!(
                    frame.kind,
                    NveWireKind::CommandDelta | NveWireKind::NodePatchDelta
                ) {
                    peer.join_sent_kf_seq = 0;
                }
            }
        }
        drop(peers);
        drop(kf_guard);
        if delivered > 0 {
            self.state
                .frames_sent
                .fetch_add(delivered as u64, Ordering::Relaxed);
            self.state
                .wire_bytes_tx
                .fetch_add((encoded.len() * delivered) as u64, Ordering::Relaxed);
        }
        Ok(delivered)
    }

    /// Sends one `NveWireFrame` directly to a single connected peer identified by `session_id`
    /// without broadcasting to other peers or modifying `latest_keyframe`.
    pub fn send_frame_to_peer(
        &self,
        session_id: u32,
        frame: &NveWireFrame,
    ) -> Result<bool, NveWireTransportError> {
        let encoded = Bytes::from(frame.encode()?);
        let mut peers = self.state.peers.lock().unwrap_or_else(|e| e.into_inner());
        let Some(peer) = peers.get_mut(&session_id) else {
            return Ok(false);
        };
        if peer.tx.send(OutboundCommand::Stream(encoded.clone())).is_ok() {
            if frame.kind == NveWireKind::SceneKeyframe {
                peer.pending_kf_request = false;
            }
            drop(peers);
            self.state.frames_sent.fetch_add(1, Ordering::Relaxed);
            self.state
                .wire_bytes_tx
                .fetch_add(encoded.len() as u64, Ordering::Relaxed);
            Ok(true)
        } else {
            Ok(false)
        }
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

    /// Broadcasts an unreliable RFC 9221 datagram (falls back to stream on WSS/WS peers).
    pub fn broadcast_datagram(&self, frame: &NveWireFrame) -> Result<usize, NveWireTransportError> {
        let mut dgram_frame = frame.clone();
        dgram_frame.flags |= NVE_WIRE_FLAG_DATAGRAM;
        let encoded = Bytes::from(dgram_frame.encode()?);
        let peers = self.state.peers.lock().unwrap_or_else(|e| e.into_inner());
        let mut delivered = 0usize;
        for peer in peers.values() {
            let cmd = match peer.transport {
                NveWireTransportKind::Quic | NveWireTransportKind::WebTransport => {
                    OutboundCommand::Datagram(encoded.clone())
                }
                _ => OutboundCommand::Stream(encoded.clone()),
            };
            if peer.tx.send(cmd).is_ok() {
                delivered += 1;
            }
        }
        if delivered > 0 {
            self.state
                .datagrams_sent
                .fetch_add(delivered as u64, Ordering::Relaxed);
            self.state
                .wire_bytes_tx
                .fetch_add((encoded.len() * delivered) as u64, Ordering::Relaxed);
        }
        Ok(delivered)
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
