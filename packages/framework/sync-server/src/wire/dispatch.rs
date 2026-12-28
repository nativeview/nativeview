//! Outbound wire framing, channel mapping, and bounded backpressure recovery for
//! [`crate::wire_server`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bytes::{Bytes, BytesMut};
use nativeview_sync::{OutboundChannel, OutboundPacket, RoomPolicy, SessionId};
use nativeview_wire::{NvWireServer, NvWireTransportError};
use nativeview_wire_core::{
    NV_WIRE_FLAG_DATAGRAM, NvWireChannel, NvWireHeader, NvWireKind, encode_wire_frame_into_slice,
};

use crate::registry::{PacketFate, RoomRegistry};

/// Bounded per-peer retry queue cap for reliable presence packets (`PeerLeft` / `BatchSnapshot`).
const MAX_PENDING_RELIABLE_PRESENCE_PER_PEER: usize = 64;

#[inline]
pub(crate) fn map_outbound_channel(ch: OutboundChannel) -> (NvWireChannel, NvWireKind, u8) {
    match ch {
        OutboundChannel::ReliableSync => (NvWireChannel::StateSync, NvWireKind::CrdtDelta, 0),
        OutboundChannel::ReliablePresence => (NvWireChannel::Presence, NvWireKind::Presence, 0),
        OutboundChannel::PresenceDatagram => (
            NvWireChannel::Presence,
            NvWireKind::Presence,
            NV_WIRE_FLAG_DATAGRAM,
        ),
    }
}

/// Encodes one wire frame directly into reusable `BytesMut` storage and freezes it without a
/// secondary `Vec` -> `Bytes::copy_from_slice` copy.
pub(crate) fn encode_into_bytes(
    buf: &mut BytesMut,
    header: NvWireHeader,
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
    /// Last word to sessions that are out of their room.
    refusals: HashMap<u32, Bytes>,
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
        self.refusals.remove(&sid);
    }
}

pub(crate) struct WireDispatchCtx<P: RoomPolicy + Send + 'static> {
    pub(crate) wire: Arc<NvWireServer>,
    pub(crate) registry: RoomRegistry<P>,
    pub(crate) next_seq: Arc<AtomicU32>,
    pub(crate) pending: Arc<Mutex<PendingRecovery>>,
    /// Held while deciding about packets and queueing them, so that none slips past the moment
    /// its session loses access.
    gate: Arc<Mutex<()>>,
}

impl<P: RoomPolicy + Send + 'static> Clone for WireDispatchCtx<P> {
    fn clone(&self) -> Self {
        Self {
            wire: Arc::clone(&self.wire),
            registry: self.registry.clone(),
            next_seq: Arc::clone(&self.next_seq),
            pending: Arc::clone(&self.pending),
            gate: Arc::clone(&self.gate),
        }
    }
}

impl<P: RoomPolicy + Send + 'static> WireDispatchCtx<P> {
    pub(crate) fn new(wire: Arc<NvWireServer>, registry: RoomRegistry<P>) -> Self {
        Self {
            wire,
            registry,
            next_seq: Arc::new(AtomicU32::new(1)),
            pending: Arc::new(Mutex::new(PendingRecovery::default())),
            gate: Arc::new(Mutex::new(())),
        }
    }

    fn send_outbound_packet(
        &self,
        sid: u32,
        pkt: OutboundPacket,
        buf: &mut BytesMut,
        requeue_on_backpressure: bool,
    ) -> Result<bool, NvWireTransportError> {
        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let (channel, kind, flags) = map_outbound_channel(pkt.channel);
        let Ok(payload_len) = u32::try_from(pkt.payload.len()) else {
            return Ok(false);
        };
        let header = NvWireHeader {
            channel,
            kind,
            flags,
            sequence: seq,
            payload_len: nativeview_wire_core::ByteLen(payload_len),
        };
        let Some(encoded) = encode_into_bytes(buf, header, &pkt.payload) else {
            return Ok(false);
        };
        if pkt.channel == OutboundChannel::PresenceDatagram {
            return Ok(self.wire.send_raw_datagram_to_peer(sid, encoded));
        }
        let res = self.wire.send_raw_reliable_to_peer(sid, kind, encoded);
        if matches!(res, Err(NvWireTransportError::Backpressure(_))) && requeue_on_backpressure {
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
        let _gate = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        // Another thread may have taken access away since these packets were made.
        let fates = self.registry.fates(outbound);
        for ((sid, pkt), fate) in outbound.drain(..).zip(fates) {
            match fate {
                PacketFate::Send => {
                    let _ = self.send_outbound_packet(sid.raw(), pkt, &mut encode_buf, true);
                }
                PacketFate::SendLast => self.send_refusal(sid.raw(), pkt, &mut encode_buf),
                PacketFate::Drop => {}
            }
        }
    }

    /// Withdraws everything queued for a session that is in no room, then tells it why.
    fn send_refusal(&self, sid: u32, pkt: OutboundPacket, buf: &mut BytesMut) {
        self.wire.withdraw_queued(sid, NvWireChannel::StateSync);
        self.wire.withdraw_queued(sid, NvWireChannel::Presence);
        let payload = pkt.payload.clone();
        let sent = self.send_outbound_packet(sid, pkt, buf, false);
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.remove_peer(sid);
        if matches!(sent, Err(NvWireTransportError::Backpressure(_))) {
            pending.refusals.insert(sid, payload);
        }
    }

    pub(crate) fn retry_pending_recovery(&self) {
        let gate = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let (digest_peers, mut presence_queues, refusals) = {
            let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if guard.digests.is_empty()
                && guard.reliable_presence.is_empty()
                && guard.refusals.is_empty()
            {
                return;
            }
            let digests: Vec<u32> = guard.digests.drain().collect();
            let presence = core::mem::take(&mut guard.reliable_presence);
            (digests, presence, core::mem::take(&mut guard.refusals))
        };
        self.retry_refusals(refusals);

        let mut encode_buf = BytesMut::with_capacity(1024);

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
                    Err(NvWireTransportError::Backpressure(_)) => {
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
        drop(gate);
        let mut outbound = Vec::new();
        for sync_sid in digest_peers.into_iter().filter_map(SessionId::new) {
            self.registry
                .mark_peer_needs_digest_and_drain(sync_sid, &mut outbound);
        }
        if !outbound.is_empty() {
            self.flush_outbound(&mut outbound);
        }
    }

    fn retry_refusals(&self, refusals: HashMap<u32, Bytes>) {
        let mut encode_buf = BytesMut::with_capacity(256);
        for (sid, payload) in refusals {
            let packet = OutboundPacket {
                channel: OutboundChannel::ReliableSync,
                payload: payload.clone(),
            };
            let sent = self.send_outbound_packet(sid, packet, &mut encode_buf, false);
            if matches!(sent, Err(NvWireTransportError::Backpressure(_))) {
                let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
                pending.refusals.entry(sid).or_insert(payload);
            }
        }
    }
}
