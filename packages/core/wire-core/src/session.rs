//! Sans-I/O `NveWireFrame` v2 client state machine shared by `hosts/web-shell` (WASM),
//! `nve-wire` C ABI, and protocol tests.

use std::collections::VecDeque;

use crate::frame::{
    encode_wire_frame_into_slice, encode_wire_frame_into_vec, NveWireChannel, NveWireError,
    NveWireFrame, NveWireFrameRef, NveWireHeader, NveWireKind, DEFAULT_MAX_WIRE_FRAME_BYTES,
    MAX_WIRE_FRAME_BYTES, NVE_WIRE_FLAG_DATAGRAM, NVE_WIRE_FLAG_XXH64,
};
use crate::handshake::{
    NveWireHello, NveWireHelloAck, NveWireRejectReason, DEFAULT_WIRE_SCHEMA_VERSION,
};

/// Lifecycle state of a sans-I/O `NveWireClientSession`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NveWireClientState {
    Disconnected,
    Connecting,
    Connected { session_id: u32 },
    Rejected { reason: NveWireRejectReason, detail: String },
    Closed,
}

/// Telemetry counters tracked by [`NveWireClientSession`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NveWireMetrics {
    pub session_id: u32,
    pub frames_received: u64,
    pub keyframes_received: u64,
    pub command_deltas_received: u64,
    pub node_patch_deltas_received: u64,
    pub slot_chunks_received: u64,
    pub crdt_deltas_received: u64,
    pub presence_received: u64,
    pub rpc_frames_received: u64,
    pub events_sent: u64,
    pub wire_bytes_rx: u64,
    pub wire_bytes_tx: u64,
    pub last_sequence: u32,
}

/// Decoded event parameterized over payload ownership (`Vec<u8>` for [`NveWireIngestOutcome`],
/// `&'a [u8]` for zero-copy [`NveWireIngestRef`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NveWireIngestEvent<P> {
    Connected { session_id: u32, server_capabilities: u32 },
    Rejected { reason: NveWireRejectReason, detail: String },
    SceneKeyframe(P),
    CommandDelta(P),
    NodePatchDelta(P),
    SlotChunk(P),
    CrdtDelta(P),
    Presence(P),
    HotPatch(P),
    /// Opaque `Rpc` (request/reply) payload for a framework adapter.
    Rpc(P),
    /// Opaque `Push` (server-push) payload for a framework adapter.
    Push(P),
    Ping,
    Pong,
    Bye,
}

/// Owned event returned from [`NveWireClientSession::ingest_frame_bytes`].
pub type NveWireIngestOutcome = NveWireIngestEvent<Vec<u8>>;

/// Zero-copy borrowed event returned from [`NveWireClientSession::ingest_frame_ref`].
pub type NveWireIngestRef<'a> = NveWireIngestEvent<&'a [u8]>;

/// Sans-I/O client state machine for `NveWireFrame` v2 sessions.
#[derive(Debug)]
pub struct NveWireClientSession {
    bearer_token: String,
    client_name: String,
    schema_version: u16,
    max_frame_bytes: usize,
    state: NveWireClientState,
    metrics: NveWireMetrics,
    next_sequence: u32,
    outbound: VecDeque<Vec<u8>>,
    latest_frame_payload: Vec<u8>,
}

impl NveWireClientSession {
    pub fn new(bearer_token: impl Into<String>, client_name: impl Into<String>) -> Self {
        Self {
            bearer_token: bearer_token.into(),
            client_name: client_name.into(),
            schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
            max_frame_bytes: DEFAULT_MAX_WIRE_FRAME_BYTES,
            state: NveWireClientState::Disconnected,
            metrics: NveWireMetrics::default(),
            next_sequence: 1,
            outbound: VecDeque::new(),
            latest_frame_payload: Vec::new(),
        }
    }

    pub fn with_max_frame_bytes(mut self, max_frame_bytes: usize) -> Self {
        self.max_frame_bytes = max_frame_bytes;
        self
    }

    #[inline]
    pub fn state(&self) -> &NveWireClientState {
        &self.state
    }

    #[inline]
    pub fn is_connected(&self) -> bool {
        matches!(self.state, NveWireClientState::Connected { .. })
    }

    #[inline]
    pub fn session_id(&self) -> Option<u32> {
        match self.state {
            NveWireClientState::Connected { session_id } => Some(session_id),
            _ => None,
        }
    }

    #[inline]
    pub fn metrics(&self) -> NveWireMetrics {
        self.metrics
    }

    #[inline]
    pub fn latest_frame_payload(&self) -> &[u8] {
        &self.latest_frame_payload
    }

