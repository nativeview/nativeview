//! Target-independent sans-I/O [`WebSyncDriver`] state machine driving `NvWireHello` handshake,
//! `SyncFrame` / `PresenceFrame` mux/demux over `NvWireFrame` v2 (reliable stream + RFC 9221
//! datagrams), exponential-jitter reconnects, Ping/Pong heartbeats, 20–30 Hz presence ticks,
//! `visibilitychange` / `pagehide` clean teardown, and zero-alloc steady-state presence paths.

mod lifecycle;

pub use lifecycle::RoomDriverAdapter;

use nativeview_sync::{
    PeerId, PresenceOp, RoomStatus, SyncBody, SyncClient, SyncFrame, PRESENCE_SINGLE_UPDATE_BUF_LEN,
};
use nativeview_wire_core::{
    NvWireChannel, NvWireClientSession, NvWireError, NvWireHeader, NvWireIngestRef,
    NvWireKind, NvWireRejectReason, NV_WIRE_CAP_DATAGRAMS, NV_WIRE_HEADER_SIZE,
    NV_WIRE_TRAILER_SIZE,
};

use crate::config::{
    ActiveTransportKind, BrowserCapabilities, ReconnectBackoff, WebSyncConfig, WebSyncError,
};

/// Stack buffer size sufficient for any single-peer `PresenceFrame` wrapped in `NvWireFrame` v2
/// (16B header + 296B max single presence + 8B optional XXH64 trailer = 320B).
pub const PRESENCE_WIRE_BUF_LEN: usize =
    NV_WIRE_HEADER_SIZE + PRESENCE_SINGLE_UPDATE_BUF_LEN + NV_WIRE_TRAILER_SIZE;

/// Lifecycle phase of [`WebSyncDriver`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverPhase {
    /// Idle or manually paused offline with no active transport.
    Disconnected,
    /// Opening the selected underlying browser transport.
    Connecting {
        /// Transport currently being dialed.
        transport: ActiveTransportKind,
    },
    /// Transport is open; waiting for the server's `HelloAck` or `Reject`.
    Handshaking {
        /// Active transport carrying the handshake.
        transport: ActiveTransportKind,
    },
    /// Wire handshake completed and room synchronization is active.
    Ready {
        /// Active transport carrying sync and presence traffic.
        transport: ActiveTransportKind,
        /// `true` when unreliable RFC 9221 presence datagrams were negotiated.
        datagrams_enabled: bool,
    },
    /// Waiting for exponential-jitter reconnect backoff before dialing again.
    Reconnecting {
        /// Monotonic timestamp (ms) at which the next dial attempt is due.
        retry_at_ms: u64,
    },
    /// Permanently closed (e.g. after `pagehide` or server handshake rejection).
    Closed,
}

/// Outbound I/O command emitted by [`WebSyncDriver::tick`], `on_visibility_change`, or `on_pagehide`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverAction<'a> {
    /// Dial the indicated browser transport.
    Connect(ActiveTransportKind),
    /// Transmit a complete wire frame over the reliable stream/WebSocket.
    SendReliable(&'a [u8]),
    /// Transmit a presence wire frame over the unreliable WebTransport datagram lane.
    SendDatagram(&'a [u8]),
    /// Close the currently open transport handle.
    CloseTransport,
}

/// Outcome of ingesting one reliable or datagram wire frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverIngestResult {
    /// Server accepted `NvWireHello` and established a session.
    HandshakeComplete {
        /// Server-assigned wire session identifier.
        session_id: u32,
        /// Negotiated server capability bitmask.
        server_capabilities: u32,
        /// Whether unreliable presence datagrams are enabled for this session.
        datagrams_enabled: bool,
    },
    /// Server rejected `NvWireHello`; the driver transitioned to [`DriverPhase::Closed`].
    HandshakeRejected {
        /// Machine-readable wire rejection code.
        reason: NvWireRejectReason,
        /// Human-readable rejection detail string.
        detail: String,
    },
    /// A `StateSync` `SyncFrame` was decoded and applied to [`SyncClient`].
    SyncApplied,
    /// A `PresenceFrame` was decoded and applied (`usize` entries ingested).
    PresenceApplied(usize),
    /// Server keepalive `Ping` received (a `Pong` reply is queued for drain).
    ControlPing,
    /// Server keepalive `Pong` received, clearing the pending heartbeat deadline.
    ControlPong,
    /// Server sent `Bye` and the driver scheduled reconnect.
    ServerBye,
    /// Non-sync frame (e.g. `SceneKeyframe`, `CommandDelta`, `Rpc`, `Push`) sharing the wire.
    PassThrough {
        /// Wire frame kind passed through to another subsystem.
        kind: NvWireKind,
        /// Payload byte length of the pass-through frame.
        payload_len: usize,
    },
}

