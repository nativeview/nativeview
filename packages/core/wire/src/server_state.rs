//! Shared per-server state for [`crate::NveWireServer`]: peer table, cached keyframe, handshake
//! verification, inbound routing (lossy UI/control queue vs lossless `Rpc | Push` peer events),
//! and peer lifecycle notifications.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use bytes::Bytes;
use crossbeam_channel::Sender;
use tokio::sync::mpsc;

use nve_wire_core::{
    NveWireFrame, NveWireHello, NveWireHelloAck, NveWireKind,
    NveWireRejectReason, NveWireTransportKind, NVE_WIRE_CAP_DATAGRAMS,
    NVE_WIRE_CAP_DEDICATED_RPC_STREAM, NVE_WIRE_CAP_NODE_PATCHES, NVE_WIRE_CAP_PUSH,
    NVE_WIRE_CAP_RPC, NVE_WIRE_CAP_SCENE_ARCHIVE, NVE_WIRE_CAP_SLOT_CHUNKS,
};

use crate::auth::verify_bearer_token;
use crate::{
    NveWireInboundMessage, NveWirePeerEvent, TokenVerifier, KEYFRAME_REQ_RECONNECT_INIT,
};

/// Bounded per-peer outbound `Rpc | Push` queue (`try_send` reports `Backpressure` when full).
pub const PEER_RPC_OUTBOUND_CAP: usize = 512;
/// Bounded server-wide lossless `NveWirePeerEvent` lane (peer readers await capacity).
pub const PEER_EVENTS_CAP: usize = 4096;

/// Capabilities advertised in every server `HelloAck`.
pub(crate) const SERVER_CAPABILITIES: u32 = NVE_WIRE_CAP_SCENE_ARCHIVE
    | NVE_WIRE_CAP_NODE_PATCHES
    | NVE_WIRE_CAP_DATAGRAMS
    | NVE_WIRE_CAP_SLOT_CHUNKS
    | NVE_WIRE_CAP_RPC
    | NVE_WIRE_CAP_PUSH
    | NVE_WIRE_CAP_DEDICATED_RPC_STREAM;

#[derive(Clone)]
pub(crate) enum OutboundCommand {
    Stream(Bytes),
    Datagram(Bytes),
}

#[derive(Clone)]
pub(crate) struct CachedKeyframe {
    pub(crate) seq: u64,
    pub(crate) bytes: Bytes,
}

pub(crate) struct PeerEntry {
    pub(crate) transport: NveWireTransportKind,
    pub(crate) tx: mpsc::UnboundedSender<OutboundCommand>,
    /// Bounded lossless `Rpc | Push` lane (dedicated stream 1 or biased-first on stream 0).
    pub(crate) rpc_tx: mpsc::Sender<Bytes>,
    /// Keyframe sequence pushed specifically by `register_peer` on connect (NEVER set by
    /// `broadcast_frame`) so only duplicate reconnect-init requests are deduplicated.
    pub(crate) join_sent_kf_seq: u64,
    pub(crate) pending_kf_request: bool,
}

/// Channels handed to a freshly registered peer task.
pub(crate) struct RegisteredPeer {
    pub(crate) session_id: u32,
    pub(crate) out_rx: mpsc::UnboundedReceiver<OutboundCommand>,
    pub(crate) rpc_rx: mpsc::Receiver<Bytes>,
    pub(crate) reply_tx: mpsc::UnboundedSender<OutboundCommand>,
}

pub(crate) struct SharedServerState {
    pub(crate) bearer_token: String,
    pub(crate) token_verifier: Option<TokenVerifier>,
    pub(crate) schema_version: u16,
    pub(crate) max_frame_bytes: usize,
    pub(crate) next_session_id: AtomicU32,
    pub(crate) next_kf_seq: AtomicU64,
    pub(crate) had_scene_frame: AtomicBool,
    // Lock ordering invariant: ALWAYS acquire `latest_keyframe` BEFORE `peers`.
    pub(crate) latest_keyframe: Mutex<Option<CachedKeyframe>>,
    pub(crate) peers: Mutex<HashMap<u32, PeerEntry>>,
    pub(crate) inbound_tx: Sender<NveWireInboundMessage>,
    pub(crate) inbound_notify: Arc<tokio::sync::Notify>,
    /// Lossless lifecycle + `Rpc | Push` event lane, installed once by
    /// [`crate::NveWireServer::take_peer_events`] (events are skipped until a consumer exists).
    pub(crate) peer_events: OnceLock<mpsc::Sender<NveWirePeerEvent>>,
    pub(crate) frames_sent: AtomicU64,
    pub(crate) datagrams_sent: AtomicU64,
    pub(crate) frames_received: AtomicU64,
    pub(crate) wire_bytes_tx: AtomicU64,
    pub(crate) wire_bytes_rx: AtomicU64,
    pub(crate) rejected_handshakes: AtomicU64,
    pub(crate) shutdown: AtomicBool,
    pub(crate) shutdown_notify: Arc<tokio::sync::Notify>,
}