    #[inline]
    pub fn pop_outbound(&mut self) -> Option<Vec<u8>> {
        self.outbound.pop_front()
    }

    /// Resets transient connection state (`Disconnected`, clears pending outbound control queue)
    /// while preserving credentials, limits, and cumulative metrics for reconnects.
    pub fn reset_for_reconnect(&mut self) {
        self.state = NveWireClientState::Disconnected;
        self.outbound.clear();
    }

    fn alloc_seq(&mut self) -> u32 {
        let seq = self.next_sequence;
        self.next_sequence = self.next_sequence.wrapping_add(1).max(1);
        seq
    }

    fn build_header(
        &mut self,
        channel: NveWireChannel,
        kind: NveWireKind,
        flags: u8,
        payload_len: usize,
    ) -> Result<NveWireHeader, NveWireError> {
        let len_u32 = u32::try_from(payload_len).map_err(|_| NveWireError::FrameTooLarge {
            len: payload_len,
            max: MAX_WIRE_FRAME_BYTES,
        })?;
        if payload_len > MAX_WIRE_FRAME_BYTES {
            return Err(NveWireError::FrameTooLarge {
                len: payload_len,
                max: MAX_WIRE_FRAME_BYTES,
            });
        }
        Ok(NveWireHeader {
            channel,
            kind,
            flags,
            sequence: self.alloc_seq(),
            payload_len: len_u32,
        })
    }

    /// Builds and enqueues the initial Bearer-token `Hello` frame.
    pub fn build_hello(&mut self) -> Result<Vec<u8>, NveWireError> {
        self.state = NveWireClientState::Connecting;
        let mut hello = NveWireHello::new(self.bearer_token.clone(), self.client_name.clone());
        hello.schema_version = self.schema_version;
        let payload = hello.encode()?;
        let seq = self.alloc_seq();
        let bytes = NveWireFrame::new(NveWireKind::Hello, seq, payload).encode()?;
        self.metrics.wire_bytes_tx += bytes.len() as u64;
        Ok(bytes)
    }

    /// Encodes one upstream `EventBatch` (`EventRing` bytes) frame.
    pub fn encode_event_batch(&mut self, event_ring_bytes: &[u8]) -> Result<Vec<u8>, NveWireError> {
        let seq = self.alloc_seq();
        let bytes = NveWireFrame::new(NveWireKind::EventBatch, seq, event_ring_bytes.to_vec())
            .with_channel(NveWireChannel::InputEvents)
            .encode()?;
        self.metrics.events_sent += 1;
        self.metrics.wire_bytes_tx += bytes.len() as u64;
        Ok(bytes)
    }

    /// Encodes a `StateSync` (`CrdtDelta`) payload into a freshly allocated wire frame.
    pub fn encode_state_sync(
        &mut self,
        sync_payload: &[u8],
        with_xxh64: bool,
    ) -> Result<Vec<u8>, NveWireError> {
        let mut out = Vec::with_capacity(sync_payload.len() + 24);
        let _ = self.encode_state_sync_into(sync_payload, with_xxh64, &mut out)?;
        Ok(out)
    }

    /// Encodes a `StateSync` (`CrdtDelta`) payload into reusable `out` (**0 allocs** when warm).
    pub fn encode_state_sync_into(
        &mut self,
        sync_payload: &[u8],
        with_xxh64: bool,
        out: &mut Vec<u8>,
    ) -> Result<usize, NveWireError> {
        let flags = if with_xxh64 { NVE_WIRE_FLAG_XXH64 } else { 0 };
        let header = self.build_header(
            NveWireChannel::StateSync,
            NveWireKind::CrdtDelta,
            flags,
            sync_payload.len(),
        )?;
        let written = encode_wire_frame_into_vec(header, sync_payload, out)?;
        self.metrics.wire_bytes_tx += written as u64;
        Ok(written)
    }

    /// Encodes a low-latency RFC 9221 `Presence` datagram frame (no outer `XXH64` trailer).
    pub fn encode_presence_datagram(
        &mut self,
        presence_payload: &[u8],
    ) -> Result<Vec<u8>, NveWireError> {
        let mut out = Vec::with_capacity(presence_payload.len() + 16);
        let header = self.build_header(
            NveWireChannel::Presence,
            NveWireKind::Presence,
            NVE_WIRE_FLAG_DATAGRAM,
            presence_payload.len(),
        )?;
        let written = encode_wire_frame_into_vec(header, presence_payload, &mut out)?;
        self.metrics.wire_bytes_tx += written as u64;
        Ok(out)
    }

