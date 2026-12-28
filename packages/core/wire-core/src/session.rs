//! Sans-I/O `NvWireFrame` v2 client state machine shared by `hosts/web-shell` (WASM),
//! `nativeview-wire` C ABI, and protocol tests.

use std::collections::VecDeque;

use nativeview_abi::{ByteLen, DispatchResult};

use crate::dispatch_outcome::decode_dispatch_outcome_payload;
use crate::frame::{
    encode_wire_frame_into_slice, encode_wire_frame_into_vec, NvWireChannel, NvWireError,
    NvWireFrame, NvWireFrameRef, NvWireHeader, NvWireKind, DEFAULT_MAX_WIRE_FRAME_BYTES,
    MAX_WIRE_FRAME_BYTES, NV_WIRE_FLAG_DATAGRAM, NV_WIRE_FLAG_XXH64,
};
use crate::handshake::{
    NvWireHello, NvWireHelloAck, NvWireRejectReason, DEFAULT_WIRE_SCHEMA_VERSION,
};

/// Lifecycle state of a sans-I/O `NvWireClientSession`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NvWireClientState {
    /// Idle before [`NvWireClientSession::build_hello`] or after reconnect reset.
    Disconnected,
    /// `Hello` has been emitted and the session is awaiting `HelloAck` or `Reject`.
    Connecting,
    /// Handshake succeeded with a server-assigned session ID.
    Connected {
        /// Non-zero session ID assigned by the server in `HelloAck`.
        session_id: u32,
    },
    /// Server rejected the handshake.
    Rejected {
        /// Structured rejection reason code.
        reason: NvWireRejectReason,
        /// Human-readable server diagnostic message.
        detail: String,
    },
    /// Session was closed gracefully via `Bye`.
    Closed,
}

/// Typed `NvWireFrame` session identifier assigned by the server in `HelloAck`.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WireSessionId(pub u32);

impl PartialEq<u32> for WireSessionId {
    #[inline]
    fn eq(&self, other: &u32) -> bool {
        self.0 == *other
    }
}

/// Telemetry counters tracked by [`NvWireClientSession`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NvWireMetrics {
    /// Active server-assigned session ID (`0` before handshake completes).
    pub session_id: WireSessionId,
    /// Total UI scene frames received (`keyframes_received + command_deltas_received`).
    pub frames_received: u64,
    /// Number of full `SceneKeyframe` frames received.
    pub keyframes_received: u64,
    /// Number of incremental `CommandDelta` frames received.
    pub command_deltas_received: u64,
    /// Number of `CrdtDelta` state-sync frames received.
    pub crdt_deltas_received: u64,
    /// Number of ephemeral `Presence` frames received.
    pub presence_received: u64,
    /// Number of `Rpc` and `Push` frames received.
    pub rpc_frames_received: u64,
    /// Number of upstream `EventBatch` frames encoded.
    pub events_sent: u64,
    /// Cumulative inbound wire bytes processed.
    pub wire_bytes_rx: u64,
    /// Cumulative outbound wire bytes encoded.
    pub wire_bytes_tx: u64,
    /// Sequence number of the most recently ingested inbound frame.
    pub last_sequence: u32,
}

/// Decoded event parameterized over payload ownership (`Vec<u8>` for [`NvWireIngestOutcome`],
/// `&'a [u8]` for zero-copy [`NvWireIngestRef`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NvWireIngestEvent<P> {
    /// Handshake succeeded (`HelloAck`).
    Connected {
        /// Non-zero session ID assigned by the server.
        session_id: u32,
        /// Negotiated server capability flags (`NV_WIRE_CAP_*`).
        server_capabilities: u32,
    },
    /// Handshake was rejected by the server (`Reject`).
    Rejected {
        /// Structured rejection reason code.
        reason: NvWireRejectReason,
        /// Human-readable server diagnostic message.
        detail: String,
    },
    /// Complete `NV02` scene keyframe payload.
    SceneKeyframe(P),
    /// Incremental `NV02` command delta payload.
    CommandDelta(P),
    /// Binary CRDT synchronization delta payload.
    CrdtDelta(P),
    /// Ephemeral peer presence / cursor payload.
    Presence(P),
    /// Tier-1 live hot-reload patch payload.
    HotPatch(P),
    /// Opaque `Rpc` (request/reply) payload for a framework adapter.
    Rpc(P),
    /// Opaque `Push` (server-push) payload for a framework adapter.
    Push(P),
    /// Server-to-client dispatch outcome for a prior upstream `EventBatch`.
    DispatchOutcome {
        /// Wire sequence number of the `EventBatch` this outcome describes.
        event_sequence: u32,
        /// App dispatch flags (`CLOSE_REQUEST`, `UNCONSUMED_KEY`, `KEY_DEFAULT_PREVENTED`).
        outcome: DispatchResult,
    },
    /// Inbound `Ping` (a matching `Pong` frame is queued in [`NvWireClientSession::pop_outbound`]).
    Ping,
    /// Inbound `Pong` heartbeat reply.
    Pong,
    /// Graceful remote shutdown (`Bye`).
    Bye,
}

