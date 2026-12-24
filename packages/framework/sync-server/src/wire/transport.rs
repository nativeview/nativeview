//! Native `ReconnectingWireClient` transport adapter ([`WireSyncTransport`]) binding a `RoomHandle`
//! to a live
//! QUIC / WebTransport / WSS [`crate::SyncWireServer`].

use std::sync::atomic::{AtomicU32, Ordering};

use nativeview_crdt::MAX_WIRE_BYTES;
use nativeview_sync::{PRESENCE_SINGLE_UPDATE_BUF_LEN, PresenceOp, SyncError, SyncFrame};
use nativeview_wire::{
    NvWireClientConfig, NvWireTransportKind, ReconnectConfig, ReconnectingWireClient,
    WireInboundItem, WireWakeCallback,
};
use nativeview_wire_core::{NvWireChannel, NvWireFrame, NvWireKind, NvWireUri};

use crate::SyncServerError;

/// Counters returned by one transport `pump` call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TransportPumpStats {
    /// Number of inbound `StateSync` `SyncFrame` messages ingested.
    pub sync_in: usize,
    /// Number of inbound `PresenceFrame` messages ingested.
    pub presence_in: usize,
    /// Number of malformed inbound frames discarded.
    pub malformed_in: usize,
    /// Number of outbound `StateSync` `SyncFrame` messages sent.
    pub sync_out: usize,
    /// Number of outbound `PresenceFrame` messages sent.
    pub presence_out: usize,
    /// `true` if the transport completed a reconnect session during this pump.
    pub reconnected: bool,
}

trait TransportRoomHandle {
    fn connect(&self);
    fn tick(&self, now_ms: u64);
    fn on_reconnect(&self);
    fn enqueue_digest(&self);
    fn disconnect(&self);
    fn ingest_sync_bytes(&self, bytes: &[u8], now_ms: u64) -> Result<(), SyncError>;
    fn ingest_presence_bytes(&self, bytes: &[u8], now_ms: u64) -> Result<usize, SyncError>;
    fn pop_sync_outbound(&self) -> Option<SyncFrame>;
    fn requeue_sync_outbound_front(&self, frame: SyncFrame);
    fn poll_presence_into(&self, now_ms: u64, dst: &mut [u8]) -> Result<Option<usize>, SyncError>;
    fn install_outbound_wake(&self, wake: Option<WireWakeCallback>) -> u64;
    fn clear_outbound_callback(&self, token: u64);
}

impl TransportRoomHandle for nativeview_sync::RoomHandle {
    fn connect(&self) {
        let _ = self.with_client_mut(|c| c.connect());
    }
    fn tick(&self, now_ms: u64) {
        let _ = self.with_client_mut(|c| c.tick(now_ms));
    }
    fn on_reconnect(&self) {
        let _ = self.with_client_mut(|c| c.on_reconnect());
    }
    fn enqueue_digest(&self) {
        let _ = self.with_client_mut(|c| c.enqueue_digest());
    }
    fn disconnect(&self) {
        let _ = self.with_client_mut(|c| c.disconnect());
    }
    fn ingest_sync_bytes(&self, bytes: &[u8], now_ms: u64) -> Result<(), SyncError> {
        nativeview_sync::RoomHandle::ingest_sync_bytes(self, bytes, MAX_WIRE_BYTES, now_ms)
    }
    fn ingest_presence_bytes(&self, bytes: &[u8], now_ms: u64) -> Result<usize, SyncError> {
        nativeview_sync::RoomHandle::ingest_presence_bytes(self, bytes, now_ms)
    }
    fn pop_sync_outbound(&self) -> Option<SyncFrame> {
        nativeview_sync::RoomHandle::pop_sync_outbound(self)
    }
    fn requeue_sync_outbound_front(&self, frame: SyncFrame) {
        nativeview_sync::RoomHandle::requeue_sync_outbound_front(self, frame);
    }
    fn poll_presence_into(&self, now_ms: u64, dst: &mut [u8]) -> Result<Option<usize>, SyncError> {
        nativeview_sync::RoomHandle::poll_presence_into(self, now_ms, dst)
    }
    fn install_outbound_wake(&self, wake: Option<WireWakeCallback>) -> u64 {
        let Some(cb) = wake else {
            return 0;
        };
        self.set_outbound_callback(std::sync::Arc::new(
            move |_kind: nativeview_sync::OutboundWakeKind| {
                cb();
            },
        ))
    }
    fn clear_outbound_callback(&self, token: u64) {
        nativeview_sync::RoomHandle::clear_outbound_callback(self, token);
    }
}

struct WireSyncTransportInner<R: TransportRoomHandle> {
    client: Option<ReconnectingWireClient>,
    room: R,
    outbound_cb_token: u64,
    wire_seq: AtomicU32,
    ever_connected: bool,
    active_session_id: u64,
    presence_buf: [u8; PRESENCE_SINGLE_UPDATE_BUF_LEN],
    sync_buf: Vec<u8>,
}

