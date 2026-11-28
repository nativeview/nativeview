//! Native `ReconnectingWireClient` transport adapter ([`WireSyncTransport`]) binding an
//! `nve-sync-dioxus` [`RoomHandle`] to a live QUIC / WebTransport / WSS [`crate::SyncWireServer`].

use std::sync::atomic::{AtomicU32, Ordering};

use nve_interop::crdt::MAX_WIRE_BYTES;
use nve_sync::{PresenceOp, SyncFrame, PRESENCE_SINGLE_UPDATE_BUF_LEN};
use nve_sync_dioxus::{OutboundWakeKind, RoomHandle};
use nve_wire::{
    NveWireClientConfig, NveWireTransportKind, ReconnectConfig, ReconnectingWireClient,
    WireInboundItem, WireWakeCallback,
};
use nve_wire_core::{NveWireChannel, NveWireFrame, NveWireKind, NveWireUri};

use crate::SyncServerError;

/// Counters returned by one [`WireSyncTransport::pump`] call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TransportPumpStats {
    pub sync_in: usize,
    pub presence_in: usize,
    pub malformed_in: usize,
    pub sync_out: usize,
    pub presence_out: usize,
    pub reconnected: bool,
}

/// Native CRDT multiplayer transport adapter connecting [`RoomHandle`] over [`ReconnectingWireClient`].
pub struct WireSyncTransport {
    client: Option<ReconnectingWireClient>,
    room: RoomHandle,
    outbound_cb_token: u64,
    wire_seq: AtomicU32,
    ever_connected: bool,
    active_session_id: u64,
    presence_buf: [u8; PRESENCE_SINGLE_UPDATE_BUF_LEN],
    sync_buf: Vec<u8>,
}

impl WireSyncTransport {
    /// Connects synchronously for the initial `Hello`/`HelloAck`, installs wake plumbing, and
    /// prepares the room for immediate `JoinRoom` exchange on [`Self::pump`].
    pub fn connect_sync(
        room: RoomHandle,
        uri: NveWireUri,
        client_cfg: NveWireClientConfig,
        reconnect_cfg: ReconnectConfig,
        wake: Option<WireWakeCallback>,
    ) -> Result<Self, SyncServerError> {
        let outbound_cb_token = install_outbound_wake(&room, wake.clone());
        let client = match ReconnectingWireClient::connect_sync(uri, client_cfg, reconnect_cfg, wake) {
            Ok(c) => c,
            Err(e) => {
                room.clear_outbound_callback(outbound_cb_token);
                return Err(e.into());
            }
        };
        Ok(Self::from_parts(room, Some(client), outbound_cb_token))
    }

    /// Spawns a non-blocking auto-reconnecting transport bound to `room`.
    pub fn spawn(
        room: RoomHandle,
        uri: NveWireUri,
        client_cfg: NveWireClientConfig,
        reconnect_cfg: ReconnectConfig,
        wake: Option<WireWakeCallback>,
    ) -> Result<Self, SyncServerError> {
        let outbound_cb_token = install_outbound_wake(&room, wake.clone());
        let client = match ReconnectingWireClient::spawn(uri, client_cfg, reconnect_cfg, wake) {
            Ok(c) => c,
            Err(e) => {
                room.clear_outbound_callback(outbound_cb_token);
                return Err(e.into());
            }
        };
        Ok(Self::from_parts(room, Some(client), outbound_cb_token))
    }

    fn from_parts(
        room: RoomHandle,
        client: Option<ReconnectingWireClient>,
        outbound_cb_token: u64,
    ) -> Self {
        Self {
            client,
            room,
            outbound_cb_token,
            wire_seq: AtomicU32::new(1),
            ever_connected: false,
            active_session_id: 0,
            presence_buf: [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN],
            sync_buf: Vec::with_capacity(1024),
        }
    }

    #[inline]
    pub fn room(&self) -> &RoomHandle {
        &self.room
    }

    #[inline]
    pub fn is_connected(&self) -> bool {
        self.client
            .as_ref()
            .is_some_and(ReconnectingWireClient::is_connected)
    }

    #[inline]
    pub fn transport_kind(&self) -> NveWireTransportKind {
        self.client
            .as_ref()
            .map_or(NveWireTransportKind::Auto, ReconnectingWireClient::transport_kind)
    }

    #[inline]
    pub fn server_session_id(&self) -> u32 {
        self.client
            .as_ref()
            .map_or(0, ReconnectingWireClient::session_id)
    }

    #[inline]
    pub fn reconnect_count(&self) -> u64 {
        self.client
            .as_ref()
            .map_or(0, ReconnectingWireClient::reconnect_count)
    }

    #[inline]
    pub fn client(&self) -> Option<&ReconnectingWireClient> {
        self.client.as_ref()
    }