/// Owned event returned from [`NvWireClientSession::ingest_frame_bytes`].
pub type NvWireIngestOutcome = NvWireIngestEvent<Vec<u8>>;

/// Zero-copy borrowed event returned from [`NvWireClientSession::ingest_frame_ref`].
pub type NvWireIngestRef<'a> = NvWireIngestEvent<&'a [u8]>;

/// Sans-I/O client state machine for `NvWireFrame` v2 sessions.
#[derive(Debug)]
pub struct NvWireClientSession {
    bearer_token: String,
    client_name: String,
    schema_version: u16,
    max_frame_bytes: usize,
    state: NvWireClientState,
    metrics: NvWireMetrics,
    next_sequence: u32,
    outbound: VecDeque<Vec<u8>>,
    reusable_outbound: Option<Vec<u8>>,
}

impl NvWireClientSession {
    /// Creates a new disconnected client session using `bearer_token` and `client_name`.
    pub fn new(bearer_token: impl Into<String>, client_name: impl Into<String>) -> Self {
        Self {
            bearer_token: bearer_token.into(),
            client_name: client_name.into(),
            schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
            max_frame_bytes: DEFAULT_MAX_WIRE_FRAME_BYTES,
            state: NvWireClientState::Disconnected,
            metrics: NvWireMetrics::default(),
            next_sequence: 1,
            outbound: VecDeque::new(),
            reusable_outbound: None,
        }
    }

    /// Overrides the maximum accepted inbound frame payload size in bytes.
    pub fn with_max_frame_bytes(mut self, max_frame_bytes: usize) -> Self {
        self.max_frame_bytes = max_frame_bytes;
        self
    }

    /// Returns the current lifecycle state of this session.
    #[inline]
    pub fn state(&self) -> &NvWireClientState {
        &self.state
    }

    /// Returns `true` when the handshake has completed and the session is connected.
    #[inline]
    pub fn is_connected(&self) -> bool {
        matches!(self.state, NvWireClientState::Connected { .. })
    }

    /// Returns the server-assigned session ID when connected, else `None`.
    #[inline]
    pub fn session_id(&self) -> Option<u32> {
        match self.state {
            NvWireClientState::Connected { session_id } => Some(session_id),
            _ => None,
        }
    }

    /// Returns a snapshot of cumulative session telemetry counters.
    #[inline]
    pub fn metrics(&self) -> NvWireMetrics {
        self.metrics
    }

    /// Pops the next automatically generated outbound control frame (e.g. `Pong`), if any.
    #[inline]
    pub fn pop_outbound(&mut self) -> Option<Vec<u8>> {
        self.outbound.pop_front()
    }

    /// Returns a previously popped outbound buffer to this session's single-slot recycle cache so
    /// subsequent `Ping` → `Pong` replies perform 0 heap allocations in steady state.
    #[inline]
    pub fn recycle_outbound(&mut self, mut buf: Vec<u8>) {
        buf.clear();
        if self.reusable_outbound.is_none() {
            self.reusable_outbound = Some(buf);
        }
    }

    /// Drains all queued outbound control frames (e.g. `Pong`), invoking `f` with each encoded
    /// wire slice and recycling buffer capacity for 0-alloc steady-state `Ping` → `Pong` cycles.
    #[inline]
    pub fn drain_outbound(&mut self, mut f: impl FnMut(&[u8])) -> usize {
        let mut count = 0usize;
        while let Some(buf) = self.outbound.pop_front() {
            f(&buf);
            self.recycle_outbound(buf);
            count += 1;
        }
        count
    }

    /// Updates the bearer token sent in subsequent `Hello` handshakes without resetting live
    /// session state or metrics.
    #[inline]
    pub fn set_bearer_token(&mut self, bearer_token: impl Into<String>) {
        self.bearer_token = bearer_token.into();
    }

    /// Resets transient connection state (`Disconnected`, clears pending outbound control queue)
    /// while preserving credentials, limits, and cumulative metrics for reconnects.
    pub fn reset_for_reconnect(&mut self) {
        self.state = NvWireClientState::Disconnected;
        self.outbound.clear();
    }