impl<R: TransportRoomHandle> WireSyncTransportInner<R> {
    fn connect_sync(
        room: R,
        uri: NvWireUri,
        client_cfg: NvWireClientConfig,
        reconnect_cfg: ReconnectConfig,
        wake: Option<WireWakeCallback>,
    ) -> Result<Self, SyncServerError> {
        let outbound_cb_token = room.install_outbound_wake(wake.clone());
        let client =
            match ReconnectingWireClient::connect_sync(uri, client_cfg, reconnect_cfg, wake) {
                Ok(c) => c,
                Err(e) => {
                    room.clear_outbound_callback(outbound_cb_token);
                    return Err(e.into());
                }
            };
        Ok(Self::from_parts(room, Some(client), outbound_cb_token))
    }

    fn spawn(
        room: R,
        uri: NvWireUri,
        client_cfg: NvWireClientConfig,
        reconnect_cfg: ReconnectConfig,
        wake: Option<WireWakeCallback>,
    ) -> Result<Self, SyncServerError> {
        let outbound_cb_token = room.install_outbound_wake(wake.clone());
        let client = match ReconnectingWireClient::spawn(uri, client_cfg, reconnect_cfg, wake) {
            Ok(c) => c,
            Err(e) => {
                room.clear_outbound_callback(outbound_cb_token);
                return Err(e.into());
            }
        };
        Ok(Self::from_parts(room, Some(client), outbound_cb_token))
    }

