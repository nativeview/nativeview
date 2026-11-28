//! Client-side transport plumbing shared by QUIC, WebTransport, and WSS/WS connections:
//! telemetry counters, the inbound router (lossy bounded UI queue vs lossless `Rpc | Push` lane),
//! and the generic writer / reader tasks.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use crossbeam_channel::{bounded, Receiver, Sender, TrySendError};
use tokio::sync::{mpsc, Notify};

use nve_wire_core::{NveWireFrame, NveWireKind, NveWireMetrics};

use crate::io::{recv_rpc_lane, FrameReader, FrameWriter};
use crate::rpc_lane::{RpcLaneEvent, RPC_LANE_EVENTS_CAP, RPC_OUTBOUND_CAP};

/// Bounded capacity for inbound frames queued per transport client.
pub(crate) const CLIENT_INBOUND_CAP: usize = 256;
/// Bounded capacity for outbound frames queued per transport client.
pub(crate) const CLIENT_OUTBOUND_CAP: usize = 256;
/// Epoch reported by a standalone (non-reconnecting) client's [`RpcLaneEvent`]s.
pub(crate) const STANDALONE_EPOCH: u64 = 1;

pub(crate) enum ClientOut {
    Stream(Bytes),
    Datagram(Bytes),
    Close,
}

pub(crate) enum ClientInboundEvent {
    Frame(NveWireFrame),
    Overflowed,
}

#[derive(Default)]
pub(crate) struct ClientStats {
    frames_received: AtomicU64,
    keyframes_received: AtomicU64,
    command_deltas_received: AtomicU64,
    node_patch_deltas_received: AtomicU64,
    slot_chunks_received: AtomicU64,
    crdt_deltas_received: AtomicU64,
    presence_received: AtomicU64,
    rpc_frames_received: AtomicU64,
    pub(crate) events_sent: AtomicU64,
    wire_bytes_rx: AtomicU64,
    pub(crate) wire_bytes_tx: AtomicU64,
    last_sequence: AtomicU32,
    pub(crate) inbound_overflow: AtomicBool,
    pub(crate) dropped_inbound: AtomicU64,
    pub(crate) connected: AtomicBool,
}

impl ClientStats {
    pub(crate) fn new() -> Self {
        let stats = Self::default();
        stats.connected.store(true, Ordering::Release);
        stats
    }