    fn alloc_seq(&mut self) -> u32 {
        let seq = self.next_sequence;
        self.next_sequence = self.next_sequence.wrapping_add(1).max(1);
        seq
    }

    fn build_header(
        &mut self,
        channel: NvWireChannel,
        kind: NvWireKind,
        flags: u8,
        payload_len: usize,
    ) -> Result<NvWireHeader, NvWireError> {
        let len_u32 = u32::try_from(payload_len).map_err(|_| NvWireError::FrameTooLarge {
            len: payload_len,
            max: MAX_WIRE_FRAME_BYTES,
        })?;
        if payload_len > MAX_WIRE_FRAME_BYTES {
            return Err(NvWireError::FrameTooLarge {
                len: payload_len,
                max: MAX_WIRE_FRAME_BYTES,
            });
        }
        Ok(NvWireHeader {
            channel,
            kind,
            flags,
            sequence: self.alloc_seq(),
            payload_len: ByteLen(len_u32),
        })
    }

    /// Builds and enqueues the initial Bearer-token `Hello` frame.
    pub fn build_hello(&mut self) -> Result<Vec<u8>, NvWireError> {
        self.state = NvWireClientState::Connecting;
        let mut hello = NvWireHello::new(self.bearer_token.clone(), self.client_name.clone());
        hello.schema_version = self.schema_version;
        let payload = hello.encode()?;
        let seq = self.alloc_seq();
        let bytes = NvWireFrame::new(NvWireKind::Hello, seq, payload).encode()?;
        self.metrics.wire_bytes_tx += bytes.len() as u64;
        Ok(bytes)
    }