/// Sans-I/O protocol driver coordinating [`NvWireClientSession`] and [`SyncClient`].
pub struct WebSyncDriver {
    config: WebSyncConfig,
    caps: BrowserCapabilities,
    wire: NvWireClientSession,
    backoff: ReconnectBackoff,
    phase: DriverPhase,
    server_capabilities: u32,
    ever_connected: bool,
    pipelined_join_sent: bool,
    webtransport_failed: bool,
    transport_datagrams: bool,
    page_hidden: bool,
    connect_started_ms: Option<u64>,
    last_rx_ms: u64,
    last_ping_sent_ms: Option<u64>,
    last_presence_sweep_ms: u64,
    presence_payload_buf: [u8; PRESENCE_SINGLE_UPDATE_BUF_LEN],
    presence_wire_buf: [u8; PRESENCE_WIRE_BUF_LEN],
    sync_payload_buf: Vec<u8>,
    sync_wire_buf: Vec<u8>,
    expired_peers_buf: Vec<PeerId>,
}

impl WebSyncDriver {
    /// Creates a new sans-I/O [`WebSyncDriver`] in [`DriverPhase::Disconnected`].
    pub fn new(config: WebSyncConfig, caps: BrowserCapabilities) -> Self {
        let wire = NvWireClientSession::new(
            config.hello_bearer_token().to_owned(),
            config.client_name.clone(),
        )
        .with_max_frame_bytes(config.max_frame_bytes);
        let backoff = ReconnectBackoff::new(
            config.reconnect_base_ms,
            config.reconnect_max_ms,
            config.jitter_seed,
        );
        Self {
            config,
            caps,
            wire,
            backoff,
            phase: DriverPhase::Disconnected,
            server_capabilities: 0,
            ever_connected: false,
            pipelined_join_sent: false,
            webtransport_failed: false,
            transport_datagrams: false,
            page_hidden: false,
            connect_started_ms: None,
            last_rx_ms: 0,
            last_ping_sent_ms: None,
            last_presence_sweep_ms: 0,
            presence_payload_buf: [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN],
            presence_wire_buf: [0u8; PRESENCE_WIRE_BUF_LEN],
            sync_payload_buf: Vec::with_capacity(1024),
            sync_wire_buf: Vec::with_capacity(1088),
            expired_peers_buf: Vec::with_capacity(32),
        }
    }

    /// Returns the immutable [`WebSyncConfig`] used by this driver.
    #[inline]
    pub const fn config(&self) -> &WebSyncConfig {
        &self.config
    }

    /// Rotates the single-use `Sec-WebSocket-Protocol` upgrade ticket used on the next WebSocket
    /// dial or reconnect without recreating the driver or disturbing an active session.
    pub fn set_upgrade_ticket(&mut self, ticket: impl Into<String>) -> Result<(), WebSyncError> {
        self.config.set_upgrade_ticket(ticket)?;
        self.wire.set_bearer_token("");
        Ok(())
    }

    /// Returns the runtime [`BrowserCapabilities`] supplied at construction.
    #[inline]
    pub const fn capabilities(&self) -> BrowserCapabilities {
        self.caps
    }

    /// Returns the current [`DriverPhase`].
    #[inline]
    pub const fn phase(&self) -> DriverPhase {
        self.phase
    }

    /// Returns the server capability bitmask negotiated during `HelloAck`.
    #[inline]
    pub const fn server_capabilities(&self) -> u32 {
        self.server_capabilities
    }

    /// Returns `true` when the driver is [`DriverPhase::Ready`] with datagrams enabled.
    #[inline]
    pub const fn uses_datagrams(&self) -> bool {
        matches!(
            self.phase,
            DriverPhase::Ready {
                datagrams_enabled: true,
                ..
            }
        )
    }

    /// Returns the current consecutive reconnect attempt counter.
    #[inline]
    pub const fn reconnect_attempt(&self) -> u32 {
        self.backoff.attempt()
    }

    /// Returns wire-layer frame and byte metrics from the underlying `NvWireClientSession`.
    #[inline]
    pub fn wire_metrics(&self) -> nativeview_wire_core::NvWireMetrics {
        self.wire.metrics()
    }

