//! Outbound wire framing, channel mapping, and bounded backpressure recovery for
//! [`crate::wire_server`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bytes::{Bytes, BytesMut};
use nve_sync::{OutboundChannel, OutboundPacket, RoomPolicy, SessionId};
use nve_wire::{NveWireServer, NveWireTransportError};
use nve_wire_core::{
    encode_wire_frame_into_slice, NveWireChannel, NveWireHeader, NveWireKind,
    NVE_WIRE_FLAG_DATAGRAM,
};

use crate::registry::RoomRegistry;

/// Bounded per-peer retry queue cap for reliable presence packets (`PeerLeft` / `BatchSnapshot`).
const MAX_PENDING_RELIABLE_PRESENCE_PER_PEER: usize = 64;

#[inline]
pub(crate) fn map_outbound_channel(ch: OutboundChannel) -> (NveWireChannel, NveWireKind, u8) {
    match ch {
        OutboundChannel::ReliableSync => (NveWireChannel::StateSync, NveWireKind::CrdtDelta, 0),
        OutboundChannel::ReliablePresence => (NveWireChannel::Presence, NveWireKind::Presence, 0),
        OutboundChannel::PresenceDatagram => (
            NveWireChannel::Presence,
            NveWireKind::Presence,
            NVE_WIRE_FLAG_DATAGRAM,
        ),
    }
}

/// Encodes one wire frame directly into reusable `BytesMut` storage and freezes it without a
/// secondary `Vec` -> `Bytes::copy_from_slice` copy.
pub(crate) fn encode_into_bytes(
    buf: &mut BytesMut,
    header: NveWireHeader,
    payload: &[u8],
) -> Option<Bytes> {
    let total = header.total_wire_len();
    buf.clear();
    buf.resize(total, 0);
    encode_wire_frame_into_slice(header, payload, buf).ok()?;
    Some(buf.split().freeze())
}

#[derive(Default)]
pub(crate) struct PendingRecovery {
    digests: HashSet<u32>,
    reliable_presence: HashMap<u32, VecDeque<Bytes>>,
}

impl PendingRecovery {
    fn queue_digest(&mut self, sid: u32) {
        self.digests.insert(sid);
    }

    fn queue_reliable_presence(&mut self, sid: u32, payload: Bytes) {
        let queue = self.reliable_presence.entry(sid).or_default();
        if queue.len() >= MAX_PENDING_RELIABLE_PRESENCE_PER_PEER {
            let _ = queue.pop_front();
        }
        queue.push_back(payload);
    }

    pub(crate) fn remove_peer(&mut self, sid: u32) {
        self.digests.remove(&sid);
        self.reliable_presence.remove(&sid);
    }
}

pub(crate) struct WireDispatchCtx<P: RoomPolicy + Send + 'static> {
    pub(crate) wire: Arc<NveWireServer>,
    pub(crate) registry: RoomRegistry<P>,
    pub(crate) next_seq: Arc<AtomicU32>,
    pub(crate) pending: Arc<Mutex<PendingRecovery>>,
}

impl<P: RoomPolicy + Send + 'static> Clone for WireDispatchCtx<P> {
    fn clone(&self) -> Self {
        Self {
            wire: Arc::clone(&self.wire),
            registry: self.registry.clone(),
            next_seq: Arc::clone(&self.next_seq),
            pending: Arc::clone(&self.pending),
        }
    }
}

impl<P: RoomPolicy + Send + 'static> WireDispatchCtx<P> {
    pub(crate) fn new(wire: Arc<NveWireServer>, registry: RoomRegistry<P>) -> Self {
        Self {
            wire,
            registry,
            next_seq: Arc::new(AtomicU32::new(1)),
            pending: Arc::new(Mutex::new(PendingRecovery::default())),
        }
    }

    fn send_outbound_packet(
        &self,
        sid: u32,
        pkt: OutboundPacket,
        buf: &mut BytesMut,
        requeue_on_backpressure: bool,
    ) -> Result<bool, NveWireTransportError> {
        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let (channel, kind, flags) = map_outbound_channel(pkt.channel);
        let Ok(payload_len) = u32::try_from(pkt.payload.len()) else {
            return Ok(false);
        };
        let header = NveWireHeader {
            channel,
            kind,
            flags,
            sequence: seq,
            payload_len,
        };
        let Some(encoded) = encode_into_bytes(buf, header, &pkt.payload) else {
            return Ok(false);
        };
        if pkt.channel == OutboundChannel::PresenceDatagram {
            return Ok(self.wire.send_raw_datagram_to_peer(sid, encoded));
        }
        let res = self.wire.send_raw_reliable_to_peer(sid, kind, encoded);
        if matches!(res, Err(NveWireTransportError::Backpressure(_))) && requeue_on_backpressure {
            let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            match pkt.channel {
                OutboundChannel::ReliableSync => {
                    let _ = self.wire.take_peer_needs_digest(sid);
                    guard.queue_digest(sid);
                }
                OutboundChannel::ReliablePresence => {
                    guard.queue_reliable_presence(sid, pkt.payload);
                }
                OutboundChannel::PresenceDatagram => {}
            }
        }
        res
    }

    pub(crate) fn flush_outbound(&self, outbound: &mut Vec<(SessionId, OutboundPacket)>) {
        let mut encode_buf = BytesMut::with_capacity(1024);
        for (sid, pkt) in outbound.drain(..) {
            let _ = self.send_outbound_packet(sid.raw(), pkt, &mut encode_buf, true);
        }
    }

    pub(crate) fn retry_pending_recovery(&self) {
        let (digest_peers, mut presence_queues) = {
            let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if guard.digests.is_empty() && guard.reliable_presence.is_empty() {
                return;
            }
            let digests: Vec<u32> = guard.digests.drain().collect();
            let presence = core::mem::take(&mut guard.reliable_presence);
            (digests, presence)
        };

        let mut encode_buf = BytesMut::with_capacity(1024);
        let mut outbound = Vec::new();

        // 1. Retry reliable presence packets (`PeerLeft` / `BatchSnapshot`) on the `Presence` lane.
        for (sid, mut queue) in presence_queues.drain() {
            while let Some(payload) = queue.pop_front() {
                let pkt = OutboundPacket {
                    channel: OutboundChannel::ReliablePresence,
                    payload: payload.clone(),
                };
                match self.send_outbound_packet(sid, pkt, &mut encode_buf, false) {
                    Ok(true) => {}
                    Ok(false) => {
                        queue.clear();
                        break;
                    }
                    Err(NveWireTransportError::Backpressure(_)) => {
                        queue.push_front(payload);
                        let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
                        let entry = guard.reliable_presence.entry(sid).or_default();
                        while let Some(rem) = queue.pop_back() {
                            entry.push_front(rem);
                        }
                        while entry.len() > MAX_PENDING_RELIABLE_PRESENCE_PER_PEER {
                            let _ = entry.pop_front();
                        }
                        break;
                    }
                    Err(_) => {
                        queue.clear();
                        break;
                    }
                }
            }
        }

        // 2. Retry anti-entropy digests using the unified channel mapper (preserving `Presence` vs
        //    `StateSync` lanes if `drain_peer_outbound` yields mixed packets).
        for sid in digest_peers {
            let Some(sync_sid) = SessionId::new(sid) else {
                continue;
            };
            outbound.clear();
            self.registry
                .mark_peer_needs_digest_and_drain(sync_sid, &mut outbound);
            for (_, pkt) in outbound.drain(..) {
                let _ = self.send_outbound_packet(sid, pkt, &mut encode_buf, true);
            }
        }
    }
}