impl SharedServerState {
    pub(crate) fn verify_hello(
        &self,
        hello: &NveWireHello,
    ) -> Result<(), (NveWireRejectReason, &'static str)> {
        let authorized = match &self.token_verifier {
            Some(verify) => verify(&hello.bearer_token),
            None => verify_bearer_token(&self.bearer_token, &hello.bearer_token),
        };
        if !authorized {
            self.rejected_handshakes.fetch_add(1, Ordering::Relaxed);
            return Err((NveWireRejectReason::Unauthorized, "invalid bearer token"));
        }
        if hello.schema_version != self.schema_version {
            self.rejected_handshakes.fetch_add(1, Ordering::Relaxed);
            return Err((
                NveWireRejectReason::SchemaVersionMismatch,
                "wire schema version mismatch",
            ));
        }
        Ok(())
    }

    pub(crate) fn make_hello_ack(&self, session_id: u32, transport: NveWireTransportKind) -> Bytes {
        let mut caps = SERVER_CAPABILITIES;
        if !matches!(
            transport,
            NveWireTransportKind::Quic | NveWireTransportKind::WebTransport
        ) {
            caps &= !NVE_WIRE_CAP_DEDICATED_RPC_STREAM;
        }
        let ack = NveWireHelloAck {
            session_id,
            schema_version: self.schema_version,
            server_capabilities: caps,
        };
        let bytes = NveWireFrame::new(NveWireKind::HelloAck, 1, ack.encode().to_vec())
            .encode()
            .unwrap_or_default();
        Bytes::from(bytes)
    }

    pub(crate) fn make_reject(reason: NveWireRejectReason, detail: &str) -> Bytes {
        let bytes = NveWireFrame::new(NveWireKind::Reject, 1, reason.encode(detail))
            .encode()
            .unwrap_or_default();
        Bytes::from(bytes)
    }

    pub(crate) fn register_peer(&self, transport: NveWireTransportKind) -> RegisteredPeer {
        let session_id = self.next_session_id.fetch_add(1, Ordering::Relaxed);
        let (tx, out_rx) = mpsc::unbounded_channel();
        let (rpc_tx, rpc_rx) = mpsc::channel(PEER_RPC_OUTBOUND_CAP);
        let reply_tx = tx.clone();
        let mut emit_join_kf_req = false;
        {
            let kf_guard = self
                .latest_keyframe
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut peers = self.peers.lock().unwrap_or_else(|e| e.into_inner());
            let (join_sent_kf_seq, pending_kf_request) = if let Some(cached) = kf_guard.as_ref() {
                if tx.send(OutboundCommand::Stream(cached.bytes.clone())).is_ok() {
                    self.frames_sent.fetch_add(1, Ordering::Relaxed);
                    self.wire_bytes_tx
                        .fetch_add(cached.bytes.len() as u64, Ordering::Relaxed);
                    (cached.seq, false)
                } else {
                    (0, false)
                }
            } else if self.had_scene_frame.load(Ordering::Acquire) {
                // Deltas invalidated `latest_keyframe`; ask producer for ONE fresh full keyframe
                // targeted to this joining/reconnecting peer so it never rolls back to Frame 1.
                emit_join_kf_req = true;
                (0, true)
            } else {
                (0, false)
            };
            peers.insert(
                session_id,
                PeerEntry {
                    transport,
                    tx,
                    rpc_tx,
                    join_sent_kf_seq,
                    pending_kf_request,
                },
            );
        }
        if emit_join_kf_req {
            self.forward_inbound(
                session_id,
                transport,
                NveWireFrame::new(NveWireKind::KeyframeRequest, 0, Vec::new()),
            );
        }
        RegisteredPeer {
            session_id,
            out_rx,
            rpc_rx,
            reply_tx,
        }
    }