    /// Selects the next transport and transitions to `Connecting`.
    pub fn begin_connect(&mut self) -> Result<ActiveTransportKind, WebSyncError> {
        let Some(transport) = self
            .config
            .select_transport(self.caps, self.webtransport_failed)
        else {
            return Err(WebSyncError::NoSupportedTransport);
        };
        self.connect_started_ms = None;
        self.transport_datagrams = false;
        self.phase = DriverPhase::Connecting { transport };
        Ok(transport)
    }

    /// Handles transport open using detected capability datagram support, building `NvWireHello`.
    pub fn on_transport_open(
        &mut self,
        transport: ActiveTransportKind,
        now_ms: u64,
    ) -> Result<Vec<u8>, WebSyncError> {
        self.on_transport_open_with_datagrams(transport, self.caps.has_datagrams, now_ms)
    }

    /// Handles transport open with runtime-reported datagram availability (e.g. WebTransport
    /// `hasDgrams`), building the initial `NvWireHello` binary frame.
    pub fn on_transport_open_with_datagrams(
        &mut self,
        transport: ActiveTransportKind,
        transport_datagrams: bool,
        now_ms: u64,
    ) -> Result<Vec<u8>, WebSyncError> {
        self.wire.reset_for_reconnect();
        self.pipelined_join_sent = false;
        let hello = self.wire.build_hello()?;
        self.phase = DriverPhase::Handshaking { transport };
        self.transport_datagrams =
            transport == ActiveTransportKind::WebTransport && transport_datagrams;
        self.connect_started_ms = Some(now_ms);
        self.last_rx_ms = now_ms;
        self.last_ping_sent_ms = None;
        self.last_presence_sweep_ms = now_ms;
        Ok(hello)
    }

    /// Handles transport open and immediately emits `NvWireHello` followed by initial reliable
    /// `SyncFrame` payloads (`JoinRoom`) in the same flight when `config.pipeline_hello` is `true`.
    ///
    /// Keeps `DriverPhase::Handshaking` until `HelloAck` arrives; if the server replies `Reject`
    /// or disconnects before `HelloAck`, the driver fails closed and preserves local unacked edits
    /// for room resync on reconnect.
    pub fn on_transport_open_with_room(
        &mut self,
        transport: ActiveTransportKind,
        transport_datagrams: bool,
        client: &mut SyncClient,
        now_ms: u64,
        mut emit: impl FnMut(&[u8]),
    ) -> Result<usize, WebSyncError> {
        let hello = self.on_transport_open_with_datagrams(transport, transport_datagrams, now_ms)?;
        emit(&hello);
        let mut sent = 1usize;
        if self.config.pipeline_hello {
            if self.ever_connected {
                client.on_reconnect();
            } else {
                client.connect();
            }
            self.pipelined_join_sent = true;
            sent += self.drain_outbound_sync(client, emit)?;
        }
        Ok(sent)
    }

    fn validate_reliable_header(&self, bytes: &[u8]) -> Result<(), WebSyncError> {
        if self.phase == DriverPhase::Closed {
            return Err(WebSyncError::Wire(NvWireError::InvalidPayload(
                "frame received after driver closed",
            )));
        }
        let hdr = NvWireHeader::decode(bytes, self.config.max_frame_bytes)?;
        if hdr.channel != hdr.kind.default_channel() {
            return Err(WebSyncError::Wire(NvWireError::InvalidPayload(
                "wire frame channel does not match frame kind",
            )));
        }
        let phase_ok = match hdr.kind {
            NvWireKind::HelloAck | NvWireKind::Reject => {
                matches!(self.phase, DriverPhase::Handshaking { .. })
            }
            NvWireKind::Ping | NvWireKind::Pong | NvWireKind::Bye => matches!(
                self.phase,
                DriverPhase::Handshaking { .. } | DriverPhase::Ready { .. }
            ),
            _ => matches!(self.phase, DriverPhase::Ready { .. }),
        };
        if !phase_ok {
            return Err(WebSyncError::Wire(NvWireError::InvalidPayload(
                "wire frame kind not permitted in current driver phase",
            )));
        }
        Ok(())
    }