    /// Encodes one upstream `EventBatch` (`EventRing` bytes) frame into reusable `out` (**0 allocs**
    /// when `out` already has sufficient capacity).
    pub fn encode_event_batch_into(
        &mut self,
        event_ring_bytes: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<usize, NvWireError> {
        let header = self.build_header(
            NvWireChannel::InputEvents,
            NvWireKind::EventBatch,
            NV_WIRE_FLAG_XXH64,
            event_ring_bytes.len(),
        )?;
        let written = encode_wire_frame_into_vec(header, event_ring_bytes, out)?;
        self.metrics.events_sent += 1;
        self.metrics.wire_bytes_tx += written as u64;
        Ok(written)
    }

    /// Encodes one upstream `EventBatch` (`EventRing` bytes) frame directly from `event_ring_bytes`
    /// (1 allocation, 0 intermediate `Vec<u8>` copies).
    pub fn encode_event_batch(&mut self, event_ring_bytes: &[u8]) -> Result<Vec<u8>, NvWireError> {
        let header = self.build_header(
            NvWireChannel::InputEvents,
            NvWireKind::EventBatch,
            NV_WIRE_FLAG_XXH64,
            event_ring_bytes.len(),
        )?;
        let mut out = Vec::with_capacity(header.total_wire_len());
        let written = encode_wire_frame_into_vec(header, event_ring_bytes, &mut out)?;
        self.metrics.events_sent += 1;
        self.metrics.wire_bytes_tx += written as u64;
        Ok(out)
    }

    /// Encodes one upstream [`NvWireKind::HostEvents`] frame into reusable `out` (**0 allocs** when
    /// `out` already has sufficient capacity).
    pub fn encode_host_events_into(
        &mut self,
        host_event_batch: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<usize, NvWireError> {
        let header = self.build_header(
            NvWireChannel::Control,
            NvWireKind::HostEvents,
            NV_WIRE_FLAG_XXH64,
            host_event_batch.len(),
        )?;
        let written = encode_wire_frame_into_vec(header, host_event_batch, out)?;
        self.metrics.wire_bytes_tx += written as u64;
        Ok(written)
    }

    /// Encodes one upstream [`NvWireKind::HostEvents`] frame carrying the window state batch
    /// (`NvHostEventBatch`) the client's rendering host reported (1 allocation, 0 intermediate copies).
    pub fn encode_host_events(&mut self, host_event_batch: &[u8]) -> Result<Vec<u8>, NvWireError> {
        let header = self.build_header(
            NvWireChannel::Control,
            NvWireKind::HostEvents,
            NV_WIRE_FLAG_XXH64,
            host_event_batch.len(),
        )?;
        let mut out = Vec::with_capacity(header.total_wire_len());
        let written = encode_wire_frame_into_vec(header, host_event_batch, &mut out)?;
        self.metrics.wire_bytes_tx += written as u64;
        Ok(out)
    }

    /// Encodes a `StateSync` (`CrdtDelta`) payload into a freshly allocated wire frame.
    pub fn encode_state_sync(
        &mut self,
        sync_payload: &[u8],
        with_xxh64: bool,
    ) -> Result<Vec<u8>, NvWireError> {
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
    ) -> Result<usize, NvWireError> {
        let flags = if with_xxh64 { NV_WIRE_FLAG_XXH64 } else { 0 };
        let header = self.build_header(
            NvWireChannel::StateSync,
            NvWireKind::CrdtDelta,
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
    ) -> Result<Vec<u8>, NvWireError> {
        let mut out = Vec::with_capacity(presence_payload.len() + 16);
        let header = self.build_header(
            NvWireChannel::Presence,
            NvWireKind::Presence,
            NV_WIRE_FLAG_DATAGRAM,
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
    ) -> Result<usize, NvWireError> {
        let header = self.build_header(
            NvWireChannel::Presence,
            NvWireKind::Presence,
            NV_WIRE_FLAG_DATAGRAM,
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
    ) -> Result<Vec<u8>, NvWireError> {
        let mut out = Vec::with_capacity(presence_payload.len() + 24);
        let header = self.build_header(
            NvWireChannel::Presence,
            NvWireKind::Presence,
            NV_WIRE_FLAG_XXH64,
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
    ) -> Result<usize, NvWireError> {
        let header = self.build_header(
            NvWireChannel::Presence,
            NvWireKind::Presence,
            NV_WIRE_FLAG_XXH64,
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
    ) -> Result<usize, NvWireError> {
        let header = self.build_header(
            NvWireChannel::Control,
            NvWireKind::Ping,
            NV_WIRE_FLAG_XXH64,
            payload.len(),
        )?;
        let written = encode_wire_frame_into_slice(header, payload, dst)?;
        self.metrics.wire_bytes_tx += written as u64;
        Ok(written)
    }

    /// Encodes a control-channel `Ping` heartbeat frame.
    pub fn build_ping(&mut self, payload: &[u8]) -> Result<Vec<u8>, NvWireError> {
        let mut out = Vec::with_capacity(payload.len() + 24);
        let header = self.build_header(
            NvWireChannel::Control,
            NvWireKind::Ping,
            NV_WIRE_FLAG_XXH64,
            payload.len(),
        )?;
        let written = encode_wire_frame_into_vec(header, payload, &mut out)?;
        self.metrics.wire_bytes_tx += written as u64;
        Ok(out)
    }

    /// Encodes a `KeyframeRequest` control frame.
    pub fn build_keyframe_request(&mut self) -> Result<Vec<u8>, NvWireError> {
        let seq = self.alloc_seq();
        let bytes = NvWireFrame::new(NvWireKind::KeyframeRequest, seq, Vec::new()).encode()?;
        self.metrics.wire_bytes_tx += bytes.len() as u64;
        Ok(bytes)
    }

    /// Encodes a `FrameAck` control frame into `out` (reusing its capacity, 0 allocs in steady state).
    pub fn build_frame_ack_into(
        &mut self,
        acked_sequence: u32,
        status: u8,
        out: &mut Vec<u8>,
    ) -> Result<usize, NvWireError> {
        let seq = self.alloc_seq();
        let bytes = crate::frame::encode_frame_ack_frame(seq, acked_sequence, status)?;
        out.clear();
        out.extend_from_slice(&bytes);
        self.metrics.wire_bytes_tx += bytes.len() as u64;
        Ok(bytes.len())
    }

    /// Encodes a `FrameAck` control frame acknowledging `acked_sequence` with `status`.
    pub fn build_frame_ack(
        &mut self,
        acked_sequence: u32,
        status: u8,
    ) -> Result<Vec<u8>, NvWireError> {
        let mut out = Vec::with_capacity(crate::frame::FRAME_ACK_WIRE_LEN);
        self.build_frame_ack_into(acked_sequence, status, &mut out)?;
        Ok(out)
    }

    /// Encodes a graceful `Bye` control frame and transitions to `Closed`.
    pub fn build_bye(&mut self) -> Result<Vec<u8>, NvWireError> {
        self.state = NvWireClientState::Closed;
        let seq = self.alloc_seq();
        let bytes = NvWireFrame::new(NvWireKind::Bye, seq, Vec::new()).encode()?;
        self.metrics.wire_bytes_tx += bytes.len() as u64;
        Ok(bytes)
    }

    fn ingest_frame_with<'a, P>(
        &mut self,
        bytes: &'a [u8],
        map_payload: impl FnOnce(&'a [u8]) -> P,
    ) -> Result<NvWireIngestEvent<P>, NvWireError> {
        let frame = NvWireFrameRef::decode(bytes, self.max_frame_bytes)?;
        self.metrics.wire_bytes_rx += bytes.len() as u64;
        self.metrics.last_sequence = frame.header.sequence;

        match frame.header.kind {
            NvWireKind::HelloAck => {
                let ack = NvWireHelloAck::decode(frame.payload)?;
                if ack.schema_version != self.schema_version {
                    return Err(NvWireError::InvalidPayload(
                        "HelloAck schema_version mismatch",
                    ));
                }
                if ack.session_id == 0 {
                    return Err(NvWireError::InvalidPayload(
                        "HelloAck session_id must be non-zero",
                    ));
                }
                self.state = NvWireClientState::Connected {
                    session_id: ack.session_id.0,
                };
                self.metrics.session_id = ack.session_id;
                Ok(NvWireIngestEvent::Connected {
                    session_id: ack.session_id.0,
                    server_capabilities: ack.server_capabilities,
                })
            }
            NvWireKind::Reject => {
                let (reason, detail) = NvWireRejectReason::decode(frame.payload)?;
                self.state = NvWireClientState::Rejected {
                    reason,
                    detail: detail.clone(),
                };
                Ok(NvWireIngestEvent::Rejected { reason, detail })
            }
            NvWireKind::SceneKeyframe => {
                self.metrics.frames_received += 1;
                self.metrics.keyframes_received += 1;
                Ok(NvWireIngestEvent::SceneKeyframe(map_payload(frame.payload)))
            }
            NvWireKind::CommandDelta => {
                self.metrics.frames_received += 1;
                self.metrics.command_deltas_received += 1;
                Ok(NvWireIngestEvent::CommandDelta(map_payload(frame.payload)))
            }
            NvWireKind::CrdtDelta => {
                self.metrics.crdt_deltas_received += 1;
                Ok(NvWireIngestEvent::CrdtDelta(map_payload(frame.payload)))
            }
            NvWireKind::Presence => {
                self.metrics.presence_received += 1;
                Ok(NvWireIngestEvent::Presence(map_payload(frame.payload)))
            }
            NvWireKind::HotPatch => Ok(NvWireIngestEvent::HotPatch(map_payload(frame.payload))),
            NvWireKind::Rpc => {
                self.metrics.rpc_frames_received += 1;
                Ok(NvWireIngestEvent::Rpc(map_payload(frame.payload)))
            }
            NvWireKind::Push => {
                self.metrics.rpc_frames_received += 1;
                Ok(NvWireIngestEvent::Push(map_payload(frame.payload)))
            }
            NvWireKind::DispatchOutcome => {
                let (event_sequence, outcome) = decode_dispatch_outcome_payload(frame.payload)?;
                Ok(NvWireIngestEvent::DispatchOutcome {
                    event_sequence,
                    outcome,
                })
            }
            NvWireKind::Ping => {
                let header = self.build_header(
                    NvWireChannel::Control,
                    NvWireKind::Pong,
                    NV_WIRE_FLAG_XXH64,
                    frame.payload.len(),
                )?;
                let mut pong = self
                    .reusable_outbound
                    .take()
                    .unwrap_or_else(|| Vec::with_capacity(header.total_wire_len()));
                let written = encode_wire_frame_into_vec(header, frame.payload, &mut pong)?;
                self.metrics.wire_bytes_tx += written as u64;
                self.outbound.push_back(pong);
                Ok(NvWireIngestEvent::Ping)
            }
            NvWireKind::Pong => Ok(NvWireIngestEvent::Pong),
            NvWireKind::Bye => {
                self.state = NvWireClientState::Closed;
                Ok(NvWireIngestEvent::Bye)
            }
            NvWireKind::Hello
            | NvWireKind::EventBatch
            | NvWireKind::KeyframeRequest
            | NvWireKind::FrameAck
            | NvWireKind::HostEvents => {
                Err(NvWireError::InvalidPayload(
                    "client received server-bound frame kind",
                ))
            }
        }
    }

    /// Processes one incoming `NvWireFrame` v2 binary message with zero payload copies.
    pub fn ingest_frame_ref<'a>(
        &mut self,
        bytes: &'a [u8],
    ) -> Result<NvWireIngestRef<'a>, NvWireError> {
        self.ingest_frame_with(bytes, |p| p)
    }

    /// Processes one incoming `NvWireFrame` v2 binary message into an owned [`NvWireIngestOutcome`].
    pub fn ingest_frame_bytes(
        &mut self,
        bytes: &[u8],
    ) -> Result<NvWireIngestOutcome, NvWireError> {
        self.ingest_frame_with(bytes, <[u8]>::to_vec)
    }
}