    pub(crate) fn record_inbound(&self, frame: &NveWireFrame) {
        self.wire_bytes_rx
            .fetch_add((frame.payload.len() + 16) as u64, Ordering::Relaxed);
        self.last_sequence.store(frame.sequence, Ordering::Relaxed);
        let counter = match frame.kind {
            NveWireKind::SceneKeyframe => {
                self.frames_received.fetch_add(1, Ordering::Relaxed);
                &self.keyframes_received
            }
            NveWireKind::CommandDelta => {
                self.frames_received.fetch_add(1, Ordering::Relaxed);
                &self.command_deltas_received
            }
            NveWireKind::NodePatchDelta => {
                self.frames_received.fetch_add(1, Ordering::Relaxed);
                &self.node_patch_deltas_received
            }
            NveWireKind::SlotChunk => &self.slot_chunks_received,
            NveWireKind::CrdtDelta => &self.crdt_deltas_received,
            NveWireKind::Presence => &self.presence_received,
            NveWireKind::Rpc | NveWireKind::Push => &self.rpc_frames_received,
            _ => return,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn snapshot(&self, session_id: u32) -> NveWireMetrics {
        NveWireMetrics {
            session_id,
            frames_received: self.frames_received.load(Ordering::Relaxed),
            keyframes_received: self.keyframes_received.load(Ordering::Relaxed),
            command_deltas_received: self.command_deltas_received.load(Ordering::Relaxed),
            node_patch_deltas_received: self.node_patch_deltas_received.load(Ordering::Relaxed),
            slot_chunks_received: self.slot_chunks_received.load(Ordering::Relaxed),
            crdt_deltas_received: self.crdt_deltas_received.load(Ordering::Relaxed),
            presence_received: self.presence_received.load(Ordering::Relaxed),
            rpc_frames_received: self.rpc_frames_received.load(Ordering::Relaxed),
            events_sent: self.events_sent.load(Ordering::Relaxed),
            wire_bytes_rx: self.wire_bytes_rx.load(Ordering::Relaxed),
            wire_bytes_tx: self.wire_bytes_tx.load(Ordering::Relaxed),
            last_sequence: self.last_sequence.load(Ordering::Relaxed),
        }
    }
}

/// Pushes an inbound frame into the bounded client queue; on overflow, drains stale deltas, sets
/// `inbound_overflow` so the consumer triggers keyframe resync, and preserves `SceneKeyframe`.
fn push_inbound(
    tx: &Sender<NveWireFrame>,
    drain_rx: &Receiver<NveWireFrame>,
    frame: NveWireFrame,
    stats: &ClientStats,
) {
    match tx.try_send(frame) {
        Ok(()) | Err(TrySendError::Disconnected(_)) => {}
        Err(TrySendError::Full(f)) => {
            let mut dropped = 0u64;
            while drain_rx.try_recv().is_ok() {
                dropped += 1;
            }
            stats.inbound_overflow.store(true, Ordering::Release);
            if f.kind != NveWireKind::SceneKeyframe || tx.try_send(f).is_err() {
                dropped += 1;
            }
            stats.dropped_inbound.fetch_add(dropped, Ordering::Relaxed);
        }
    }
}

/// Lazily installed `Rpc | Push` receiver slot for one [`crate::NveWireClient`].
///
/// Until a caller invokes `take_rpc_lane()` / `take_rpc_events()`, `tx` stays `None` and any
/// unsolicited `Rpc | Push` frames are dropped rather than stalling stream-0 UI reads.
#[derive(Default)]
pub(crate) struct ClientRpcLane {
    taken: bool,
    disconnected: bool,
    tx: Option<mpsc::Sender<RpcLaneEvent>>,
}

/// Demuxes inbound frames: `Rpc | Push` channels into the lazily attached lossless lane (awaiting
/// capacity once installed), everything else into the lossy bounded UI queue.
#[derive(Clone)]
pub(crate) struct InboundRouter {
    ui_tx: Sender<NveWireFrame>,
    ui_drain: Receiver<NveWireFrame>,
    pub(crate) rpc_lane: Arc<Mutex<ClientRpcLane>>,
    pub(crate) stats: Arc<ClientStats>,
    pub(crate) notify: Arc<Notify>,
}

impl InboundRouter {
    /// Installs (once) the lossless `Rpc | Push` event channel, returning `(rx, initial_epoch)`.
    /// If the connection already disconnected, returns an already-closed receiver with epoch `0`.
    pub(crate) fn install_rpc_events(&self) -> Option<(mpsc::Receiver<RpcLaneEvent>, u64)> {
        let mut lane = self.rpc_lane.lock().unwrap_or_else(|e| e.into_inner());
        if lane.taken {
            return None;
        }
        lane.taken = true;
        let (tx, rx) = mpsc::channel(RPC_LANE_EVENTS_CAP);
        if lane.disconnected || !self.stats.connected.load(Ordering::Acquire) {
            return Some((rx, 0));
        }
        let _ = tx.try_send(RpcLaneEvent::Connected {
            epoch: STANDALONE_EPOCH,
        });
        lane.tx = Some(tx);
        Some((rx, STANDALONE_EPOCH))
    }

    pub(crate) async fn route(&self, frame: NveWireFrame) {
        self.stats.record_inbound(&frame);
        if frame.channel.is_rpc_lane() {
            let tx = self
                .rpc_lane
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .tx
                .clone();
            if let Some(tx) = tx {
                let _ = tx.send(RpcLaneEvent::Frame(frame)).await;
            }
        } else {
            push_inbound(&self.ui_tx, &self.ui_drain, frame, &self.stats);
            self.notify.notify_waiters();
        }
    }

    /// Marks the connection dead and emits at most one lane `Disconnected` event (then closes it).
    pub(crate) async fn on_disconnect(&self) {
        self.stats.connected.store(false, Ordering::Release);
        self.notify.notify_waiters();
        let tx = self.take_disconnect_tx();
        if let Some(tx) = tx {
            let _ = tx
                .send(RpcLaneEvent::Disconnected {
                    epoch: STANDALONE_EPOCH,
                })
                .await;
        }
    }

    /// Synchronous counterpart for `NveWireClient::{close, close_graceful}`: marks the connection
    /// dead, emits `Disconnected` non-blockingly if room exists, and drops `rpc_lane.tx` so any
    /// attached `RpcLane` receiver wakes and fails in-flight calls immediately.
    pub(crate) fn on_disconnect_sync(&self) {
        self.stats.connected.store(false, Ordering::Release);
        self.notify.notify_waiters();
        if let Some(tx) = self.take_disconnect_tx() {
            let _ = tx.try_send(RpcLaneEvent::Disconnected {
                epoch: STANDALONE_EPOCH,
            });
        }
    }

    fn take_disconnect_tx(&self) -> Option<mpsc::Sender<RpcLaneEvent>> {
        let mut lane = self.rpc_lane.lock().unwrap_or_else(|e| e.into_inner());
        if lane.disconnected {
            None
        } else {
            lane.disconnected = true;
            lane.tx.take()
        }
    }
}

/// Channels + counters of one client connection before its I/O tasks are spawned.
pub(crate) struct ClientIo {
    pub(crate) router: InboundRouter,
    pub(crate) inbound_rx: Receiver<NveWireFrame>,
    pub(crate) out_tx: mpsc::Sender<ClientOut>,
    pub(crate) out_rx: mpsc::Receiver<ClientOut>,
    pub(crate) rpc_out_tx: mpsc::Sender<Bytes>,
    pub(crate) rpc_out_rx: mpsc::Receiver<Bytes>,
    pub(crate) signals: WriterSignals,
}

/// Writer-exit signals observed by `NveWireClient::close_graceful` and inbound waiters.
#[derive(Clone)]
pub(crate) struct WriterSignals {
    pub(crate) router: InboundRouter,
    pub(crate) done: Arc<Notify>,
    pub(crate) exited: Arc<AtomicBool>,
}

impl ClientIo {
    pub(crate) fn new() -> Self {
        let (ui_tx, inbound_rx) = bounded(CLIENT_INBOUND_CAP);
        let (out_tx, out_rx) = mpsc::channel(CLIENT_OUTBOUND_CAP);
        let (rpc_out_tx, rpc_out_rx) = mpsc::channel(RPC_OUTBOUND_CAP);
        let router = InboundRouter {
            ui_drain: inbound_rx.clone(),
            ui_tx,
            rpc_lane: Arc::new(Mutex::new(ClientRpcLane::default())),
            stats: Arc::new(ClientStats::new()),
            notify: Arc::new(Notify::new()),
        };
        Self {
            signals: WriterSignals {
                router: router.clone(),
                done: Arc::new(Notify::new()),
                exited: Arc::new(AtomicBool::new(false)),
            },
            router,
            inbound_rx,
            out_tx,
            out_rx,
            rpc_out_tx,
            rpc_out_rx,
        }
    }
}

/// Stream-0 writer: UI/control commands plus (when no dedicated stream 1 was negotiated)
/// biased-first `Rpc | Push` frames. When `send_datagram` is `None` (WebSocket transports),
/// `ClientOut::Datagram` falls back to writing on the ordered stream. `on_close` runs once on a
/// graceful `ClientOut::Close`.
pub(crate) async fn run_client_writer<W: FrameWriter, D: Fn(Bytes) + Send>(
    mut writer: W,
    mut out_rx: mpsc::Receiver<ClientOut>,
    mut rpc_rx: Option<mpsc::Receiver<Bytes>>,
    send_datagram: Option<D>,
    on_close: impl FnOnce() + Send,
    signals: WriterSignals,
) {
    loop {
        let cmd = tokio::select! {
            biased;
            Some(bytes) = recv_rpc_lane(&mut rpc_rx) => ClientOut::Stream(bytes),
            cmd = out_rx.recv() => match cmd {
                Some(cmd) => cmd,
                None => break,
            },
        };
        match cmd {
            ClientOut::Stream(bytes) => {
                if writer.write_frame(bytes).await.is_err() {
                    break;
                }
            }
            ClientOut::Datagram(bytes) => {
                if let Some(ref send) = send_datagram {
                    send(bytes);
                } else if writer.write_frame(bytes).await.is_err() {
                    break;
                }
            }
            ClientOut::Close => {
                writer.finish().await;
                on_close();
                break;
            }
        }
    }
    signals.router.stats.connected.store(false, Ordering::Release);
    signals.exited.store(true, Ordering::Release);
    signals.done.notify_waiters();
    signals.router.notify.notify_waiters();
    signals.router.on_disconnect().await;
}

/// Reads frames until EOF / error, routing each one, then reports the disconnect.
pub(crate) async fn run_client_reader<R: FrameReader>(
    mut reader: R,
    router: InboundRouter,
    max_frame_bytes: usize,
) {
    while let Ok(Some(frame)) = reader.read_frame(max_frame_bytes).await {
        router.route(frame).await;
    }
    router.on_disconnect().await;
}