    /// Processes one complete binary `NvWireFrame` v2 received on the reliable stream
    /// (WebSocket binary message or WebTransport bidi stream). Zero heap allocations for
    /// steady-state `Presence` and `Pong` frames.
    pub fn on_reliable_bytes(
        &mut self,
        bytes: &[u8],
        client: &mut SyncClient,
        now_ms: u64,
    ) -> Result<DriverIngestResult, WebSyncError> {
        self.validate_reliable_header(bytes)?;
        let ev = self.wire.ingest_frame_ref(bytes)?;
        self.last_rx_ms = now_ms;
        match ev {
            NvWireIngestRef::Connected {
                session_id,
                server_capabilities,
            } => {
                let DriverPhase::Handshaking { transport } = self.phase else {
                    return Err(WebSyncError::Wire(NvWireError::InvalidPayload(
                        "HelloAck outside Handshaking phase",
                    )));
                };
                let datagrams_enabled = transport == ActiveTransportKind::WebTransport
                    && self.transport_datagrams
                    && (server_capabilities & NV_WIRE_CAP_DATAGRAMS) != 0;
                self.server_capabilities = server_capabilities;
                self.phase = DriverPhase::Ready {
                    transport,
                    datagrams_enabled,
                };
                self.connect_started_ms = None;
                self.backoff.reset();
                self.last_ping_sent_ms = None;
                if transport == ActiveTransportKind::WebTransport {
                    self.webtransport_failed = false;
                }
                if self.pipelined_join_sent {
                    self.pipelined_join_sent = false;
                    self.ever_connected = true;
                } else if self.ever_connected {
                    client.on_reconnect();
                } else {
                    self.ever_connected = true;
                    client.connect();
                }
                Ok(DriverIngestResult::HandshakeComplete {
                    session_id,
                    server_capabilities,
                    datagrams_enabled,
                })
            }
            NvWireIngestRef::Rejected { reason, detail } => {
                self.pipelined_join_sent = false;
                self.phase = DriverPhase::Closed;
                client.disconnect();
                Ok(DriverIngestResult::HandshakeRejected { reason, detail })
            }
            NvWireIngestRef::CrdtDelta(payload) => {
                let frame = SyncFrame::decode(payload, self.config.max_delta_bytes)?;
                client.handle_sync_frame(frame, now_ms)?;
                Ok(DriverIngestResult::SyncApplied)
            }
            NvWireIngestRef::Presence(payload) => {
                let n = client.handle_presence_bytes(payload, now_ms)?;
                Ok(DriverIngestResult::PresenceApplied(n))
            }
            NvWireIngestRef::Ping => Ok(DriverIngestResult::ControlPing),
            NvWireIngestRef::Pong => {
                self.last_ping_sent_ms = None;
                Ok(DriverIngestResult::ControlPong)
            }
            NvWireIngestRef::Bye => {
                let _ = self.on_transport_closed(client, now_ms);
                Ok(DriverIngestResult::ServerBye)
            }
            NvWireIngestRef::SceneKeyframe(p) => Ok(DriverIngestResult::PassThrough {
                kind: NvWireKind::SceneKeyframe,
                payload_len: p.len(),
            }),
            NvWireIngestRef::CommandDelta(p) => Ok(DriverIngestResult::PassThrough {
                kind: NvWireKind::CommandDelta,
                payload_len: p.len(),
            }),
            NvWireIngestRef::HotPatch(p) => Ok(DriverIngestResult::PassThrough {
                kind: NvWireKind::HotPatch,
                payload_len: p.len(),
            }),
            NvWireIngestRef::Rpc(p) => Ok(DriverIngestResult::PassThrough {
                kind: NvWireKind::Rpc,
                payload_len: p.len(),
            }),
            NvWireIngestRef::Push(p) => Ok(DriverIngestResult::PassThrough {
                kind: NvWireKind::Push,
                payload_len: p.len(),
            }),
            NvWireIngestRef::DispatchOutcome { .. } => Ok(DriverIngestResult::PassThrough {
                kind: NvWireKind::DispatchOutcome,
                payload_len: nativeview_wire_core::DISPATCH_OUTCOME_PAYLOAD_LEN,
            }),
        }
    }

