//! Shared per-server state for [`crate::NvWireServer`]: peer table with bounded reliable queues,
//! direct QUIC/WebTransport datagrams + 1-slot coalesced WSS presence mailboxes, slow-peer
//! eviction tracking, cached keyframe, handshake verification, and lifecycle + inbound routing.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use bytes::Bytes;
use crossbeam_channel::Sender;
use tokio::sync::{mpsc, Notify};

use nativeview_wire_core::{
    NvWireChannel, NvWireFrame, NvWireHello, NvWireHelloAck, NvWireKind, NvWireRejectReason,
    NvWireTransportKind, NV_WIRE_CAP_DATAGRAMS, NV_WIRE_CAP_DEDICATED_RPC_STREAM,
    NV_WIRE_CAP_PUSH, NV_WIRE_CAP_RPC, NV_WIRE_CAP_SCENE_ARCHIVE, NV_WIRE_FLAG_XXH64,
};

use crate::auth::verify_bearer_token;
use crate::framing::encode_wire_frame_parts;
use super::policy::{LatestBytesSlot, WsUpgradePolicy};
use crate::{
    NvWireInboundMessage, NvWirePeerEvent, NvWireServerEvent, TokenVerifier,
    KEYFRAME_REQ_RECONNECT_INIT,
};

/// Default bounded per-peer reliable outbound channel capacity (`256` frames).
pub const DEFAULT_PEER_OUTBOUND_CAP: usize = 256;
/// Default deadline before evicting a peer whose outbound lane stays stalled (`10s`).
pub const DEFAULT_SLOW_PEER_TIMEOUT: Duration = Duration::from_secs(10);
/// Bounded per-peer outbound `Rpc | Push` queue (`try_send` reports `Backpressure` when full).
pub const PEER_RPC_OUTBOUND_CAP: usize = 512;
/// Bounded server-wide lossless `NvWirePeerEvent` (`Rpc | Push`) lane.
pub const PEER_EVENTS_CAP: usize = 4096;
/// Bounded server-wide `NvWireServerEvent` (lifecycle + UI/Sync/Presence) lane.
pub const SERVER_EVENTS_CAP: usize = 4096;

/// Capabilities advertised in every server `HelloAck`.
pub(crate) const SERVER_CAPABILITIES: u32 = NV_WIRE_CAP_SCENE_ARCHIVE
    | NV_WIRE_CAP_DATAGRAMS
    | NV_WIRE_CAP_RPC
    | NV_WIRE_CAP_PUSH
    | NV_WIRE_CAP_DEDICATED_RPC_STREAM;

/// Per-peer datagram delivery sink: direct RFC 9221 datagram send on QUIC/WebTransport, or a
/// 1-slot overwrite-latest coalescing mailbox on WSS/WS fallback peers.
#[derive(Clone)]
pub(crate) enum PeerDatagramSink {
    Quic(quinn::Connection),
    WebTransport(Arc<web_transport_quinn::Session>, quinn::Connection),
    WsMailbox(Arc<LatestBytesSlot>, SocketAddr),
}

impl PeerDatagramSink {
    /// Delivers one pre-encoded presence datagram. Returns `true` when an unread WSS mailbox slot
    /// was overwritten (coalesced).
    pub(crate) fn send_datagram(&self, bytes: Bytes) -> bool {
        match self {
            Self::Quic(conn) => {
                let _ = conn.send_datagram(bytes);
                false
            }
            Self::WebTransport(session, _) => {
                let _ = session.send_datagram(bytes);
                false
            }
            Self::WsMailbox(slot, _) => slot.set(bytes),
        }
    }

    pub(crate) fn ws_mailbox(&self) -> Option<Arc<LatestBytesSlot>> {
        match self {
            Self::WsMailbox(slot, _) => Some(Arc::clone(slot)),
            Self::Quic(_) | Self::WebTransport(_, _) => None,
        }
    }

