//! Scene broadcast, inbound receive, and shutdown methods for [`NvWireServer`].

use std::sync::atomic::Ordering;
use std::time::Duration;

use bytes::Bytes;

use nativeview_wire_core::{
    NvWireChannel, NvWireFrame, NvWireKind, NV_WIRE_FLAG_DATAGRAM, NV_WIRE_FLAG_XXH64,
};

use super::runtime::NvWireServer;
use super::state::PeerDatagramSink;
use crate::framing::{build_wire_header, encode_wire_frame_bytes, encode_wire_frame_parts};
use crate::{NvWireInboundMessage, NvWireTransportError};

impl NvWireServer {
    /// Broadcasts an unreliable RFC 9221 datagram (direct on QUIC/WT, 1-slot coalesced on WSS/WS)
    /// directly from `frame.payload` with zero intermediate `NvWireFrame` clone.
    pub fn broadcast_datagram(&self, frame: &NvWireFrame) -> Result<usize, NvWireTransportError> {
        let mut header = frame.header()?;
        header.flags |= NV_WIRE_FLAG_DATAGRAM;
        if self.peer_count() == 0 {
            return Ok(0);
        }
        let encoded = encode_wire_frame_bytes(header, &frame.payload)?;
        Ok(self.broadcast_raw_datagram(encoded))
    }

    /// Sends one pre-encoded unreliable datagram directly to `session_id` (direct
    /// `conn.send_datagram` on QUIC/WebTransport, 1-slot coalesced `LatestBytesSlot` on WSS/WS).
    pub fn send_raw_datagram_to_peer(&self, session_id: u32, encoded: Bytes) -> bool {
        let len = encoded.len() as u64;
        let sink = {
            let table = self.state.peers.lock().unwrap_or_else(|e| e.into_inner());
            table.active.get(&session_id).map(|p| p.datagram_sink.clone())
        };
        let Some(sink) = sink else {
            return false;
        };
        if sink.send_datagram(encoded) {
            self.state
                .coalesced_presence
                .fetch_add(1, Ordering::Relaxed);
        }
        self.state.datagrams_sent.fetch_add(1, Ordering::Relaxed);
        self.state.wire_bytes_tx.fetch_add(len, Ordering::Relaxed);
        true
    }

    /// Withdraws every frame of `channel` that still waits here for `session_id`, for example
    /// because the peer lost access to what they contain. Frames sent after this call go out.
    ///
    /// A frame already handed to the transport cannot be called back.
    pub fn withdraw_queued(&self, session_id: u32, channel: NvWireChannel) {
        let mailbox = {
            let table = self.state.peers.lock().unwrap_or_else(|e| e.into_inner());
            let Some(peer) = table.active.get(&session_id) else {
                return;
            };
            peer.reliable_tx.withdraw(channel);
            peer.datagram_sink.ws_mailbox()
        };
        if channel == NvWireChannel::Presence
            && let Some(mailbox) = mailbox
        {
            let _ = mailbox.take();
        }
    }

    /// Sends an unreliable RFC 9221 datagram to a single peer (1-slot coalesced on WSS/WS)
    /// without cloning `frame`.
    pub fn send_datagram_to_peer(
        &self,
        session_id: u32,
        frame: &NvWireFrame,
    ) -> Result<bool, NvWireTransportError> {
        let mut header = frame.header()?;
        header.flags |= NV_WIRE_FLAG_DATAGRAM;
        let encoded = encode_wire_frame_bytes(header, &frame.payload)?;
        Ok(self.send_raw_datagram_to_peer(session_id, encoded))
    }

