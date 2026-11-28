//! Target-independent sans-I/O [`WebSyncDriver`] state machine driving `NveWireHello` handshake,
//! `SyncFrame` / `PresenceFrame` mux/demux over `NveWireFrame` v2 (reliable stream + RFC 9221
//! datagrams), exponential-jitter reconnects, Ping/Pong heartbeats, 20–30 Hz presence ticks,
//! `visibilitychange` / `pagehide` clean teardown, and zero-alloc steady-state presence paths.

use nve_sync::{
    PeerId, PresenceOp, SyncBody, SyncClient, SyncFrame, PRESENCE_SINGLE_UPDATE_BUF_LEN,
};
use nve_sync_dioxus::RoomHandle;
use nve_wire_core::{
    NveWireClientSession, NveWireIngestRef, NveWireKind, NveWireRejectReason,
    NVE_WIRE_CAP_DATAGRAMS, NVE_WIRE_HEADER_SIZE, NVE_WIRE_TRAILER_SIZE,
};

use crate::config::{
    ActiveTransportKind, BrowserCapabilities, ReconnectBackoff, WebSyncConfig, WebSyncError,
};

/// Stack buffer size sufficient for any single-peer `PresenceFrame` wrapped in `NveWireFrame` v2
/// (16B header + 296B max single presence + 8B optional XXH64 trailer = 320B).
pub const PRESENCE_WIRE_BUF_LEN: usize =
    NVE_WIRE_HEADER_SIZE + PRESENCE_SINGLE_UPDATE_BUF_LEN + NVE_WIRE_TRAILER_SIZE;

/// Lifecycle phase of [`WebSyncDriver`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverPhase {
    Disconnected,
    Connecting {
        transport: ActiveTransportKind,
    },
    Handshaking {
        transport: ActiveTransportKind,
    },
    Ready {
        transport: ActiveTransportKind,
        datagrams_enabled: bool,
    },
    Reconnecting {
        retry_at_ms: u64,
    },
    Closed,
}

/// Outbound I/O command emitted by [`WebSyncDriver::tick`], `on_visibility_change`, or `on_pagehide`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverAction<'a> {
    Connect(ActiveTransportKind),
    SendReliable(&'a [u8]),
    SendDatagram(&'a [u8]),
    CloseTransport,
}

/// Outcome of ingesting one reliable or datagram wire frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverIngestResult {
    HandshakeComplete {
        session_id: u32,
        server_capabilities: u32,
        datagrams_enabled: bool,
    },
    HandshakeRejected {
        reason: NveWireRejectReason,
        detail: String,
    },
    SyncApplied,
    PresenceApplied(usize),
    ControlPing,
    ControlPong,
    ServerBye,
    /// Non-sync frame (e.g. `SceneKeyframe`, `NodePatchDelta`, `Rpc`, `Push`) sharing the wire.
    PassThrough {
        kind: NveWireKind,
        payload_len: usize,
    },
}

