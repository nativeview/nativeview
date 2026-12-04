//! Lifecycle tick scheduling, `visibilitychange` / `pagehide` teardown, unexpected drop recovery,
//! and [`RoomDriverAdapter`] binding [`WebSyncDriver`] into `nativeview-sync-dioxus`'s [`RoomHandle`].

use nativeview_sync::SyncClient;

use super::{DriverAction, DriverIngestResult, DriverPhase, WebSyncDriver};
use crate::config::{ActiveTransportKind, WebSyncError};

impl WebSyncDriver {
    /// Advances reconnect timers, handshake/heartbeat timeouts, presence TTL sweeps, reliable sync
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
                    self.connect_started_ms = Some(now_ms);
                    emit(DriverAction::Connect(transport));
                }
                return Ok(());
            }
            DriverPhase::Connecting { .. } | DriverPhase::Handshaking { .. } => {
                let started = *self.connect_started_ms.get_or_insert(now_ms);
                if self.config.handshake_timeout_ms > 0
                    && now_ms.saturating_sub(started) >= self.config.handshake_timeout_ms
                {
                    let _ = self.on_transport_closed(client, now_ms);
                    emit(DriverAction::CloseTransport);
                }
                return Ok(());
            }
            DriverPhase::Ready { .. } => {}
            DriverPhase::Disconnected | DriverPhase::Closed => return Ok(()),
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
                self.connect_started_ms = Some(now_ms);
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
    /// `PresenceOp::PeerLeft` + `NvWireKind::Bye`, flushes all three synchronously, emits
    /// `CloseTransport` whenever a transport was active (`Connecting` / `Handshaking` / `Ready`),
    /// and enters `DriverPhase::Closed` so no ghost cursors or reconnect loops linger.
    pub fn on_pagehide(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        mut emit: impl FnMut(DriverAction<'_>),
    ) -> Result<(), WebSyncError> {
        let was_ready = matches!(self.phase, DriverPhase::Ready { .. });
        let had_transport = matches!(
            self.phase,
            DriverPhase::Connecting { .. }
                | DriverPhase::Handshaking { .. }
                | DriverPhase::Ready { .. }
        );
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
        }
        if had_transport {
            emit(DriverAction::CloseTransport);
        }
        self.connect_started_ms = None;
        self.phase = DriverPhase::Closed;
        Ok(())
    }

    /// Handles an unexpected transport drop or connect failure, transitioning `client` to
    /// [`nativeview_sync::RoomStatus::Offline`], falling back from WebTransport to WebSocket if
    /// WebTransport failed before `HelloAck`, and scheduling exponential-jitter retry.
    pub fn on_transport_closed(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
    ) -> Option<u64> {
        if matches!(self.phase, DriverPhase::Disconnected | DriverPhase::Closed) {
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
        client.on_transport_lost();
        self.connect_started_ms = None;
        self.last_ping_sent_ms = None;
        let delay = self.backoff.next_delay_ms();
        self.phase = DriverPhase::Reconnecting {
            retry_at_ms: now_ms.saturating_add(delay),
        };
        Some(delay)
    }

    /// Manually pauses networking (simulating offline mode without sending `LeaveRoom`),
    /// transitioning `client` to [`nativeview_sync::RoomStatus::Offline`] while preserving all local
    /// offline CRDT edits until [`Self::reconnect`] runs `JoinRoom` + `SyncDigest` catch-up.
    ///
    /// Returns `true` when an active or reconnecting session was placed offline.
    pub fn go_offline(&mut self, client: &mut SyncClient) -> bool {
        if matches!(self.phase, DriverPhase::Disconnected | DriverPhase::Closed) {
            return false;
        }
        client.on_transport_lost();
        self.connect_started_ms = None;
        self.last_ping_sent_ms = None;
        self.phase = DriverPhase::Disconnected;
        true
    }

    /// Resumes networking from manual offline (`Disconnected`), backoff (`Reconnecting`), or an
    /// active/stalled transport phase, cleanly resetting client/heartbeat state and returning the
    /// transport to open immediately.
    pub fn reconnect(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
    ) -> Result<ActiveTransportKind, WebSyncError> {
        if self.phase == DriverPhase::Closed {
            return Err(WebSyncError::Transport(
                "cannot reconnect a closed WebSyncDriver".to_owned(),
            ));
        }
        if matches!(
            self.phase,
            DriverPhase::Connecting { .. }
                | DriverPhase::Handshaking { .. }
                | DriverPhase::Ready { .. }
        ) {
            client.on_transport_lost();
        }
        self.last_ping_sent_ms = None;
        self.connect_started_ms = None;
        self.backoff.reset();
        let transport = self.begin_connect()?;
        self.connect_started_ms = Some(now_ms);
        Ok(transport)
    }

    /// Returns `true` when the driver is manually paused (`Disconnected`) or permanently `Closed`.
    #[inline]
    pub const fn is_offline(&self) -> bool {
        matches!(self.phase, DriverPhase::Disconnected | DriverPhase::Closed)
    }
}