    /// Broadcasts one pre-encoded unreliable datagram (`Bytes`) to all connected peers.
    pub fn broadcast_raw_datagram(&self, encoded: Bytes) -> usize {
        const INLINE_SINKS: usize = 8;
        let len = encoded.len();
        let mut inline: [Option<PeerDatagramSink>; INLINE_SINKS] = [const { None }; INLINE_SINKS];
        let mut inline_len = 0usize;
        let mut overflow: Vec<PeerDatagramSink> = Vec::new();
        {
            let table = self.state.peers.lock().unwrap_or_else(|e| e.into_inner());
            if table.active.len() <= INLINE_SINKS {
                for p in table.active.values() {
                    inline[inline_len] = Some(p.datagram_sink.clone());
                    inline_len += 1;
                }
            } else {
                overflow = table.active.values().map(|p| p.datagram_sink.clone()).collect();
            }
        }
        let mut delivered = 0usize;
        let mut coalesced = 0u64;
        if overflow.is_empty() {
            for sink in inline[..inline_len].iter_mut().filter_map(Option::take) {
                if sink.send_datagram(encoded.clone()) {
                    coalesced += 1;
                }
                delivered += 1;
            }
        } else {
            for sink in overflow {
                if sink.send_datagram(encoded.clone()) {
                    coalesced += 1;
                }
                delivered += 1;
            }
        }
        if delivered > 0 {
            self.state.datagrams_sent.fetch_add(delivered as u64, Ordering::Relaxed);
            self.state.wire_bytes_tx.fetch_add((len * delivered) as u64, Ordering::Relaxed);
        }
        if coalesced > 0 {
            self.state.coalesced_presence.fetch_add(coalesced, Ordering::Relaxed);
        }
        delivered
    }

    /// Broadcasts a full `NV02` `SceneKeyframe` on `UiScene` to all connected peers directly from
    /// `nv02_keyframe` (single allocation into `Bytes`, zero intermediate `Vec<u8>`).
    pub fn broadcast_scene_keyframe(
        &self,
        sequence: u32,
        nv02_keyframe: &[u8],
    ) -> Result<usize, NvWireTransportError> {
        let encoded = encode_wire_frame_parts(
            NvWireChannel::UiScene,
            NvWireKind::SceneKeyframe,
            NV_WIRE_FLAG_XXH64,
            sequence,
            nv02_keyframe,
        )?;
        Ok(self.broadcast_encoded_reliable(NvWireKind::SceneKeyframe, encoded))
    }

    /// Broadcasts an incremental `NV02` `CommandDelta` on `UiScene` to all connected peers directly
    /// from `command_bytes` (zero intermediate `Vec<u8>`).
    pub fn broadcast_command_delta(
        &self,
        sequence: u32,
        command_bytes: &[u8],
    ) -> Result<usize, NvWireTransportError> {
        let header = build_wire_header(
            NvWireChannel::UiScene,
            NvWireKind::CommandDelta,
            NV_WIRE_FLAG_XXH64,
            sequence,
            command_bytes.len(),
        )?;
        if self.peer_count() == 0 {
            self.mark_command_delta_without_peers();
            return Ok(0);
        }
        let encoded = encode_wire_frame_bytes(header, command_bytes)?;
        Ok(self.broadcast_encoded_reliable(NvWireKind::CommandDelta, encoded))
    }

    /// Non-blocking pop of the next authenticated inbound message from any peer.
    pub fn try_recv_inbound(&self) -> Option<NvWireInboundMessage> {
        self.inbound_rx.try_recv().ok()
    }

    /// Blocks up to `timeout` waiting for the next authenticated inbound message.
    pub fn recv_inbound_timeout(&self, timeout: Duration) -> Option<NvWireInboundMessage> {
        self.inbound_rx.recv_timeout(timeout).ok()
    }

    /// Awaits the next authenticated inbound message up to `timeout`.
    pub async fn recv_inbound_async(&self, timeout: Duration) -> Option<NvWireInboundMessage> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.state.inbound_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if let Ok(msg) = self.inbound_rx.try_recv() {
                return Some(msg);
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return self.inbound_rx.try_recv().ok();
            }
        }
    }

    /// Initiates graceful server shutdown and closes the QUIC/WebTransport endpoint.
    pub fn shutdown(&self) {
        self.state.shutdown.store(true, Ordering::Release);
        self.state.shutdown_notify.notify_waiters();
        let _ = self._shutdown_tx.send(true);
        self.quic_endpoint.close(0u32.into(), b"server shutdown");
    }
}

impl Drop for NvWireServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}