    fn from_parts(room: R, client: Option<ReconnectingWireClient>, outbound_cb_token: u64) -> Self {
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

    fn pump(&mut self, now_ms: u64) -> Result<TransportPumpStats, SyncServerError> {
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
                    if is_reconnect {
                        self.room.on_reconnect();
                    } else {
                        self.room.connect();
                    }
                }
                WireInboundItem::Overflowed { .. } => {
                    self.room.enqueue_digest();
                }
                WireInboundItem::Frame { frame, .. } => match frame.kind {
                    NvWireKind::CrdtDelta => {
                        match self.room.ingest_sync_bytes(&frame.payload, now_ms) {
                            Ok(()) => stats.sync_in += 1,
                            Err(_) => stats.malformed_in += 1,
                        }
                    }
                    NvWireKind::Presence => {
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

        self.room.tick(now_ms);
        while let Some(sf) = self.room.pop_sync_outbound() {
            sf.encode_into(&mut self.sync_buf)?;
            let seq = self.wire_seq.fetch_add(1, Ordering::Relaxed);
            let wf = NvWireFrame::new(NvWireKind::CrdtDelta, seq, self.sync_buf.clone())
                .with_channel(NvWireChannel::StateSync);
            if client.send_frame(wf).is_err() {
                self.room.requeue_sync_outbound_front(sf);
                break;
            }
            stats.sync_out += 1;
        }

        if let Some(plen) = self
            .room
            .poll_presence_into(now_ms, &mut self.presence_buf)?
        {
            let payload = &self.presence_buf[..plen];
            let is_leaving = payload.get(1).copied() == Some(PresenceOp::PeerLeft as u8);
            let seq = self.wire_seq.fetch_add(1, Ordering::Relaxed);
            let wf = NvWireFrame::new(NvWireKind::Presence, seq, payload.to_vec())
                .with_channel(NvWireChannel::Presence);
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

    fn disconnect_graceful(&mut self, now_ms: u64) -> Result<(), SyncServerError> {
        self.room.disconnect();
        let _ = self.pump(now_ms);
        if let Some(mut c) = self.client.take() {
            c.flush_and_shutdown();
        }
        self.active_session_id = 0;
        Ok(())
    }

    fn abort_abrupt(&mut self) {
        if let Some(mut c) = self.client.take() {
            c.shutdown();
        }
        self.active_session_id = 0;
    }

    fn reconnect_sync(
        &mut self,
        uri: NvWireUri,
        client_cfg: NvWireClientConfig,
        reconnect_cfg: ReconnectConfig,
        wake: Option<WireWakeCallback>,
    ) -> Result<(), SyncServerError> {
        if let Some(mut prev) = self.client.take() {
            prev.shutdown();
        }
        self.active_session_id = 0;
        let old_token = core::mem::replace(&mut self.outbound_cb_token, 0);
        self.room.clear_outbound_callback(old_token);
        let new_token = self.room.install_outbound_wake(wake.clone());
        let client =
            match ReconnectingWireClient::connect_sync(uri, client_cfg, reconnect_cfg, wake) {
                Ok(c) => c,
                Err(e) => {
                    self.room.clear_outbound_callback(new_token);
                    return Err(e.into());
                }
            };
        self.outbound_cb_token = new_token;
        self.client = Some(client);
        Ok(())
    }
}

impl<R: TransportRoomHandle> Drop for WireSyncTransportInner<R> {
    fn drop(&mut self) {
        self.room.clear_outbound_callback(self.outbound_cb_token);
        if let Some(mut c) = self.client.take() {
            c.shutdown();
        }
    }
}

macro_rules! impl_wire_transport_wrapper {
    ($(#[$meta:meta])* $name:ident, $room:ty) => {
        $(#[$meta])*
        pub struct $name(WireSyncTransportInner<$room>);

        impl $name {
            /// Connects synchronously for the initial `Hello`/`HelloAck`, installs wake plumbing,
            /// and prepares the room for immediate `JoinRoom` exchange on [`Self::pump`].
            pub fn connect_sync(
                room: $room,
                uri: NvWireUri,
                client_cfg: NvWireClientConfig,
                reconnect_cfg: ReconnectConfig,
                wake: Option<WireWakeCallback>,
            ) -> Result<Self, SyncServerError> {
                Ok(Self(WireSyncTransportInner::connect_sync(
                    room,
                    uri,
                    client_cfg,
                    reconnect_cfg,
                    wake,
                )?))
            }

            /// Spawns a non-blocking auto-reconnecting transport bound to `room`.
            pub fn spawn(
                room: $room,
                uri: NvWireUri,
                client_cfg: NvWireClientConfig,
                reconnect_cfg: ReconnectConfig,
                wake: Option<WireWakeCallback>,
            ) -> Result<Self, SyncServerError> {
                Ok(Self(WireSyncTransportInner::spawn(
                    room,
                    uri,
                    client_cfg,
                    reconnect_cfg,
                    wake,
                )?))
            }

            /// Returns a reference to the bound room handle.
            #[inline]
            pub fn room(&self) -> &$room {
                &self.0.room
            }

            /// Returns `true` while the underlying wire connection is established.
            #[inline]
            pub fn is_connected(&self) -> bool {
                self.0
                    .client
                    .as_ref()
                    .is_some_and(ReconnectingWireClient::is_connected)
            }

            /// Returns the currently active wire transport kind (`Quic`, `WebSocket`, etc.).
            #[inline]
            pub fn transport_kind(&self) -> NvWireTransportKind {
                self.0
                    .client
                    .as_ref()
                    .map_or(NvWireTransportKind::Auto, ReconnectingWireClient::transport_kind)
            }

            /// Returns the server-assigned wire session ID (`0` when disconnected).
            #[inline]
            pub fn server_session_id(&self) -> u32 {
                self.0
                    .client
                    .as_ref()
                    .map_or(0, ReconnectingWireClient::session_id)
            }

            /// Returns the cumulative count of completed transport reconnects.
            #[inline]
            pub fn reconnect_count(&self) -> u64 {
                self.0
                    .client
                    .as_ref()
                    .map_or(0, ReconnectingWireClient::reconnect_count)
            }

            /// Returns a reference to the underlying [`ReconnectingWireClient`], if active.
            #[inline]
            pub fn client(&self) -> Option<&ReconnectingWireClient> {
                self.0.client.as_ref()
            }

            /// Drives one non-blocking inbound + outbound pump cycle.
            pub fn pump(&mut self, now_ms: u64) -> Result<TransportPumpStats, SyncServerError> {
                self.0.pump(now_ms)
            }

            /// Gracefully leaves the room (`LeaveRoom` + reliable `PeerLeft`), flushes outbound
            /// frames in FIFO order, and closes the underlying transport without discarding
            /// offline CRDT state.
            pub fn disconnect_graceful(&mut self, now_ms: u64) -> Result<(), SyncServerError> {
                self.0.disconnect_graceful(now_ms)
            }

            /// Abruptly terminates the underlying wire connection WITHOUT sending `LeaveRoom` or
            /// `PeerLeft`.
            pub fn abort_abrupt(&mut self) {
                self.0.abort_abrupt();
            }

            /// Reconnects this transport to `uri` while keeping the same room handle and any
            /// offline CRDT edits accumulated while disconnected.
            pub fn reconnect_sync(
                &mut self,
                uri: NvWireUri,
                client_cfg: NvWireClientConfig,
                reconnect_cfg: ReconnectConfig,
                wake: Option<WireWakeCallback>,
            ) -> Result<(), SyncServerError> {
                self.0
                    .reconnect_sync(uri, client_cfg, reconnect_cfg, wake)
            }
        }
    };
}

impl_wire_transport_wrapper!(
    /// Native CRDT multiplayer transport adapter connecting a [`nativeview_sync::RoomHandle`]
    /// over [`ReconnectingWireClient`].
    WireSyncTransport,
    nativeview_sync::RoomHandle
);