    /// Current remote peer address (reflects live RFC 9000 NAT-rebinding migration for QUIC/WT).
    pub(crate) fn remote_addr(&self) -> SocketAddr {
        match self {
            Self::Quic(conn) | Self::WebTransport(_, conn) => conn.remote_address(),
            Self::WsMailbox(_, addr) => *addr,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PeerSendStatus {
    Sent,
    DroppedNeedsKeyframe { emit_kf_request: bool },
    DroppedNeedsDigest,
    DroppedBackpressure,
    EvictedSlowPeer { newly_evicted: bool },
    PeerGone,
}

#[derive(Default)]
pub(crate) struct PeerTable {
    pub(crate) active: HashMap<u32, PeerEntry>,
    pub(crate) reserved: HashSet<u32>,
}

pub(crate) struct PeerEntry {
    pub(crate) transport: NvWireTransportKind,
    /// Bounded reliable outbound lane (default cap `256`).
    pub(crate) reliable_tx: mpsc::Sender<Bytes>,
    /// Bounded lossless `Rpc | Push` lane (dedicated stream 1 or biased-first on stream 0).
    pub(crate) rpc_tx: mpsc::Sender<Bytes>,
    /// Direct QUIC/WT datagram handle or 1-slot coalesced WSS presence mailbox.
    pub(crate) datagram_sink: PeerDatagramSink,
    /// Wakes the peer task immediately on slow-peer eviction or explicit disconnect.
    pub(crate) evict_notify: Arc<Notify>,
    /// Ensures `slow_peers_evicted` is incremented at most once across producer & writer tasks.
    pub(crate) evicted: Arc<AtomicBool>,
    /// First instant `reliable_tx` returned `Full` since the last successful send.
    pub(crate) stalled_since: Option<Instant>,
    /// Set when an intermediate `CommandDelta` (or `SceneKeyframe`) was shed under backpressure.
    pub(crate) needs_keyframe: bool,
    /// Set when an intermediate `StateSync` (`CrdtDelta`) frame was shed under backpressure.
    pub(crate) needs_digest: bool,
    /// Set when `activate_peer` already initiated join scene state (cached keyframe push or
    /// synthetic join `KeyframeRequest`), so the single automatic `KEYFRAME_REQ_RECONNECT_INIT`
    /// from `ReconnectingWireClient` is deduplicated even if the producer answered before it
    /// arrived over the network.
    pub(crate) join_kf_initiated: bool,
    pub(crate) pending_kf_request: bool,
}

impl PeerEntry {
    #[inline]
    pub(crate) fn mark_evicted(&self) -> bool {
        self.evict_notify.notify_one();
        !self.evicted.swap(true, Ordering::AcqRel)
    }

    /// Non-blocking bounded send onto `reliable_tx` with frame-aware backpressure recovery and
    /// `slow_peer_timeout` eviction.
    pub(crate) fn try_enqueue_reliable(
        &mut self,
        kind: NvWireKind,
        encoded: Bytes,
        slow_peer_timeout: Duration,
        now: Instant,
    ) -> PeerSendStatus {
        if kind == NvWireKind::CommandDelta && self.needs_keyframe {
            if self.reliable_tx.capacity() == 0 {
                let since = *self.stalled_since.get_or_insert(now);
                if now.duration_since(since) >= slow_peer_timeout {
                    return PeerSendStatus::EvictedSlowPeer {
                        newly_evicted: self.mark_evicted(),
                    };
                }
            }
            let emit_kf_request = !self.pending_kf_request;
            if emit_kf_request {
                self.pending_kf_request = true;
            }
            return PeerSendStatus::DroppedNeedsKeyframe { emit_kf_request };
        }

        match self.reliable_tx.try_send(encoded) {
            Ok(()) => {
                self.stalled_since = None;
                if kind == NvWireKind::SceneKeyframe {
                    self.needs_keyframe = false;
                    self.pending_kf_request = false;
                }
                PeerSendStatus::Sent
            }
            Err(mpsc::error::TrySendError::Closed(_)) => PeerSendStatus::PeerGone,
            Err(mpsc::error::TrySendError::Full(_)) => {
                let since = *self.stalled_since.get_or_insert(now);
                if now.duration_since(since) >= slow_peer_timeout {
                    return PeerSendStatus::EvictedSlowPeer {
                        newly_evicted: self.mark_evicted(),
                    };
                }
                match kind {
                    NvWireKind::CommandDelta => {
                        self.needs_keyframe = true;
                        let emit_kf_request = !self.pending_kf_request;
                        if emit_kf_request {
                            self.pending_kf_request = true;
                        }
                        PeerSendStatus::DroppedNeedsKeyframe { emit_kf_request }
                    }
                    // Never immediately re-trigger a `KeyframeRequest` in response to a dropped
                    // `SceneKeyframe` itself (prevents 100% CPU resync spin loops while full).
                    NvWireKind::SceneKeyframe => {
                        self.needs_keyframe = true;
                        PeerSendStatus::DroppedNeedsKeyframe {
                            emit_kf_request: false,
                        }
                    }
                    NvWireKind::CrdtDelta => {
                        self.needs_digest = true;
                        PeerSendStatus::DroppedNeedsDigest
                    }
                    _ => PeerSendStatus::DroppedBackpressure,
                }
            }
        }
    }
}

/// Channels handed to a freshly activated peer task.
pub(crate) struct RegisteredPeer {
    pub(crate) session_id: u32,
    pub(crate) reliable_rx: mpsc::Receiver<Bytes>,
    pub(crate) rpc_rx: mpsc::Receiver<Bytes>,
    pub(crate) reply_tx: mpsc::Sender<Bytes>,
    pub(crate) latest_presence: Option<Arc<LatestBytesSlot>>,
    pub(crate) evict_notify: Arc<Notify>,
    pub(crate) evicted: Arc<AtomicBool>,
    pub(crate) emit_join_kf_req: bool,
}

pub(crate) struct SharedServerState {
    pub(crate) bearer_token: String,
    pub(crate) token_verifier: Option<TokenVerifier>,
    pub(crate) auth_cookie_name: Option<String>,
    pub(crate) ws_upgrade_policy: Option<Arc<dyn WsUpgradePolicy>>,
    pub(crate) schema_version: u16,
    pub(crate) max_frame_bytes: usize,
    pub(crate) peer_outbound_cap: usize,
    pub(crate) slow_peer_timeout: Duration,
    pub(crate) next_session_id: AtomicU32,
    pub(crate) had_scene_frame: AtomicBool,
    // Lock ordering invariant: ALWAYS acquire `latest_keyframe` BEFORE `peers`.
    pub(crate) latest_keyframe: Mutex<Option<Bytes>>,
    pub(crate) peers: Mutex<PeerTable>,
    pub(crate) inbound_tx: Sender<NvWireInboundMessage>,
    pub(crate) inbound_notify: Arc<Notify>,
    /// Lossless lifecycle + `Rpc | Push` event lane (`take_peer_events`).
    pub(crate) peer_events: OnceLock<mpsc::Sender<NvWirePeerEvent>>,
    /// Unified lifecycle + non-RPC frame event lane (`take_server_events`).
    pub(crate) server_events: OnceLock<mpsc::Sender<NvWireServerEvent>>,
    pub(crate) frames_sent: AtomicU64,
    pub(crate) datagrams_sent: AtomicU64,
    pub(crate) frames_received: AtomicU64,
    pub(crate) wire_bytes_tx: AtomicU64,
    pub(crate) wire_bytes_rx: AtomicU64,
    pub(crate) rejected_handshakes: AtomicU64,
    pub(crate) dropped_outbound: AtomicU64,
    pub(crate) coalesced_presence: AtomicU64,
    pub(crate) slow_peers_evicted: AtomicU64,
    pub(crate) shutdown: AtomicBool,
    pub(crate) shutdown_notify: Arc<Notify>,
}

impl SharedServerState {
    #[inline]
    pub(crate) fn has_token_auth(&self) -> bool {
        self.token_verifier.is_some() || !self.bearer_token.trim().is_empty()
    }

    pub(crate) fn verify_token(&self, token: &str) -> bool {
        if let Some(verify) = &self.token_verifier {
            verify(token)
        } else if !self.bearer_token.trim().is_empty() {
            verify_bearer_token(&self.bearer_token, token)
        } else {
            false
        }
    }

    pub(crate) fn verify_hello(
        &self,
        hello: &NvWireHello,
        ws_upgrade_authenticated: bool,
        upgrade_credential: Option<&str>,
    ) -> Result<String, (NvWireRejectReason, &'static str)> {
        let effective_token = if let Some(cred) = upgrade_credential {
            if !hello.bearer_token.is_empty() && !verify_bearer_token(cred, &hello.bearer_token) {
                self.rejected_handshakes.fetch_add(1, Ordering::Relaxed);
                return Err((NvWireRejectReason::Unauthorized, "bearer token mismatch"));
            }
            cred.to_owned()
        } else {
            let authorized = if self.has_token_auth() {
                self.verify_token(&hello.bearer_token)
            } else {
                ws_upgrade_authenticated
            };
            if !authorized {
                self.rejected_handshakes.fetch_add(1, Ordering::Relaxed);
                return Err((NvWireRejectReason::Unauthorized, "invalid bearer token"));
            }
            hello.bearer_token.clone()
        };
        if hello.schema_version != self.schema_version {
            self.rejected_handshakes.fetch_add(1, Ordering::Relaxed);
            return Err((
                NvWireRejectReason::SchemaVersionMismatch,
                "wire schema version mismatch",
            ));
        }
        Ok(effective_token)
    }

    pub(crate) fn make_hello_ack(&self, session_id: u32, transport: NvWireTransportKind) -> Bytes {
        let mut caps = SERVER_CAPABILITIES;
        if !matches!(
            transport,
            NvWireTransportKind::Quic | NvWireTransportKind::WebTransport
        ) {
            caps &= !NV_WIRE_CAP_DEDICATED_RPC_STREAM;
        }
        let ack = NvWireHelloAck {
            session_id,
            schema_version: self.schema_version,
            server_capabilities: caps,
        };
        let ack_bytes = ack.encode();
        encode_wire_frame_parts(
            NvWireChannel::Control,
            NvWireKind::HelloAck,
            NV_WIRE_FLAG_XXH64,
            1,
            &ack_bytes,
        )
        .unwrap_or_default()
    }

    pub(crate) fn make_reject(reason: NvWireRejectReason, detail: &str) -> Bytes {
        let bytes = NvWireFrame::new(NvWireKind::Reject, 1, reason.encode(detail))
            .encode()
            .unwrap_or_default();
        Bytes::from(bytes)
    }

    /// Reserves a unique, non-zero `session_id` before sending `HelloAck` and emitting
    /// `PeerConnected`, skipping `0` and any active or reserved ID across `u32` wraparound.
    pub(crate) fn reserve_session_id(&self) -> u32 {
        let mut table = self.peers.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let sid = self.next_session_id.fetch_add(1, Ordering::Relaxed);
            if sid == 0 {
                continue;
            }
            if !table.active.contains_key(&sid) && table.reserved.insert(sid) {
                return sid;
            }
        }
    }

    pub(crate) fn release_reserved_session(&self, session_id: u32) {
        self.peers.lock().unwrap_or_else(|e| e.into_inner()).reserved.remove(&session_id);
    }

    /// Inserts a previously reserved peer into the active broadcast/routing table AFTER
    /// `PeerConnected` has been emitted, guaranteeing no `Frame` ever precedes `PeerConnected`.
    pub(crate) fn activate_peer(
        &self,
        session_id: u32,
        transport: NvWireTransportKind,
        datagram_sink: PeerDatagramSink,
    ) -> RegisteredPeer {
        let (reliable_tx, reliable_rx) = mpsc::channel(self.peer_outbound_cap.max(1));
        let (rpc_tx, rpc_rx) = mpsc::channel(PEER_RPC_OUTBOUND_CAP);
        let reply_tx = reliable_tx.clone();
        let latest_presence = datagram_sink.ws_mailbox();
        let evict_notify = Arc::new(Notify::new());
        let evicted = Arc::new(AtomicBool::new(false));
        let mut emit_join_kf_req = false;
        {
            let kf_guard = self
                .latest_keyframe
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut table = self.peers.lock().unwrap_or_else(|e| e.into_inner());
            table.reserved.remove(&session_id);
            let (join_kf_initiated, pending_kf_request) = if let Some(cached) = kf_guard.as_ref() {
                if reliable_tx.try_send(cached.clone()).is_ok() {
                    self.frames_sent.fetch_add(1, Ordering::Relaxed);
                    self.wire_bytes_tx
                        .fetch_add(cached.len() as u64, Ordering::Relaxed);
                    (true, false)
                } else {
                    (false, false)
                }
            } else if self.had_scene_frame.load(Ordering::Acquire) {
                emit_join_kf_req = true;
                (true, true)
            } else {
                (false, false)
            };
            table.active.insert(
                session_id,
                PeerEntry {
                    transport,
                    reliable_tx,
                    rpc_tx,
                    datagram_sink,
                    evict_notify: Arc::clone(&evict_notify),
                    evicted: Arc::clone(&evicted),
                    stalled_since: None,
                    needs_keyframe: false,
                    needs_digest: false,
                    join_kf_initiated,
                    pending_kf_request,
                },
            );
        }
        RegisteredPeer {
            session_id,
            reliable_rx,
            rpc_rx,
            reply_tx,
            latest_presence,
            evict_notify,
            evicted,
            emit_join_kf_req,
        }
    }

    pub(crate) fn evict_stalled_peers_if_expired(&self) -> u64 {
        let now = Instant::now();
        let mut newly = 0u64;
        {
            let table = self.peers.lock().unwrap_or_else(|e| e.into_inner());
            for peer in table.active.values() {
                if let Some(since) = peer.stalled_since
                    && peer.reliable_tx.capacity() == 0
                    && now.duration_since(since) >= self.slow_peer_timeout
                    && peer.mark_evicted()
                {
                    newly += 1;
                }
            }
        }
        if newly > 0 {
            self.slow_peers_evicted.fetch_add(newly, Ordering::Relaxed);
        }
        newly
    }

    pub(crate) fn unregister_peer(&self, session_id: u32) {
        let mut table = self.peers.lock().unwrap_or_else(|e| e.into_inner());
        table.active.remove(&session_id);
        table.reserved.remove(&session_id);
    }

    /// Current remote peer address (reflects live QUIC NAT-rebinding migration).
    pub(crate) fn peer_remote_addr(&self, session_id: u32) -> Option<SocketAddr> {
        let sink = self.peers.lock().unwrap_or_else(|e| e.into_inner()).active.get(&session_id)?.datagram_sink.clone();
        Some(sink.remote_addr())
    }

    /// Clones the bounded `Rpc | Push` sender for `session_id` (never held across `.await`).
    pub(crate) fn peer_rpc_sender(&self, session_id: u32) -> Option<mpsc::Sender<Bytes>> {
        self.peers.lock().unwrap_or_else(|e| e.into_inner()).active.get(&session_id).map(|p| p.rpc_tx.clone())
    }

    /// Emits `PeerConnected` on both `peer_events` and `server_events` (whichever are installed).
    pub(crate) async fn emit_peer_connected(
        &self,
        session_id: u32,
        transport: NvWireTransportKind,
        bearer_token: String,
        client_capabilities: u32,
        upgrade_context: Option<Arc<dyn Any + Send + Sync>>,
    ) {
        if let Some(tx) = self.peer_events.get() {
            let _ = tx
                .send(NvWirePeerEvent::PeerConnected {
                    session_id,
                    transport,
                    bearer_token: bearer_token.clone(),
                    client_capabilities,
                })
                .await;
        }
        if let Some(tx) = self.server_events.get() {
            let _ = tx
                .send(NvWireServerEvent::PeerConnected {
                    session_id,
                    transport,
                    bearer_token,
                    client_capabilities,
                    upgrade_context,
                })
                .await;
        }
    }

    /// Emits `PeerDisconnected` on both `peer_events` and `server_events` (whichever are installed).
    pub(crate) async fn emit_peer_disconnected(&self, session_id: u32) {
        if let Some(tx) = self.peer_events.get() {
            let _ = tx
                .send(NvWirePeerEvent::PeerDisconnected { session_id })
                .await;
        }
        if let Some(tx) = self.server_events.get() {
            let _ = tx
                .send(NvWireServerEvent::PeerDisconnected { session_id })
                .await;
        }
    }

    /// Emits a non-RPC inbound frame from a synchronous caller (e.g. synthetic `KeyframeRequest`).
    pub(crate) fn forward_inbound_sync(
        &self,
        session_id: u32,
        transport: NvWireTransportKind,
        frame: NvWireFrame,
    ) {
        if let Some(tx) = self.server_events.get() {
            let _ = tx.try_send(NvWireServerEvent::Frame {
                session_id,
                transport,
                frame,
            });
            return;
        }
        let _ = self.inbound_tx.send(NvWireInboundMessage {
            session_id: nativeview_wire_core::WireSessionId(session_id),
            transport,
            frame,
        });
        self.inbound_notify.notify_waiters();
    }

    pub(crate) async fn forward_inbound_async(
        &self,
        session_id: u32,
        transport: NvWireTransportKind,
        frame: NvWireFrame,
    ) {
        if let Some(tx) = self.server_events.get() {
            let is_ephemeral_presence =
                frame.kind == NvWireKind::Presence && frame.header().is_ok_and(|h| h.is_datagram());
            let ev = NvWireServerEvent::Frame {
                session_id,
                transport,
                frame,
            };
            if is_ephemeral_presence {
                let _ = tx.try_send(ev);
            } else {
                let _ = tx.send(ev).await;
            }
            return;
        }
        let _ = self.inbound_tx.send(NvWireInboundMessage {
            session_id: nativeview_wire_core::WireSessionId(session_id),
            transport,
            frame,
        });
        self.inbound_notify.notify_waiters();
    }

    /// Routes one authenticated inbound frame: `Rpc | Push` channels go to the lossless peer-event
    /// lane, everything else to `server_events` (or legacy `inbound_tx`). Returns `false` on `Bye`.
    pub(crate) async fn route_inbound(
        &self,
        session_id: u32,
        transport: NvWireTransportKind,
        frame: NvWireFrame,
        reply_tx: &mpsc::Sender<Bytes>,
    ) -> bool {
        self.frames_received.fetch_add(1, Ordering::Relaxed);
        self.wire_bytes_rx
            .fetch_add((frame.payload.len() + 16) as u64, Ordering::Relaxed);

        if frame.channel.is_rpc_lane() {
            if let Some(tx) = self.peer_events.get() {
                let _ = tx
                    .send(NvWirePeerEvent::Frame { session_id, frame })
                    .await;
            }
            return true;
        }

        match frame.kind {
            NvWireKind::Ping => {
                if let Ok(pong) = encode_wire_frame_parts(
                    NvWireChannel::Control,
                    NvWireKind::Pong,
                    NV_WIRE_FLAG_XXH64,
                    frame.sequence,
                    &frame.payload,
                ) {
                    let _ = reply_tx.try_send(pong);
                }
                true
            }
            NvWireKind::Bye => false,
            NvWireKind::KeyframeRequest => {
                if self.serve_keyframe_request(session_id, &frame, reply_tx) {
                    self.forward_inbound_async(session_id, transport, frame)
                        .await;
                }
                true
            }
            _ => {
                self.forward_inbound_async(session_id, transport, frame)
                    .await;
                true
            }
        }
    }

    /// Serves a `KeyframeRequest` from the cache when possible. Returns `true` when the request
    /// must be forwarded to the producer.
    fn serve_keyframe_request(
        &self,
        session_id: u32,
        frame: &NvWireFrame,
        reply_tx: &mpsc::Sender<Bytes>,
    ) -> bool {
        let is_reconnect_init = frame.payload.as_slice() == [KEYFRAME_REQ_RECONNECT_INIT];
        // Lock ordering: `latest_keyframe` -> `peers`.
        let kf_guard = self
            .latest_keyframe
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut table = self.peers.lock().unwrap_or_else(|e| e.into_inner());
        let peers = &mut table.active;
        if is_reconnect_init
            && peers.get_mut(&session_id).is_some_and(|p| {
                let initiated = std::mem::replace(&mut p.join_kf_initiated, false);
                initiated && !p.needs_keyframe
            })
        {
            return false;
        }
        let Some(cached) = kf_guard.as_ref() else {
            return match peers.get_mut(&session_id) {
                Some(p) if is_reconnect_init && p.pending_kf_request => false,
                Some(p) => {
                    p.pending_kf_request = true;
                    true
                }
                None => true,
            };
        };
        if reply_tx.try_send(cached.clone()).is_ok() {
            if let Some(p) = peers.get_mut(&session_id) {
                p.pending_kf_request = false;
                p.needs_keyframe = false;
            }
            self.frames_sent.fetch_add(1, Ordering::Relaxed);
            self.wire_bytes_tx
                .fetch_add(cached.len() as u64, Ordering::Relaxed);
        } else {
            self.dropped_outbound.fetch_add(1, Ordering::Relaxed);
        }
        false
    }
}
