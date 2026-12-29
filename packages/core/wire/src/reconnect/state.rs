//! Shared atomic/locked state between [`crate::ReconnectingWireClient`] and its worker loop.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use nativeview_wire_core::{NvWireMetrics, NvWireTransportKind};
use tokio::sync::{mpsc, Notify};

use super::types::WireWakeCallback;
use crate::rpc_lane::{RpcLaneEvent, RPC_LANE_EVENTS_CAP};
use crate::NvWireClient;

/// Bounded capacity for inbound items exposed by [`crate::ReconnectingWireClient`].
pub(crate) const RECONNECT_INBOUND_CAP: usize = 256;
/// Bounded capacity for outbound commands queued into [`crate::ReconnectingWireClient`].
pub(crate) const RECONNECT_OUTBOUND_CAP: usize = 256;

#[derive(Default)]
struct RpcLaneState {
    installed: bool,
    closed: bool,
    tx: Option<mpsc::Sender<RpcLaneEvent>>,
    current_epoch: u64,
}

pub(crate) struct SharedState {
    pub(crate) connected: Arc<AtomicBool>,
    pub(crate) dedicated_rpc_stream: AtomicBool,
    pub(crate) transport: AtomicU8,
    pub(crate) server_session_id: AtomicU32,
    pub(crate) active_session_id: AtomicU64,
    pub(crate) next_session_seq: AtomicU64,
    pub(crate) next_event_seq: AtomicU32,
    pub(crate) reconnect_count: AtomicU64,
    pub(crate) auth_rejections: AtomicU64,
    pub(crate) dropped_outbound: AtomicU64,
    pub(crate) dropped_inbound: AtomicU64,
    delivered_keyframes: AtomicU64,
    pub(crate) base_client_dropped_inbound: AtomicU64,
    pub(crate) cur_client_dropped_inbound: AtomicU64,
    pub(crate) last_error: Mutex<Option<String>>,
    pub(crate) metrics: Mutex<NvWireMetrics>,
    base_metrics: Mutex<NvWireMetrics>,
    pub(crate) wake: RwLock<Option<WireWakeCallback>>,
    rpc_lane: Mutex<RpcLaneState>,
    pub(crate) frame_ack: crate::frame_ack::FrameAckCoalescer,
    pub(crate) stop: AtomicBool,
    pub(crate) stop_notify: Notify,
}

impl SharedState {
    pub(crate) fn new(wake: Option<WireWakeCallback>, connected: Arc<AtomicBool>) -> Self {
        connected.store(false, Ordering::Release);
        Self {
            connected,
            dedicated_rpc_stream: AtomicBool::new(false),
            transport: AtomicU8::new(NvWireTransportKind::Auto as u8),
            server_session_id: AtomicU32::new(0),
            active_session_id: AtomicU64::new(0),
            next_session_seq: AtomicU64::new(1),
            next_event_seq: AtomicU32::new(1),
            reconnect_count: AtomicU64::new(0),
            auth_rejections: AtomicU64::new(0),
            dropped_outbound: AtomicU64::new(0),
            dropped_inbound: AtomicU64::new(0),
            delivered_keyframes: AtomicU64::new(0),
            base_client_dropped_inbound: AtomicU64::new(0),
            cur_client_dropped_inbound: AtomicU64::new(0),
            last_error: Mutex::new(None),
            metrics: Mutex::new(NvWireMetrics::default()),
            base_metrics: Mutex::new(NvWireMetrics::default()),
            wake: RwLock::new(wake),
            rpc_lane: Mutex::new(RpcLaneState::default()),
            frame_ack: crate::frame_ack::FrameAckCoalescer::new(),
            stop: AtomicBool::new(false),
            stop_notify: Notify::new(),
        }
    }

    pub(crate) fn install_rpc_lane(&self) -> Option<(mpsc::Receiver<RpcLaneEvent>, u64)> {
        let mut lane = self.rpc_lane.lock().unwrap_or_else(|e| e.into_inner());
        if lane.installed {
            return None;
        }
        lane.installed = true;
        let (tx, rx) = mpsc::channel(RPC_LANE_EVENTS_CAP);
        let closed = lane.closed || self.stop.load(Ordering::Acquire);
        let initial_epoch = if closed { 0 } else { lane.current_epoch };
        if initial_epoch > 0 {
            let _ = tx.try_send(RpcLaneEvent::Connected {
                epoch: initial_epoch,
            });
        }
        if !closed {
            lane.tx = Some(tx);
        }
        Some((rx, initial_epoch))
    }