/// Sans-I/O protocol driver coordinating [`NveWireClientSession`] and [`SyncClient`].
pub struct WebSyncDriver {
    config: WebSyncConfig,
    caps: BrowserCapabilities,
    wire: NveWireClientSession,
    backoff: ReconnectBackoff,
    phase: DriverPhase,
    server_capabilities: u32,
    ever_connected: bool,
    webtransport_failed: bool,
    page_hidden: bool,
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
    pub fn new(config: WebSyncConfig, caps: BrowserCapabilities) -> Self {
        let wire = NveWireClientSession::new(
            config.bearer_token.clone(),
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
            webtransport_failed: false,
            page_hidden: false,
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

    #[inline]
    pub const fn config(&self) -> &WebSyncConfig {
        &self.config
    }

    #[inline]
    pub const fn capabilities(&self) -> BrowserCapabilities {
        self.caps
    }

    #[inline]
    pub const fn phase(&self) -> DriverPhase {
        self.phase
    }

    #[inline]
    pub const fn server_capabilities(&self) -> u32 {
        self.server_capabilities
    }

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

    #[inline]
    pub const fn reconnect_attempt(&self) -> u32 {
        self.backoff.attempt()
    }

    #[inline]
    pub fn wire_metrics(&self) -> nve_wire_core::NveWireMetrics {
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
        self.phase = DriverPhase::Connecting { transport };
        Ok(transport)
    }

    /// Handles transport open, building the initial `NveWireHello` binary frame.
    pub fn on_transport_open(
        &mut self,
        transport: ActiveTransportKind,
        now_ms: u64,
    ) -> Result<Vec<u8>, WebSyncError> {
        self.wire.reset_for_reconnect();
        let hello = self.wire.build_hello()?;
        self.phase = DriverPhase::Handshaking { transport };
        self.last_rx_ms = now_ms;
        self.last_ping_sent_ms = None;
        self.last_presence_sweep_ms = now_ms;
        Ok(hello)
    }

    /// Processes one complete binary `NveWireFrame` v2 received on the reliable stream
    /// (WebSocket binary message or WebTransport bidi stream). Zero heap allocations for
    /// steady-state `Presence` and `Pong` frames.
    pub fn on_reliable_bytes(
        &mut self,
        bytes: &[u8],
        client: &mut SyncClient,
        now_ms: u64,
    ) -> Result<DriverIngestResult, WebSyncError> {
        let ev = self.wire.ingest_frame_ref(bytes)?;
        self.last_rx_ms = now_ms;
        match ev {
            NveWireIngestRef::Connected {
                session_id,
                server_capabilities,
            } => {
                let transport = match self.phase {
                    DriverPhase::Handshaking { transport }
                    | DriverPhase::Connecting { transport }
                    | DriverPhase::Ready { transport, .. } => transport,
                    _ => ActiveTransportKind::WebSocket,
                };
                let datagrams_enabled = transport == ActiveTransportKind::WebTransport
                    && self.caps.has_datagrams
                    && (server_capabilities & NVE_WIRE_CAP_DATAGRAMS) != 0;
                self.server_capabilities = server_capabilities;
                self.phase = DriverPhase::Ready {
                    transport,
                    datagrams_enabled,
                };
                self.backoff.reset();
                self.last_ping_sent_ms = None;
                if transport == ActiveTransportKind::WebTransport {
                    self.webtransport_failed = false;
                }
                if self.ever_connected {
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
            NveWireIngestRef::Rejected { reason, detail } => {
                self.phase = DriverPhase::Closed;
                client.disconnect();
                Ok(DriverIngestResult::HandshakeRejected { reason, detail })
            }
            NveWireIngestRef::CrdtDelta(payload) => {
                let frame = SyncFrame::decode(payload, self.config.max_delta_bytes)?;
                client.handle_sync_frame(frame, now_ms)?;
                Ok(DriverIngestResult::SyncApplied)
            }
            NveWireIngestRef::Presence(payload) => {
                let n = client.handle_presence_bytes(payload, now_ms)?;
                Ok(DriverIngestResult::PresenceApplied(n))
            }
            NveWireIngestRef::Ping => Ok(DriverIngestResult::ControlPing),
            NveWireIngestRef::Pong => {
                self.last_ping_sent_ms = None;
                Ok(DriverIngestResult::ControlPong)
            }
            NveWireIngestRef::Bye => {
                let _ = self.on_transport_closed(client, now_ms);
                Ok(DriverIngestResult::ServerBye)
            }
            NveWireIngestRef::SceneKeyframe(p) => Ok(DriverIngestResult::PassThrough {
                kind: NveWireKind::SceneKeyframe,
                payload_len: p.len(),
            }),
            NveWireIngestRef::CommandDelta(p) => Ok(DriverIngestResult::PassThrough {
                kind: NveWireKind::CommandDelta,
                payload_len: p.len(),
            }),
            NveWireIngestRef::NodePatchDelta(p) => Ok(DriverIngestResult::PassThrough {
                kind: NveWireKind::NodePatchDelta,
                payload_len: p.len(),
            }),
            NveWireIngestRef::SlotChunk(p) => Ok(DriverIngestResult::PassThrough {
                kind: NveWireKind::SlotChunk,
                payload_len: p.len(),
            }),
            NveWireIngestRef::HotPatch(p) => Ok(DriverIngestResult::PassThrough {
                kind: NveWireKind::HotPatch,
                payload_len: p.len(),
            }),
            NveWireIngestRef::Rpc(p) => Ok(DriverIngestResult::PassThrough {
                kind: NveWireKind::Rpc,
                payload_len: p.len(),
            }),
            NveWireIngestRef::Push(p) => Ok(DriverIngestResult::PassThrough {
                kind: NveWireKind::Push,
                payload_len: p.len(),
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
        let ev = self.wire.ingest_frame_ref(bytes)?;
        self.last_rx_ms = now_ms;
        match ev {
            NveWireIngestRef::Presence(payload) => {
                let n = client.handle_presence_bytes(payload, now_ms)?;
                Ok(DriverIngestResult::PresenceApplied(n))
            }
            _ => Err(WebSyncError::Wire(nve_wire_core::NveWireError::InvalidPayload(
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
        if !matches!(self.phase, DriverPhase::Ready { .. }) {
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

    /// Polls `client`'s presence throttler and encodes one `NveWireFrame` v2 packet directly into
    /// `dst` with **0 heap allocations**. Returns `Ok(Some((len, send_as_datagram)))`.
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
        let Some(plen) = client.poll_presence_into(now_ms, &mut self.presence_payload_buf)? else {
            return Ok(None);
        };
        let payload = &self.presence_payload_buf[..plen];
        let is_leaving = payload.get(1).copied() == Some(PresenceOp::PeerLeft as u8);
        if is_leaving {
            let wlen = self.wire.encode_presence_reliable_into(payload, dst)?;
            Ok(Some((wlen, false)))
        } else {
            let wlen = self.wire.encode_presence_datagram_into(payload, dst)?;
            Ok(Some((wlen, datagrams_enabled)))
        }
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
        let Some(plen) = client.poll_presence_into(now_ms, &mut self.presence_payload_buf)? else {
            return Ok(None);
        };
        let payload = &self.presence_payload_buf[..plen];
        let is_leaving = payload.get(1).copied() == Some(PresenceOp::PeerLeft as u8);
        let (wlen, as_dgram) = if is_leaving {
            (
                self.wire
                    .encode_presence_reliable_into(payload, &mut self.presence_wire_buf)?,
                false,
            )
        } else {
            (
                self.wire
                    .encode_presence_datagram_into(payload, &mut self.presence_wire_buf)?,
                datagrams_enabled,
            )
        };
        Ok(Some((&self.presence_wire_buf[..wlen], as_dgram)))
    }

    /// Advances reconnect timers, heartbeat pings/timeouts, presence TTL sweeps, reliable sync
    /// flushing, and 20–30 Hz presence emission (**0 heap allocations** on steady-state ticks).
    pub fn tick(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        mut emit: impl FnMut(DriverAction<'_>),
    ) -> Result<(), WebSyncError> {
        match self.phase {
            DriverPhase::Reconnecting { retry_at_ms } => {
                if now_ms >= retry_at_ms {
                    let transport = self.begin_connect()?;
                    emit(DriverAction::Connect(transport));
                }
                return Ok(());
            }
            DriverPhase::Ready { .. } => {}
            _ => return Ok(()),
        }

        // 1. Check heartbeat timeout / send idle Ping.
        if let Some(ping_ms) = self.last_ping_sent_ms {
            if now_ms.saturating_sub(ping_ms) >= self.config.heartbeat_timeout_ms {
                let _ = self.on_transport_closed(client, now_ms);
                emit(DriverAction::CloseTransport);
                return Ok(());
            }
        } else if self.config.heartbeat_interval_ms > 0
            && now_ms.saturating_sub(self.last_rx_ms) >= self.config.heartbeat_interval_ms
        {
            let plen = self
                .wire
                .build_ping_into(&[], &mut self.presence_wire_buf)?;
            self.last_ping_sent_ms = Some(now_ms);
            emit(DriverAction::SendReliable(&self.presence_wire_buf[..plen]));
        }

        // 2. Periodic local presence TTL sweep (0 allocs with warm scratch).
        if self.config.presence_sweep_interval_ms > 0
            && now_ms.saturating_sub(self.last_presence_sweep_ms)
                >= self.config.presence_sweep_interval_ms
        {
            self.last_presence_sweep_ms = now_ms;
            let _ = client.sweep_presence(now_ms, &mut self.expired_peers_buf);
        }

        // 3. Drain outbound reliable control/sync frames.
        let _ = self.drain_outbound_sync(client, |bytes| {
            emit(DriverAction::SendReliable(bytes));
        })?;

        // 4. Emit throttled presence frame (datagram if negotiated, reliable otherwise).
        if let Some((bytes, as_dgram)) = self.poll_presence_wire(client, now_ms)? {
            if as_dgram {
                emit(DriverAction::SendDatagram(bytes));
            } else {
                emit(DriverAction::SendReliable(bytes));
            }
        }
        Ok(())
    }

    /// Handles browser `document.visibilitychange`: hides stale local cursor when tabbed away and
    /// triggers fast reconnect / `SyncDigest` anti-entropy catch-up when returning to foreground.
    pub fn on_visibility_change(
        &mut self,
        hidden: bool,
        client: &mut SyncClient,
        now_ms: u64,
        mut emit: impl FnMut(DriverAction<'_>),
    ) -> Result<(), WebSyncError> {
        self.page_hidden = hidden;
        if hidden {
            client.clear_cursor();
            if let Some((bytes, as_dgram)) = self.poll_presence_wire(client, now_ms)? {
                if as_dgram {
                    emit(DriverAction::SendDatagram(bytes));
                } else {
                    emit(DriverAction::SendReliable(bytes));
                }
            }
            return Ok(());
        }

        match self.phase {
            DriverPhase::Reconnecting { .. } => {
                self.backoff.reset();
                let transport = self.begin_connect()?;
                emit(DriverAction::Connect(transport));
            }
            DriverPhase::Ready { .. } => {
                client.enqueue_digest();
                let _ = self.drain_outbound_sync(client, |bytes| {
                    emit(DriverAction::SendReliable(bytes));
                })?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Handles browser `window` `pagehide` / explicit shutdown: queues `LeaveRoom` + reliable
    /// `PresenceOp::PeerLeft` + `NveWireKind::Bye`, flushes all three synchronously, and enters
    /// `DriverPhase::Closed` so no ghost cursors or reconnect loops linger.
    pub fn on_pagehide(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        mut emit: impl FnMut(DriverAction<'_>),
    ) -> Result<(), WebSyncError> {
        let was_ready = matches!(self.phase, DriverPhase::Ready { .. });
        client.disconnect();
        if was_ready {
            if let Some((bytes, _)) = self.poll_presence_wire(client, now_ms)? {
                emit(DriverAction::SendReliable(bytes));
            }
            let _ = self.drain_outbound_sync(client, |bytes| {
                emit(DriverAction::SendReliable(bytes));
            })?;
            let bye = self.wire.build_bye()?;
            emit(DriverAction::SendReliable(&bye));
            emit(DriverAction::CloseTransport);
        }
        self.phase = DriverPhase::Closed;
        Ok(())
    }

    /// Handles an unexpected transport drop or connect failure, falling back from WebTransport to
    /// WebSocket if WebTransport failed before `HelloAck` and scheduling exponential-jitter retry.
    pub fn on_transport_closed(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
    ) -> Option<u64> {
        if self.phase == DriverPhase::Closed {
            return None;
        }
        if matches!(
            self.phase,
            DriverPhase::Connecting {
                transport: ActiveTransportKind::WebTransport
            } | DriverPhase::Handshaking {
                transport: ActiveTransportKind::WebTransport
            }
        ) {
            self.webtransport_failed = true;
        }
        client.presence_mut().clear();
        self.last_ping_sent_ms = None;
        let delay = self.backoff.next_delay_ms();
        self.phase = DriverPhase::Reconnecting {
            retry_at_ms: now_ms.saturating_add(delay),
        };
        Some(delay)
    }
}

/// Target-independent adapter binding a [`WebSyncDriver`] to an `nve-sync-dioxus` [`RoomHandle`],
/// shared by native integration tests and `wasm32` [`crate::BrowserSyncClient`].
pub struct RoomDriverAdapter {
    pub driver: WebSyncDriver,
    pub room: RoomHandle,
}

impl RoomDriverAdapter {
    pub fn new(driver: WebSyncDriver, room: RoomHandle) -> Self {
        Self { driver, room }
    }

    pub fn on_reliable_bytes(
        &mut self,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<DriverIngestResult, WebSyncError> {
        self.room
            .with_client_mut(|c| self.driver.on_reliable_bytes(bytes, c, now_ms))
            .ok_or(WebSyncError::InvalidConfig(
                "RoomHandle must wrap a SyncClient for WebSyncDriver",
            ))?
    }

    pub fn on_datagram_bytes(
        &mut self,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<DriverIngestResult, WebSyncError> {
        self.room
            .with_client_mut(|c| self.driver.on_datagram_bytes(bytes, c, now_ms))
            .ok_or(WebSyncError::InvalidConfig(
                "RoomHandle must wrap a SyncClient for WebSyncDriver",
            ))?
    }

    pub fn tick(
        &mut self,
        now_ms: u64,
        emit: impl FnMut(DriverAction<'_>),
    ) -> Result<(), WebSyncError> {
        self.room
            .with_client_mut(|c| self.driver.tick(c, now_ms, emit))
            .ok_or(WebSyncError::InvalidConfig(
                "RoomHandle must wrap a SyncClient for WebSyncDriver",
            ))?
    }
}