#[cfg(any(feature = "dioxus", feature = "view"))]
trait DriverRoomHandle {
    fn with_sync_client_mut<R>(&self, f: impl FnOnce(&mut SyncClient) -> R) -> Option<R>;
    fn clear_cursor(&self);
}

#[cfg(feature = "dioxus")]
impl DriverRoomHandle for nativeview_sync_dioxus::RoomHandle {
    #[inline]
    fn with_sync_client_mut<R>(&self, f: impl FnOnce(&mut SyncClient) -> R) -> Option<R> {
        self.with_client_mut(f)
    }

    #[inline]
    fn clear_cursor(&self) {
        self.clear_local_cursor();
    }
}

#[cfg(feature = "view")]
impl DriverRoomHandle for nativeview_sync_view::RoomHandle {
    #[inline]
    fn with_sync_client_mut<R>(&self, f: impl FnOnce(&mut SyncClient) -> R) -> Option<R> {
        self.with_client_mut(f)
    }

    #[inline]
    fn clear_cursor(&self) {
        self.clear_local_cursor();
    }
}

#[cfg(any(feature = "dioxus", feature = "view"))]
fn adapter_on_reliable<R: DriverRoomHandle>(
    driver: &mut WebSyncDriver,
    room: &R,
    bytes: &[u8],
    now_ms: u64,
) -> Result<DriverIngestResult, WebSyncError> {
    room.with_sync_client_mut(|c| driver.on_reliable_bytes(bytes, c, now_ms))
        .ok_or(WebSyncError::InvalidConfig(
            "RoomHandle must wrap a SyncClient for WebSyncDriver",
        ))?
}

#[cfg(any(feature = "dioxus", feature = "view"))]
fn adapter_on_datagram<R: DriverRoomHandle>(
    driver: &mut WebSyncDriver,
    room: &R,
    bytes: &[u8],
    now_ms: u64,
) -> Result<DriverIngestResult, WebSyncError> {
    room.with_sync_client_mut(|c| driver.on_datagram_bytes(bytes, c, now_ms))
        .ok_or(WebSyncError::InvalidConfig(
            "RoomHandle must wrap a SyncClient for WebSyncDriver",
        ))?
}

