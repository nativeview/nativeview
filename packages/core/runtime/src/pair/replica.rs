//! Shared thin-client pairing replica queue & [`WireResyncState`] driver reusable by desktop
//! shells (e.g. `nativeview-skia-shell`) without duplicating wire transport or resync state machines.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use nativeview_abi::{
    DispatchResult, EventBatchBuf, SurfaceId, SurfaceToken, ValidatedEvents, WindowStateLatch,
};
use nativeview_layout::{LaidOutScene, StoreLayoutEngine};
use nativeview_store::wire::WireDecoder;
use nativeview_wire::{
    decode_dispatch_outcome_payload, NvWireClientConfig, NvWireKind, NvWireMetrics,
    NvWireTransportKind, PairConnectConfig, ReconnectConfig, ReconnectingWireClient,
    WireInboundItem, WireResyncState, WireWakeCallback, FRAME_ACK_STATUS_APPLIED,
    FRAME_ACK_STATUS_DECODE_ERROR,
};

use super::close_keys::{
    route_pending_dispatch_outcomes_queue, send_events_tracking_close_keys, PendingCloseKeys,
};
use super::rpc::PairHostRpcBridge;
use super::window_state::WindowStateUplink;
use crate::builder::RuntimeError;

const MAX_PENDING_REMOTE_FRAMES: usize = 256;