    /// Drives one non-blocking inbound + outbound pump cycle:
    /// 1. Processes `SessionStarted` (`connect()` / `on_reconnect()`), `Overflowed` (`enqueue_digest()`),
    ///    `CrdtDelta` (`ingest_sync_frame`), and `Presence` (`ingest_presence_bytes`).
    /// 2. Flushes queued reliable `SyncFrame` packets via `send_frame`.
    /// 3. Flushes throttled presence updates via `send_datagram` (or reliable `send_frame` for
    ///    `PresenceOp::PeerLeft`).
    pub fn pump(&mut self, now_ms: u64) -> Result<TransportPumpStats, SyncServerError> {
        let mut stats = TransportPumpStats::default();
        let Some(ref client) = self.client else {
            return Ok(stats);
        };

        while let Some(item) = client.try_recv_item() {
            match item {
                WireInboundItem::SessionStarted {
                    session_id,
                    reconnected,
                } => {
                    self.active_session_id = session_id;
                    let is_reconnect = reconnected || self.ever_connected;
                    self.ever_connected = true;
                    stats.reconnected |= is_reconnect;
                    let _ = self.room.with_client_mut(|c| {
                        if is_reconnect {
                            c.on_reconnect();
                        } else {
                            c.connect();
                        }
                    });
                }
                WireInboundItem::Overflowed { .. } => {
                    let _ = self.room.with_client_mut(|c| c.enqueue_digest());
                }
                WireInboundItem::Frame { frame, .. } => match frame.kind {
                    NveWireKind::CrdtDelta => {
                        match SyncFrame::decode(&frame.payload, MAX_WIRE_BYTES)
                            .and_then(|sf| self.room.ingest_sync_frame(sf, now_ms))
                        {
                            Ok(()) => stats.sync_in += 1,
                            Err(_) => stats.malformed_in += 1,
                        }
                    }
                    NveWireKind::Presence => {
                        match self.room.ingest_presence_bytes(&frame.payload, now_ms) {
                            Ok(_) => stats.presence_in += 1,
                            Err(_) => stats.malformed_in += 1,
                        }
                    }
                    _ => {}
                },
            }
        }

        if !client.is_connected() {
            return Ok(stats);
        }

        while let Some(sf) = self.room.pop_sync_outbound() {
            sf.encode_into(&mut self.sync_buf)?;
            let seq = self.wire_seq.fetch_add(1, Ordering::Relaxed);
            let wf = NveWireFrame::new(NveWireKind::CrdtDelta, seq, self.sync_buf.clone())
                .with_channel(NveWireChannel::StateSync);
            if client.send_frame(wf).is_err() {
                // Re-queue unsent `JoinRoom` / `SyncDelta` at the front so transient backpressure
                // never drops room joins or deltas silently.
                self.room.requeue_sync_outbound_front(sf);
                break;
            }
            stats.sync_out += 1;
        }

        if let Some(plen) = self.room.poll_presence_into(now_ms, &mut self.presence_buf)? {
            let payload = &self.presence_buf[..plen];
            let is_leaving = payload.get(1).copied() == Some(PresenceOp::PeerLeft as u8);
            let seq = self.wire_seq.fetch_add(1, Ordering::Relaxed);
            let wf = NveWireFrame::new(NveWireKind::Presence, seq, payload.to_vec())
                .with_channel(NveWireChannel::Presence);
            let send_res = if is_leaving {
                client.send_frame(wf)
            } else {
                client.send_datagram(wf)
            };
            if send_res.is_ok() {
                stats.presence_out += 1;
            }
        }

        Ok(stats)
    }

    /// Gracefully leaves the room (`LeaveRoom` + reliable `PeerLeft`), flushes outbound frames in
    /// FIFO order, and closes the underlying transport without discarding offline CRDT state.
    pub fn disconnect_graceful(&mut self, now_ms: u64) -> Result<(), SyncServerError> {
        let _ = self.room.with_client_mut(|c| c.disconnect());
        let _ = self.pump(now_ms);
        if let Some(mut c) = self.client.take() {
            c.flush_and_shutdown();
        }
        self.active_session_id = 0;
        Ok(())
    }

    /// Abruptly terminates the underlying wire connection WITHOUT sending `LeaveRoom` or
    /// `PeerLeft` (simulating network loss / tab crash so server `PeerDisconnected` evicts the peer).
    pub fn abort_abrupt(&mut self) {
        if let Some(mut c) = self.client.take() {
            c.shutdown();
        }
        self.active_session_id = 0;
    }

    /// Reconnects this transport to `uri` while keeping the same [`RoomHandle`] and any offline
    /// CRDT edits accumulated while disconnected; anti-entropy catch-up runs on the next [`Self::pump`].
    pub fn reconnect_sync(
        &mut self,
        uri: NveWireUri,
        client_cfg: NveWireClientConfig,
        reconnect_cfg: ReconnectConfig,
        wake: Option<WireWakeCallback>,
    ) -> Result<(), SyncServerError> {
        if let Some(mut prev) = self.client.take() {
            prev.shutdown();
        }
        let client = ReconnectingWireClient::connect_sync(uri, client_cfg, reconnect_cfg, wake)?;
        self.client = Some(client);
        Ok(())
    }
}

impl Drop for WireSyncTransport {
    fn drop(&mut self) {
        self.room.clear_outbound_callback(self.outbound_cb_token);
        if let Some(mut c) = self.client.take() {
            c.shutdown();
        }
    }
}

fn install_outbound_wake(room: &RoomHandle, wake: Option<WireWakeCallback>) -> u64 {
    let Some(cb) = wake else {
        return 0;
    };
    room.set_outbound_callback(std::sync::Arc::new(move |_kind: OutboundWakeKind| {
        cb();
    }))
}