#[cfg(any(feature = "dioxus", feature = "view"))]
fn adapter_tick<R: DriverRoomHandle>(
    driver: &mut WebSyncDriver,
    room: &R,
    now_ms: u64,
    emit: impl FnMut(DriverAction<'_>),
) -> Result<(), WebSyncError> {
    room.with_sync_client_mut(|c| driver.tick(c, now_ms, emit))
        .ok_or(WebSyncError::InvalidConfig(
            "RoomHandle must wrap a SyncClient for WebSyncDriver",
        ))?
}

#[cfg(any(feature = "dioxus", feature = "view"))]
fn adapter_on_visibility<R: DriverRoomHandle>(
    driver: &mut WebSyncDriver,
    room: &R,
    hidden: bool,
    now_ms: u64,
    emit: impl FnMut(DriverAction<'_>),
) -> Result<(), WebSyncError> {
    if hidden {
        room.clear_cursor();
    }
    room.with_sync_client_mut(|c| driver.on_visibility_change(hidden, c, now_ms, emit))
        .ok_or(WebSyncError::InvalidConfig(
            "RoomHandle must wrap a SyncClient for WebSyncDriver",
        ))?
}

/// Target-independent adapter binding a [`WebSyncDriver`] to an `nativeview-sync-dioxus` `RoomHandle`,
/// shared by native integration tests and `wasm32` [`crate::BrowserSyncClient`].
#[cfg(feature = "dioxus")]
pub struct RoomDriverAdapter {
    pub driver: WebSyncDriver,
    pub room: nativeview_sync_dioxus::RoomHandle,
}

#[cfg(feature = "dioxus")]
impl RoomDriverAdapter {
    pub fn new(driver: WebSyncDriver, room: nativeview_sync_dioxus::RoomHandle) -> Self {
        Self { driver, room }
    }

    pub fn on_reliable_bytes(
        &mut self,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<DriverIngestResult, WebSyncError> {
        adapter_on_reliable(&mut self.driver, &self.room, bytes, now_ms)
    }

    pub fn on_datagram_bytes(
        &mut self,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<DriverIngestResult, WebSyncError> {
        adapter_on_datagram(&mut self.driver, &self.room, bytes, now_ms)
    }

    pub fn tick(
        &mut self,
        now_ms: u64,
        emit: impl FnMut(DriverAction<'_>),
    ) -> Result<(), WebSyncError> {
        adapter_tick(&mut self.driver, &self.room, now_ms, emit)
    }

    /// Synchronizes `LocalPresenceState` cursor clearing with `WebSyncDriver::on_visibility_change`.
    pub fn on_visibility_change(
        &mut self,
        hidden: bool,
        now_ms: u64,
        emit: impl FnMut(DriverAction<'_>),
    ) -> Result<(), WebSyncError> {
        adapter_on_visibility(&mut self.driver, &self.room, hidden, now_ms, emit)
    }
}

/// Target-independent adapter binding a [`WebSyncDriver`] to an `nativeview-sync-view` `RoomHandle`,
/// shared by native integration tests and `wasm32` [`crate::ViewBrowserSyncClient`].
#[cfg(feature = "view")]
pub struct ViewRoomDriverAdapter {
    pub driver: WebSyncDriver,
    pub room: nativeview_sync_view::RoomHandle,
}

#[cfg(feature = "view")]
impl ViewRoomDriverAdapter {
    pub fn new(driver: WebSyncDriver, room: nativeview_sync_view::RoomHandle) -> Self {
        Self { driver, room }
    }

    pub fn on_reliable_bytes(
        &mut self,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<DriverIngestResult, WebSyncError> {
        adapter_on_reliable(&mut self.driver, &self.room, bytes, now_ms)
    }

    pub fn on_datagram_bytes(
        &mut self,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<DriverIngestResult, WebSyncError> {
        adapter_on_datagram(&mut self.driver, &self.room, bytes, now_ms)
    }

    pub fn tick(
        &mut self,
        now_ms: u64,
        emit: impl FnMut(DriverAction<'_>),
    ) -> Result<(), WebSyncError> {
        adapter_tick(&mut self.driver, &self.room, now_ms, emit)
    }

    /// Synchronizes `LocalPresenceState` cursor clearing with `WebSyncDriver::on_visibility_change`.
    pub fn on_visibility_change(
        &mut self,
        hidden: bool,
        now_ms: u64,
        emit: impl FnMut(DriverAction<'_>),
    ) -> Result<(), WebSyncError> {
        adapter_on_visibility(&mut self.driver, &self.room, hidden, now_ms, emit)
    }
}