    /// Encodes a low-latency RFC 9221 `Presence` datagram directly into caller-owned `dst`
    /// (**0 heap allocations**).
    pub fn encode_presence_datagram_into(
        &mut self,
        presence_payload: &[u8],
        dst: &mut [u8],
    ) -> Result<usize, NveWireError> {
        let header = self.build_header(
            NveWireChannel::Presence,
            NveWireKind::Presence,
            NVE_WIRE_FLAG_DATAGRAM,
            presence_payload.len(),
        )?;
        let written = encode_wire_frame_into_slice(header, presence_payload, dst)?;
        self.metrics.wire_bytes_tx += written as u64;
        Ok(written)
    }

    /// Encodes a reliable `Presence` frame (`BatchSnapshot` / `PeerLeft`) with `XXH64` integrity.
    pub fn encode_presence_reliable(
        &mut self,
        presence_payload: &[u8],
    ) -> Result<Vec<u8>, NveWireError> {
        let mut out = Vec::with_capacity(presence_payload.len() + 24);
        let header = self.build_header(
            NveWireChannel::Presence,
            NveWireKind::Presence,
            NVE_WIRE_FLAG_XXH64,
            presence_payload.len(),
        )?;
        let written = encode_wire_frame_into_vec(header, presence_payload, &mut out)?;
        self.metrics.wire_bytes_tx += written as u64;
        Ok(out)
    }

    /// Encodes a reliable `Presence` frame directly into caller-owned `dst` (**0 heap allocs**).
    pub fn encode_presence_reliable_into(
        &mut self,
        presence_payload: &[u8],
        dst: &mut [u8],
    ) -> Result<usize, NveWireError> {
        let header = self.build_header(
            NveWireChannel::Presence,
            NveWireKind::Presence,
            NVE_WIRE_FLAG_XXH64,
            presence_payload.len(),
        )?;
        let written = encode_wire_frame_into_slice(header, presence_payload, dst)?;
        self.metrics.wire_bytes_tx += written as u64;
        Ok(written)
    }

    /// Encodes a control-channel `Ping` heartbeat frame directly into `dst` (**0 heap allocs**).
    pub fn build_ping_into(
        &mut self,
        payload: &[u8],
        dst: &mut [u8],
    ) -> Result<usize, NveWireError> {
        let header = self.build_header(
            NveWireChannel::Control,
            NveWireKind::Ping,
            NVE_WIRE_FLAG_XXH64,
            payload.len(),
        )?;
        let written = encode_wire_frame_into_slice(header, payload, dst)?;
        self.metrics.wire_bytes_tx += written as u64;
        Ok(written)
    }

    /// Encodes a control-channel `Ping` heartbeat frame.
    pub fn build_ping(&mut self, payload: &[u8]) -> Result<Vec<u8>, NveWireError> {
        let mut out = Vec::with_capacity(payload.len() + 24);
        let header = self.build_header(
            NveWireChannel::Control,
            NveWireKind::Ping,
            NVE_WIRE_FLAG_XXH64,
            payload.len(),
        )?;
        let written = encode_wire_frame_into_vec(header, payload, &mut out)?;
        self.metrics.wire_bytes_tx += written as u64;
        Ok(out)
    }

    /// Encodes a `KeyframeRequest` control frame.
    pub fn build_keyframe_request(&mut self) -> Result<Vec<u8>, NveWireError> {
        let seq = self.alloc_seq();
        let bytes = NveWireFrame::new(NveWireKind::KeyframeRequest, seq, Vec::new()).encode()?;
        self.metrics.wire_bytes_tx += bytes.len() as u64;
        Ok(bytes)
    }

    /// Encodes a graceful `Bye` control frame and transitions to `Closed`.
    pub fn build_bye(&mut self) -> Result<Vec<u8>, NveWireError> {
        self.state = NveWireClientState::Closed;
        let seq = self.alloc_seq();
        let bytes = NveWireFrame::new(NveWireKind::Bye, seq, Vec::new()).encode()?;
        self.metrics.wire_bytes_tx += bytes.len() as u64;
        Ok(bytes)
    }