    /// Processes one unreliable RFC 9221 WebTransport datagram with **0 heap allocations**.
    pub fn on_datagram_bytes(
        &mut self,
        bytes: &[u8],
        client: &mut SyncClient,
        now_ms: u64,
    ) -> Result<DriverIngestResult, WebSyncError> {
        if !matches!(self.phase, DriverPhase::Ready { .. }) {
            return Err(WebSyncError::Wire(NvWireError::InvalidPayload(
                "datagram received outside Ready phase",
            )));
        }
        let hdr = NvWireHeader::decode(bytes, self.config.max_frame_bytes)?;
        if hdr.kind != NvWireKind::Presence
            || hdr.channel != NvWireChannel::Presence
            || !hdr.is_datagram()
        {
            return Err(WebSyncError::Wire(NvWireError::InvalidPayload(
                "datagram lane requires Presence channel with NV_WIRE_FLAG_DATAGRAM",
            )));
        }
        let ev = self.wire.ingest_frame_ref(bytes)?;
        self.last_rx_ms = now_ms;
        match ev {
            NvWireIngestRef::Presence(payload) => {
                let n = client.handle_presence_bytes(payload, now_ms)?;
                Ok(DriverIngestResult::PresenceApplied(n))
            }
            _ => Err(WebSyncError::Wire(NvWireError::InvalidPayload(
                "non-presence frame received on datagram lane",
            ))),
        }
    }

    /// Drains queued control replies (e.g. `Pong`) and outbound `SyncFrame` messages into
    /// reusable wire buffers (0 heap allocations in steady state).
    pub fn drain_outbound_sync(
        &mut self,
        client: &mut SyncClient,
        mut emit: impl FnMut(&[u8]),
    ) -> Result<usize, WebSyncError> {
        let can_send = matches!(self.phase, DriverPhase::Ready { .. })
            || (self.config.pipeline_hello
                && self.pipelined_join_sent
                && matches!(self.phase, DriverPhase::Handshaking { .. }));
        if !can_send {
            return Ok(0);
        }
        let mut sent = 0usize;
        while let Some(ctrl) = self.wire.pop_outbound() {
            emit(&ctrl);
            sent += 1;
        }
        while let Some(frame) = client.pop_sync_outbound() {
            let use_outer_xxh64 = !matches!(frame.body, SyncBody::SyncDelta { .. });
            frame.encode_into(&mut self.sync_payload_buf)?;
            let _ = self.wire.encode_state_sync_into(
                &self.sync_payload_buf,
                use_outer_xxh64,
                &mut self.sync_wire_buf,
            )?;
            emit(&self.sync_wire_buf);
            sent += 1;
        }
        Ok(sent)
    }

    fn encode_polled_presence(
        wire: &mut NvWireClientSession,
        payload: &[u8],
        datagrams_enabled: bool,
        dst: &mut [u8],
    ) -> Result<(usize, bool), WebSyncError> {
        let is_leaving = payload.get(1).copied() == Some(PresenceOp::PeerLeft as u8);
        if is_leaving {
            Ok((wire.encode_presence_reliable_into(payload, dst)?, false))
        } else {
            Ok((
                wire.encode_presence_datagram_into(payload, dst)?,
                datagrams_enabled,
            ))
        }
    }

    /// Polls `client`'s presence throttler and encodes one `NvWireFrame` v2 packet directly into
    /// `dst` with **0 heap allocations**. Returns `Ok(Some((len, send_as_datagram)))`.
    /// Normal updates are gated on `RoomStatus::Connected` (still allowing `PeerLeft` on leave).
    pub fn poll_presence_wire_into(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        dst: &mut [u8],
    ) -> Result<Option<(usize, bool)>, WebSyncError> {
        let DriverPhase::Ready {
            datagrams_enabled, ..
        } = self.phase
        else {
            return Ok(None);
        };
        if client.status() != RoomStatus::Connected && !client.throttler().is_leaving() {
            return Ok(None);
        }
        let Some(plen) = client.poll_presence_into(now_ms, &mut self.presence_payload_buf)? else {
            return Ok(None);
        };
        let payload = &self.presence_payload_buf[..plen];
        Self::encode_polled_presence(&mut self.wire, payload, datagrams_enabled, dst).map(Some)
    }

    /// Polls presence into the driver's inline 320-byte stack buffer (**0 heap allocations**).
    pub fn poll_presence_wire(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
    ) -> Result<Option<(&[u8], bool)>, WebSyncError> {
        let DriverPhase::Ready {
            datagrams_enabled, ..
        } = self.phase
        else {
            return Ok(None);
        };
        if client.status() != RoomStatus::Connected && !client.throttler().is_leaving() {
            return Ok(None);
        }
        let Some(plen) = client.poll_presence_into(now_ms, &mut self.presence_payload_buf)? else {
            return Ok(None);
        };
        let payload = &self.presence_payload_buf[..plen];
        let (wlen, as_dgram) = Self::encode_polled_presence(
            &mut self.wire,
            payload,
            datagrams_enabled,
            &mut self.presence_wire_buf,
        )?;
        Ok(Some((&self.presence_wire_buf[..wlen], as_dgram)))
    }
}