pub(crate) fn send_validated_events(
    client: &ReconnectingWireClient,
    events: ValidatedEvents<'_>,
) -> bool {
    if events.is_empty() || !client.is_connected() {
        return false;
    }
    let mut buf = EventBatchBuf::with_capacity(events.len(), events.bytes().len());
    buf.extend_from_validated(events);
    client.send_events(buf.to_wire_bytes()).is_ok()
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct WireSessionEpoch(u64);

struct QueuedRemoteFrame {
    session_id: u64,
    sequence: u32,
    is_keyframe: bool,
    is_frame1: bool,
    payload: Vec<u8>,
}

/// Shared thin-client pairing replica queue & [`WireResyncState`] driver reusable by desktop
/// shells (e.g. `nativeview-skia-shell`) without duplicating wire transport or resync state machines.
pub struct PairReplicaClient {
    host_rpc: Option<PairHostRpcBridge>,
    client: ReconnectingWireClient,
    endpoint_label: String,
    pending_frames: VecDeque<QueuedRemoteFrame>,
    has_seen_frame: bool,
    resync: WireResyncState,
    last_dequeued_session: WireSessionEpoch,
    last_dequeued_sequence: u32,
    last_dequeued_resets: bool,
    pending_ack: Option<(u64, u32)>,
    pending_close_keys: PendingCloseKeys,
    pending_outcomes: Vec<(u64, u32, DispatchResult)>,
    window_state: WindowStateLatch,
    window_uplink: WindowStateUplink,
}

impl PairReplicaClient {
    /// Connects synchronously to a remote `nv pair` server using [`PairConnectConfig`].
    pub fn connect(config: PairConnectConfig, client_name: &str) -> Result<Self, RuntimeError> {
        Self::connect_for_surface(config, client_name, SurfaceId::ROOT)
    }

    /// Connects synchronously for an explicit [`SurfaceId`], allocating a fresh monotonic
    /// reload generation for its Direct-FFI RPC bridge.
    pub fn connect_for_surface(
        config: PairConnectConfig,
        client_name: &str,
        surface_id: SurfaceId,
    ) -> Result<Self, RuntimeError> {
        let uri = config
            .resolve_uri()
            .map_err(|e| RuntimeError::Io(format!("invalid pair endpoint '{}': {e}", config.addr)))?;
        let mut wire_cfg = NvWireClientConfig::new(uri.token.clone(), client_name);
        wire_cfg.cert_sha256 = uri.cert_sha256;
        let client =
            ReconnectingWireClient::connect_sync(uri, wire_cfg, ReconnectConfig::default(), None)
                .map_err(|e| {
                    RuntimeError::Io(format!("wire pair connect to {} failed: {e}", config.addr))
                })?;
        Ok(Self::from_client(client, config.addr, surface_id))
    }

    /// Spawns a background reconnecting client (used when initial handshake should not block).
    pub fn spawn_with_reconnect(
        config: PairConnectConfig,
        client_name: &str,
        reconnect: ReconnectConfig,
    ) -> Result<Self, RuntimeError> {
        let uri = config
            .resolve_uri()
            .map_err(|e| RuntimeError::Io(format!("invalid pair endpoint '{}': {e}", config.addr)))?;
        let mut wire_cfg = NvWireClientConfig::new(uri.token.clone(), client_name);
        wire_cfg.cert_sha256 = uri.cert_sha256;
        let client = ReconnectingWireClient::spawn(uri, wire_cfg, reconnect, None)
            .map_err(|e| RuntimeError::Io(format!("wire spawn failed: {e}")))?;
        Ok(Self::from_client(client, config.addr, SurfaceId::ROOT))
    }

    fn from_client(
        client: ReconnectingWireClient,
        endpoint_label: String,
        surface_id: SurfaceId,
    ) -> Self {
        let token = SurfaceToken::new(surface_id, crate::direct::next_global_reload_gen());
        let host_rpc = PairHostRpcBridge::attach(&client, token);
        Self {
            host_rpc,
            client,
            endpoint_label,
            pending_frames: VecDeque::new(),
            has_seen_frame: false,
            resync: WireResyncState::new(),
            last_dequeued_session: WireSessionEpoch(0),
            last_dequeued_sequence: 0,
            last_dequeued_resets: false,
            pending_ack: None,
            pending_close_keys: PendingCloseKeys::new(),
            pending_outcomes: Vec::new(),
            window_state: WindowStateLatch::new(),
            window_uplink: WindowStateUplink::default(),
        }
    }

    /// Reports the rendering host's window state (an `NvHostEventBatch` with
    /// `NV_EVENT_WINDOW_HOST_ENVIRONMENT`, safe-area or keyboard insets; other records are
    /// ignored) to the remote app. The latest state is sent now when it changed, and again on
    /// every reconnect. Returns `true` when a batch went upstream.
    pub fn report_host_events(&mut self, batch: &[u8]) -> bool {
        let _ = self.window_state.ingest_batch(batch);
        self.window_uplink.flush(&self.window_state, &self.client)
    }

    /// Returns the cumulative number of authentication rejections from the paired host.
    #[inline]
    pub fn auth_rejections(&self) -> u64 {
        self.client.auth_rejections()
    }

    /// Returns the active [`NvWireTransportKind`] (QUIC, WebTransport, or WebSocket).
    #[inline]
    pub fn transport(&self) -> NvWireTransportKind {
        self.client.transport_kind()
    }

    /// Returns the current wire session identifier.
    #[inline]
    pub fn session_id(&self) -> u32 {
        self.client.session_id()
    }

    /// Returns `true` while the replica transport is connected to the paired host.
    #[inline]
    pub fn is_connected(&self) -> bool {
        self.client.is_connected()
    }

    /// Returns the total command-delta and keyframe frames received across the session.
    #[inline]
    pub fn frames_received(&self) -> u64 {
        let m = self.client.metrics();
        m.command_deltas_received.saturating_add(m.keyframes_received)
    }

    /// Returns the most recently received frame sequence number.
    #[inline]
    pub fn last_seq(&self) -> u32 {
        self.client.metrics().last_sequence
    }

    /// Returns a snapshot of the underlying wire transport [`NvWireMetrics`].
    #[inline]
    pub fn metrics(&self) -> NvWireMetrics {
        self.client.metrics()
    }

    /// Returns `true` if at least one remote wire frame or dispatch outcome is buffered or awaiting ingest.
    #[inline]
    pub fn has_pending_frame(&self) -> bool {
        !self.pending_frames.is_empty()
            || !self.pending_outcomes.is_empty()
            || self.client.pending_items() != 0
    }

    /// Installs or clears the wake callback invoked when inbound wire frames arrive.
    pub fn set_wake_callback(&mut self, wake: Option<WireWakeCallback>) {
        self.client.set_wake_callback(wake);
    }

    /// Forwards a validated batch of user input events to the paired remote host, tracking
    /// close-request key downs so server [`NvWireKind::DispatchOutcome`] replies can be routed
    /// through [`Self::route_pending_dispatch_outcomes`].
    pub fn send_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        send_events_tracking_close_keys(&self.client, &mut self.pending_close_keys, events)
    }

    /// Routes queued server [`NvWireKind::DispatchOutcome`] replies through
    /// [`LaidOutScene::dispatch_routing_close_request`] (`[INV:close-request-single-path]`),
    /// forwarding at most one synthesized target-only `Custom "close"` upstream per call.
    /// Returns `true` if a `close` event was routed.
    pub fn route_pending_dispatch_outcomes<L: StoreLayoutEngine>(
        &mut self,
        scene: &LaidOutScene<L>,
        key_scratch: &mut EventBatchBuf,
        close_batch: &mut EventBatchBuf,
    ) -> bool {
        while let Some(item) = self.client.try_recv_item() {
            let _ = self.ingest_item(item);
        }
        let client = &self.client;
        route_pending_dispatch_outcomes_queue(
            Some(scene),
            &mut self.pending_close_keys,
            &mut self.pending_outcomes,
            key_scratch,
            close_batch,
            |ev| {
                let _ = send_validated_events(client, ev);
            },
        )
    }

    fn ingest_item(&mut self, item: WireInboundItem) -> Option<u32> {
        match item {
            WireInboundItem::SessionStarted {
                session_id,
                reconnected,
            } => {
                if reconnected {
                    self.pending_frames.clear();
                    self.pending_ack = None;
                    self.pending_close_keys.prune_older_sessions(session_id);
                    self.pending_outcomes
                        .retain(|&(sid, _, _)| sid >= session_id);
                }
                self.resync
                    .on_session_started(session_id, reconnected, self.has_seen_frame);
                self.window_uplink.on_session_started();
                let _ = self.window_uplink.flush(&self.window_state, &self.client);
                None
            }
            WireInboundItem::Overflowed { session_id } => {
                self.pending_frames.clear();
                self.pending_ack = None;
                self.pending_close_keys.clear();
                self.pending_outcomes.clear();
                let client = &self.client;
                self.resync
                    .on_overflowed(session_id, || client.request_keyframe().is_ok());
                None
            }
            WireInboundItem::Frame { session_id, frame } => {
                if frame.kind == NvWireKind::DispatchOutcome {
                    if let Ok((event_sequence, outcome)) =
                        decode_dispatch_outcome_payload(&frame.payload)
                    {
                        self.pending_outcomes
                            .push((session_id, event_sequence, outcome));
                    }
                    return None;
                }
                if !matches!(
                    frame.kind,
                    NvWireKind::CommandDelta | NvWireKind::SceneKeyframe
                ) || frame.payload.is_empty()
                {
                    return None;
                }
                let is_keyframe = frame.kind == NvWireKind::SceneKeyframe;
                let is_frame1 =
                    WireDecoder::validate_header(&frame.payload).is_ok_and(|(num, _)| num == 1);
                let has_queued_resync_base = self.pending_frames.front().is_some_and(|f| {
                    (f.is_keyframe || f.is_frame1) && f.session_id == session_id
                });
                if !self.resync.should_apply(is_keyframe, is_frame1) && !has_queued_resync_base {
                    return None;
                }
                if is_keyframe || is_frame1 {
                    self.pending_frames.clear();
                } else if self.pending_frames.len() >= MAX_PENDING_REMOTE_FRAMES {
                    self.pending_frames.clear();
                    self.pending_ack = None;
                    let client = &self.client;
                    self.resync
                        .on_overflowed(session_id, || client.request_keyframe().is_ok());
                    return None;
                }
                let seq = frame.sequence;
                self.pending_frames.push_back(QueuedRemoteFrame {
                    session_id,
                    sequence: seq,
                    is_keyframe,
                    is_frame1,
                    payload: frame.payload,
                });
                self.has_seen_frame = true;
                Some(seq)
            }
        }
    }

    /// Blocks up to `timeout` until a paired remote wire frame arrives and returns `(seq, bytes)`.
    pub fn wait_for_frame(&mut self, timeout: Duration) -> Result<(u32, Vec<u8>), RuntimeError> {
        let deadline = Instant::now() + timeout;
        let mut last_seq = self.client.metrics().last_sequence;
        while self.pending_frames.is_empty() {
            let now = Instant::now();
            if now >= deadline {
                return Err(RuntimeError::Io(format!(
                    "timed out waiting for paired wire frame from {}",
                    self.endpoint_label
                )));
            }
            let Some(item) = self.client.recv_item_timeout(deadline - now) else {
                continue;
            };
            if let Some(seq) = self.ingest_item(item) {
                last_seq = seq;
            }
        }
        while let Some(item) = self.client.try_recv_item() {
            if let Some(seq) = self.ingest_item(item) {
                last_seq = seq;
            }
        }
        let latest = self
            .pending_frames
            .back()
            .map(|f| f.payload.clone())
            .unwrap_or_default();
        Ok((last_seq, latest))
    }

    /// Dequeues the next buffered remote wire frame as `(is_keyframe, payload)`, if any.
    pub fn take_queued_wire_frame(&mut self) -> Option<(bool, Vec<u8>)> {
        while let Some(item) = self.client.try_recv_item() {
            let _ = self.ingest_item(item);
        }
        let q = self.pending_frames.pop_front()?;
        self.last_dequeued_session = WireSessionEpoch(q.session_id);
        self.last_dequeued_sequence = q.sequence;
        self.last_dequeued_resets = q.is_keyframe || q.is_frame1;
        Some((q.is_keyframe, q.payload))
    }

    /// Marks the most recently dequeued remote wire frame as successfully applied.
    pub fn on_queued_wire_frame_applied(&mut self, is_keyframe: bool) {
        if is_keyframe || self.last_dequeued_resets {
            self.resync.mark_keyframe_applied();
        }
        if self.last_dequeued_session.0 != 0 {
            self.pending_ack = Some((self.last_dequeued_session.0, self.last_dequeued_sequence));
        }
    }

    /// Emits a `FrameAck` for the most recently applied remote frame (call after presenting, or
    /// immediately for headless/occluded windows).
    pub fn ack_presented_frame(&mut self) {
        if let Some((sid, seq)) = self.pending_ack.take() {
            self.client.send_frame_ack(sid, seq, FRAME_ACK_STATUS_APPLIED);
        }
    }

    /// Handles a wire decode error by clearing stale frames, NACKing, and requesting a keyframe.
    pub fn on_queued_wire_frame_error(&mut self) {
        self.pending_frames.clear();
        self.pending_ack = None;
        self.pending_close_keys.clear();
        self.pending_outcomes.clear();
        let sid = if self.last_dequeued_session.0 != 0 {
            self.last_dequeued_session.0
        } else {
            self.client.active_session_id()
        };
        if sid != 0 {
            self.client
                .send_frame_ack(sid, self.last_dequeued_sequence, FRAME_ACK_STATUS_DECODE_ERROR);
        }
        let client = &self.client;
        self.resync
            .on_decode_error(sid, || client.request_keyframe().is_ok());
    }

    /// Formats a concise human-readable connection status banner for host chrome/diagnostics.
    pub fn remote_status_banner(&self) -> String {
        let m = self.metrics();
        let transport = self.client.transport_kind();
        if self.client.auth_rejections() > 0 {
            let reason = self
                .client
                .last_error()
                .unwrap_or_else(|| "unauthorized".to_owned());
            return format!("Paired {} [AUTH REJECTED] · {reason}", transport.as_str());
        }
        let state = if self.is_connected() {
            "LIVE"
        } else {
            "RECONNECTING"
        };
        format!(
            "Paired {} [{}] · seq #{} · {} B rx",
            transport.as_str(),
            state,
            m.last_sequence,
            m.wire_bytes_rx
        )
    }

    /// Shuts down the host-RPC bridge and disconnects the underlying wire transport.
    pub fn disconnect(&mut self) {
        self.pending_close_keys.clear();
        self.pending_outcomes.clear();
        if let Some(mut rpc) = self.host_rpc.take() {
            rpc.shutdown();
        }
        self.client.shutdown();
    }
}

impl Drop for PairReplicaClient {
    fn drop(&mut self) {
        self.disconnect();
    }
}
