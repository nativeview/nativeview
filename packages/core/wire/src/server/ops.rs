//! Scene broadcast, inbound receive, and shutdown methods for [`NvWireServer`].

use std::sync::atomic::Ordering;
use std::time::Duration;

use nativeview_wire_core::{
    NvWireChannel, NvWireFrame, NvWireKind, NV_WIRE_FLAG_DATAGRAM, NV_WIRE_FLAG_XXH64,
};

use super::runtime::NvWireServer;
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