    fn ingest_frame_with<'a, P>(
        &mut self,
        bytes: &'a [u8],
        cache_latest_scene: bool,
        map_payload: impl FnOnce(&'a [u8]) -> P,
    ) -> Result<NveWireIngestEvent<P>, NveWireError> {
        let frame = NveWireFrameRef::decode(bytes, self.max_frame_bytes)?;
        self.metrics.wire_bytes_rx += bytes.len() as u64;
        self.metrics.last_sequence = frame.header.sequence;

        match frame.header.kind {
            NveWireKind::HelloAck => {
                let ack = NveWireHelloAck::decode(frame.payload)?;
                if ack.schema_version != self.schema_version {
                    return Err(NveWireError::InvalidPayload(
                        "HelloAck schema_version mismatch",
                    ));
                }
                if ack.session_id == 0 {
                    return Err(NveWireError::InvalidPayload(
                        "HelloAck session_id must be non-zero",
                    ));
                }
                self.state = NveWireClientState::Connected {
                    session_id: ack.session_id,
                };
                self.metrics.session_id = ack.session_id;
                Ok(NveWireIngestEvent::Connected {
                    session_id: ack.session_id,
                    server_capabilities: ack.server_capabilities,
                })
            }
            NveWireKind::Reject => {
                let (reason, detail) = NveWireRejectReason::decode(frame.payload)?;
                self.state = NveWireClientState::Rejected {
                    reason,
                    detail: detail.clone(),
                };
                Ok(NveWireIngestEvent::Rejected { reason, detail })
            }
            NveWireKind::SceneKeyframe => {
                self.metrics.frames_received += 1;
                self.metrics.keyframes_received += 1;
                if cache_latest_scene {
                    self.latest_frame_payload.clear();
                    self.latest_frame_payload.extend_from_slice(frame.payload);
                }
                Ok(NveWireIngestEvent::SceneKeyframe(map_payload(frame.payload)))
            }
            NveWireKind::CommandDelta => {
                self.metrics.frames_received += 1;
                self.metrics.command_deltas_received += 1;
                if cache_latest_scene {
                    self.latest_frame_payload.clear();
                    self.latest_frame_payload.extend_from_slice(frame.payload);
                }
                Ok(NveWireIngestEvent::CommandDelta(map_payload(frame.payload)))
            }
            NveWireKind::NodePatchDelta => {
                self.metrics.frames_received += 1;
                self.metrics.node_patch_deltas_received += 1;
                Ok(NveWireIngestEvent::NodePatchDelta(map_payload(
                    frame.payload,
                )))
            }
            NveWireKind::SlotChunk => {
                self.metrics.slot_chunks_received += 1;
                Ok(NveWireIngestEvent::SlotChunk(map_payload(frame.payload)))
            }
            NveWireKind::CrdtDelta => {
                self.metrics.crdt_deltas_received += 1;
                Ok(NveWireIngestEvent::CrdtDelta(map_payload(frame.payload)))
            }
            NveWireKind::Presence => {
                self.metrics.presence_received += 1;
                Ok(NveWireIngestEvent::Presence(map_payload(frame.payload)))
            }
            NveWireKind::HotPatch => Ok(NveWireIngestEvent::HotPatch(map_payload(frame.payload))),
            NveWireKind::Rpc => {
                self.metrics.rpc_frames_received += 1;
                Ok(NveWireIngestEvent::Rpc(map_payload(frame.payload)))
            }
            NveWireKind::Push => {
                self.metrics.rpc_frames_received += 1;
                Ok(NveWireIngestEvent::Push(map_payload(frame.payload)))
            }
            NveWireKind::Ping => {
                let seq = self.alloc_seq();
                let pong =
                    NveWireFrame::new(NveWireKind::Pong, seq, frame.payload.to_vec()).encode()?;
                self.metrics.wire_bytes_tx += pong.len() as u64;
                self.outbound.push_back(pong);
                Ok(NveWireIngestEvent::Ping)
            }
            NveWireKind::Pong => Ok(NveWireIngestEvent::Pong),
            NveWireKind::Bye => {
                self.state = NveWireClientState::Closed;
                Ok(NveWireIngestEvent::Bye)
            }
            NveWireKind::Hello | NveWireKind::EventBatch | NveWireKind::KeyframeRequest => {
                Err(NveWireError::InvalidPayload(
                    "client received server-bound frame kind",
                ))
            }
        }
    }

    /// Processes one incoming `NveWireFrame` v2 binary message with zero payload copies for
    /// `Presence`, `CrdtDelta`, `Pong`, `Bye`, `Rpc`, `Push`, `SlotChunk`, `NodePatchDelta`, and
    /// `HotPatch`.
    pub fn ingest_frame_ref<'a>(
        &mut self,
        bytes: &'a [u8],
    ) -> Result<NveWireIngestRef<'a>, NveWireError> {
        self.ingest_frame_with(bytes, false, |p| p)
    }

    /// Processes one incoming `NveWireFrame` v2 binary message into an owned [`NveWireIngestOutcome`].
    pub fn ingest_frame_bytes(
        &mut self,
        bytes: &[u8],
    ) -> Result<NveWireIngestOutcome, NveWireError> {
        self.ingest_frame_with(bytes, true, <[u8]>::to_vec)
    }
}