    pub(crate) fn begin_rpc_epoch(&self, epoch: u64) -> Option<mpsc::Sender<RpcLaneEvent>> {
        let mut lane = self.rpc_lane.lock().unwrap_or_else(|e| e.into_inner());
        lane.current_epoch = epoch;
        lane.tx.clone()
    }

    pub(crate) fn end_rpc_epoch(&self) -> Option<mpsc::Sender<RpcLaneEvent>> {
        let mut lane = self.rpc_lane.lock().unwrap_or_else(|e| e.into_inner());
        lane.current_epoch = 0;
        lane.tx.clone()
    }

    pub(crate) fn rpc_lane_tx(&self) -> Option<mpsc::Sender<RpcLaneEvent>> {
        self.rpc_lane
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tx
            .clone()
    }

    pub(crate) fn close_rpc_lane(&self) {
        let mut lane = self.rpc_lane.lock().unwrap_or_else(|e| e.into_inner());
        lane.closed = true;
        lane.current_epoch = 0;
        lane.tx = None;
    }

    pub(crate) fn fire_wake(&self) {
        let guard = self.wake.read().unwrap_or_else(|e| e.into_inner());
        if let Some(ref cb) = *guard {
            cb();
        }
    }

    pub(crate) fn set_last_error(&self, err: Option<String>) {
        *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = err;
    }

    pub(crate) fn record_delivered_keyframe(&self) {
        self.delivered_keyframes.fetch_add(1, Ordering::Release);
    }

    pub(crate) fn update_metrics_from(&self, client: &NvWireClient) {
        let cur = client.metrics();
        let base = *self.base_metrics.lock().unwrap_or_else(|e| e.into_inner());
        let delivered_kf = self.delivered_keyframes.load(Ordering::Acquire);
        let raw_kf = base.keyframes_received.saturating_add(cur.keyframes_received);
        let undelivered_kf = raw_kf.saturating_sub(delivered_kf);
        let combined = NvWireMetrics {
            session_id: cur.session_id,
            frames_received: base
                .frames_received
                .saturating_add(cur.frames_received)
                .saturating_sub(undelivered_kf),
            keyframes_received: delivered_kf,
            command_deltas_received: base
                .command_deltas_received
                .saturating_add(cur.command_deltas_received),
            crdt_deltas_received: base
                .crdt_deltas_received
                .saturating_add(cur.crdt_deltas_received),
            presence_received: base.presence_received.saturating_add(cur.presence_received),
            rpc_frames_received: base
                .rpc_frames_received
                .saturating_add(cur.rpc_frames_received),
            events_sent: base.events_sent.saturating_add(cur.events_sent),
            wire_bytes_rx: base.wire_bytes_rx.saturating_add(cur.wire_bytes_rx),
            wire_bytes_tx: base.wire_bytes_tx.saturating_add(cur.wire_bytes_tx),
            last_sequence: if cur.last_sequence != 0 {
                cur.last_sequence
            } else {
                base.last_sequence
            },
        };
        *self.metrics.lock().unwrap_or_else(|e| e.into_inner()) = combined;
        self.cur_client_dropped_inbound
            .store(client.dropped_inbound(), Ordering::Release);
    }

    pub(crate) fn checkpoint_metrics(&self) {
        let cur = *self.metrics.lock().unwrap_or_else(|e| e.into_inner());
        *self.base_metrics.lock().unwrap_or_else(|e| e.into_inner()) = cur;
        // Increment `base` BEFORE zeroing `cur` (paired with `cur` then `base` Acquire loads in
        // `dropped_inbound()`) so readers never observe a downward dip across reconnects.
        let cur_dropped = self.cur_client_dropped_inbound.load(Ordering::Acquire);
        self.base_client_dropped_inbound
            .fetch_add(cur_dropped, Ordering::Release);
        self.cur_client_dropped_inbound.store(0, Ordering::Release);
    }
}