    pub(crate) fn unregister_peer(&self, session_id: u32) {
        self.peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&session_id);
    }

    /// Clones the bounded `Rpc | Push` sender for `session_id` (never held across `.await`).
    pub(crate) fn peer_rpc_sender(&self, session_id: u32) -> Option<mpsc::Sender<Bytes>> {
        self.peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session_id)
            .map(|p| p.rpc_tx.clone())
    }

    /// Delivers one lifecycle / `Rpc | Push` event losslessly (awaiting lane capacity) when a
    /// consumer installed the lane via `take_peer_events`.
    pub(crate) async fn emit_peer_event(&self, event: NveWirePeerEvent) {
        if let Some(tx) = self.peer_events.get() {
            let _ = tx.send(event).await;
        }
    }

    fn forward_inbound(&self, session_id: u32, transport: NveWireTransportKind, frame: NveWireFrame) {
        let _ = self.inbound_tx.send(NveWireInboundMessage {
            session_id,
            transport,
            frame,
        });
        self.inbound_notify.notify_waiters();
    }

    /// Routes one authenticated inbound frame: `Rpc | Push` channels go to the lossless peer-event
    /// lane, everything else to the UI/control handler. Returns `false` when the peer said `Bye`.
    pub(crate) async fn route_inbound(
        &self,
        session_id: u32,
        transport: NveWireTransportKind,
        frame: NveWireFrame,
        reply_tx: &mpsc::UnboundedSender<OutboundCommand>,
    ) -> bool {
        if frame.channel.is_rpc_lane() {
            self.frames_received.fetch_add(1, Ordering::Relaxed);
            self.wire_bytes_rx
                .fetch_add((frame.payload.len() + 16) as u64, Ordering::Relaxed);
            self.emit_peer_event(NveWirePeerEvent::Frame { session_id, frame })
                .await;
            return true;
        }
        self.handle_inbound_frame(session_id, transport, frame, reply_tx)
    }

    fn handle_inbound_frame(
        &self,
        session_id: u32,
        transport: NveWireTransportKind,
        frame: NveWireFrame,
        reply_tx: &mpsc::UnboundedSender<OutboundCommand>,
    ) -> bool {
        self.frames_received.fetch_add(1, Ordering::Relaxed);
        self.wire_bytes_rx
            .fetch_add((frame.payload.len() + 16) as u64, Ordering::Relaxed);
        match frame.kind {
            NveWireKind::Ping => {
                if let Ok(pong) =
                    NveWireFrame::new(NveWireKind::Pong, frame.sequence, frame.payload).encode()
                {
                    let _ = reply_tx.send(OutboundCommand::Stream(Bytes::from(pong)));
                }
                true
            }
            NveWireKind::Bye => false,
            NveWireKind::KeyframeRequest => {
                if self.serve_keyframe_request(session_id, &frame, reply_tx) {
                    self.forward_inbound(session_id, transport, frame);
                }
                true
            }
            _ => {
                self.forward_inbound(session_id, transport, frame);
                true
            }
        }
    }

    /// Serves a `KeyframeRequest` from the cache when possible. Returns `true` when the request
    /// must be forwarded to the producer.
    fn serve_keyframe_request(
        &self,
        session_id: u32,
        frame: &NveWireFrame,
        reply_tx: &mpsc::UnboundedSender<OutboundCommand>,
    ) -> bool {
        let is_reconnect_init = frame.payload.as_slice() == [KEYFRAME_REQ_RECONNECT_INIT];
        // Lock ordering: `latest_keyframe` -> `peers`.
        let kf_guard = self
            .latest_keyframe
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut peers = self.peers.lock().unwrap_or_else(|e| e.into_inner());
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
        // Only deduplicate automatic reconnect-init requests against the exact cached keyframe
        // `register_peer` already pushed; explicit recovery requests (empty payload) are ALWAYS
        // served immediately!
        let suppress_dup = is_reconnect_init
            && peers.get_mut(&session_id).is_some_and(|p| {
                let dup = p.join_sent_kf_seq == cached.seq;
                if dup {
                    p.join_sent_kf_seq = 0;
                }
                dup
            });
        if !suppress_dup {
            if let Some(p) = peers.get_mut(&session_id) {
                p.join_sent_kf_seq = 0;
                p.pending_kf_request = false;
            }
            if reply_tx
                .send(OutboundCommand::Stream(cached.bytes.clone()))
                .is_ok()
            {
                self.frames_sent.fetch_add(1, Ordering::Relaxed);
                self.wire_bytes_tx
                    .fetch_add(cached.bytes.len() as u64, Ordering::Relaxed);
            }
        }
        false
    }
}
