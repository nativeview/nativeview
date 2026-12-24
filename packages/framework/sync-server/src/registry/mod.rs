//! Multi-room registry ([`RoomRegistry`]) coordinating authoritative `nativeview-sync::Room` instances,
//! zero-allocation 20–30 Hz presence ticks ([`SyncPresenceTickScratch`]), CRDT peer routing,
//! abrupt disconnect eviction, horizontal [`crate::broker::RoomBroker`] bridging, and
//! presence-isolated subscriptions for server-side `UiHostSession`s.

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::hash::BuildHasher;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use bytes::Bytes;
use nativeview_crdt::{CrdtRecord, PeerId, VersionVector, MAX_WIRE_BYTES};
use nativeview_sync::{
    AllowAllPolicy, OutboundChannel, OutboundPacket, PresenceFrameView, PresenceOp, Room,
    RoomConfig, RoomId, RoomPolicy, SessionId, SyncBody, SyncDoc, SyncError, SyncFrame,
    SyncRejectReason,
};
use nativeview_wire_core::{
    encode_wire_frame_into_vec, NvWireChannel, NvWireHeader, NvWireKind, NV_WIRE_FLAG_DATAGRAM,
};

mod broker_bridge;
mod encode;
mod ui_sub;

pub(crate) use self::broker_bridge::WireOutboundHookGuard;
pub use self::encode::{
    current_epoch_ms, PresenceSubscription, RoomUiEvent, SyncPresenceTickScratch,
};
pub use self::ui_sub::UiRoomSubscription;
use self::encode::{
    encode_peer_left_bytes, encode_ui_delta_bytes, notify_ui_presence,
    notify_ui_presence_if_interested, notify_ui_sync, UiSubscriber,
};
use crate::broker::{RoomBroker, RoomBrokerKind};
use crate::SyncServerError;

/// Draws a per-registry 16-bit prefix in `0..=0xFFFE` (strictly excluding `0xFFFF`, which is
/// reserved for `RESERVED_SERVER_NODE_PEER_MIN..=u64::MAX` node `server_peer_id`s).
///
/// Combines a process-wide OS CSPRNG base with a monotonic per-registry counter so registries
/// in the same process are guaranteed strictly disjoint and separate processes/nodes are
/// CSPRNG-separated across 65,535 prefixes.
fn next_host_peer_prefix() -> u64 {
    static BASE_PREFIX: OnceLock<u64> = OnceLock::new();
    static NEXT_REGISTRY_SEQ: AtomicU64 = AtomicU64::new(0);
    let base = *BASE_PREFIX.get_or_init(|| RandomState::new().hash_one(0x9E37_79B9_7F4A_7C15u64));
    let seq = NEXT_REGISTRY_SEQ.fetch_add(1, Ordering::Relaxed);
    base.wrapping_add(seq) % 0xFFFF
}

pub(crate) struct RoomEntry<P: RoomPolicy> {
    pub(crate) room: Room<P>,
    pub(crate) ui_subs: Vec<UiSubscriber>,
    pub(crate) last_resync_snapshot: Option<(u64, u64)>,
    pub(crate) last_resync_request_ms: Option<u64>,
    pub(crate) needs_broker_resync: bool,
}

pub(crate) struct RegistryInner<P: RoomPolicy> {
    pub(crate) rooms: HashMap<RoomId, RoomEntry<P>>,
    pub(crate) session_to_room: HashMap<SessionId, RoomId>,
}

pub(crate) struct BrokerAttachment {
    pub(crate) attachment_id: u64,
    pub(crate) node_id: u64,
    pub(crate) broker: Arc<dyn RoomBroker>,
}

pub(crate) type WireOutboundHook =
    Arc<dyn Fn(&mut Vec<(SessionId, OutboundPacket)>) + Send + Sync>;

pub(crate) struct RegistryShared<P: RoomPolicy + Send + 'static> {
    pub(crate) inner: Mutex<RegistryInner<P>>,
    pub(crate) host_peer_prefix: u64,
    pub(crate) next_sub_id: AtomicU64,
    pub(crate) next_host_peer_offset: AtomicU64,
    next_presence_seq: AtomicU32,
    pub(crate) next_attachment_id: AtomicU64,
    pub(crate) broker_attached: AtomicBool,
    pub(crate) broker: Mutex<Option<BrokerAttachment>>,
    pub(crate) wire_outbound_hook: Mutex<Option<(u64, WireOutboundHook)>>,
}

/// Thread-safe multi-room registry owning authoritative `nativeview-sync::Room` instances and routing
/// CRDT mutations, presence ticks, disconnect evictions, horizontal room broker fanout, and
/// server-side UI subscriptions.
pub struct RoomRegistry<P: RoomPolicy + Send + 'static = AllowAllPolicy> {
    pub(crate) shared: Arc<RegistryShared<P>>,
}

impl<P: RoomPolicy + Send + 'static> Clone for RoomRegistry<P> {
    fn clone(&self) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl Default for RoomRegistry<AllowAllPolicy> {
    fn default() -> Self {
        Self::new()
    }
}

impl RoomRegistry<AllowAllPolicy> {
    /// Creates an empty [`RoomRegistry`] whose rooms use [`AllowAllPolicy`].
    pub fn new() -> Self {
        Self::with_rooms()
    }

    /// Creates or replaces a room for `config.room_id` using [`AllowAllPolicy`].
    pub fn create_default_room(&self, config: RoomConfig) -> RoomId {
        self.create_room(config, AllowAllPolicy)
    }
}

impl<P: RoomPolicy + Send + 'static> RoomRegistry<P> {
    /// Creates an empty [`RoomRegistry`] parameterized by custom policy `P`.
    pub fn with_rooms() -> Self {
        Self {
            shared: Arc::new(RegistryShared {
                inner: Mutex::new(RegistryInner {
                    rooms: HashMap::new(),
                    session_to_room: HashMap::new(),
                }),
                host_peer_prefix: next_host_peer_prefix(),
                next_sub_id: AtomicU64::new(1),
                next_host_peer_offset: AtomicU64::new(0),
                next_presence_seq: AtomicU32::new(1),
                next_attachment_id: AtomicU64::new(1),
                broker_attached: AtomicBool::new(false),
                broker: Mutex::new(None),
                wire_outbound_hook: Mutex::new(None),
            }),
        }
    }

    /// Creates or replaces a room for `config.room_id` governed by `policy`.
    pub fn create_room(&self, config: RoomConfig, policy: P) -> RoomId {
        let room_id = config.room_id;
        let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.rooms.insert(
            room_id,
            RoomEntry {
                room: Room::with_policy(config, policy),
                ui_subs: Vec::new(),
                last_resync_snapshot: None,
                last_resync_request_ms: None,
                needs_broker_resync: false,
            },
        );
        room_id
    }

    /// Returns `true` if `room_id` is currently registered.
    pub fn has_room(&self, room_id: RoomId) -> bool {
        self.shared
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rooms
            .contains_key(&room_id)
    }

    /// Returns the number of joined wire peers in `room_id` (`0` if the room does not exist).
    pub fn room_peer_count(&self, room_id: RoomId) -> usize {
        self.shared
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rooms
            .get(&room_id)
            .map_or(0, |e| e.room.peer_count())
    }

    /// Snapshots joined CRDT peer session IDs for `room_id` into `out` (reusing capacity).
    pub fn room_sessions_into(&self, room_id: RoomId, out: &mut Vec<SessionId>) {
        out.clear();
        let guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.rooms.get(&room_id) {
            out.extend(entry.room.joined_sessions());
        }
    }

    /// Runs a read-only closure against `room_id`'s authoritative [`SyncDoc`].
    pub fn with_room_doc<R>(&self, room_id: RoomId, f: impl FnOnce(&SyncDoc) -> R) -> Option<R> {
        let guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.rooms.get(&room_id).map(|e| f(e.room.doc()))
    }

    /// Runs a read-only closure against `room_id`'s authoritative [`PresenceTable`].
    pub fn with_room_presence<R>(
        &self,
        room_id: RoomId,
        f: impl FnOnce(&nativeview_sync::PresenceTable) -> R,
    ) -> Option<R> {
        let guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.rooms.get(&room_id).map(|e| f(e.room.presence()))
    }

    /// Applies server-originated mutations directly to `room_id`'s authoritative `SyncDoc`
    /// (e.g. from an HTTP `POST` `FormRoute` action), broadcasts 1 ref-counted `Bytes` `SyncDelta`
    /// to all CRDT peers, wakes all subscribed `UiHostSession`s, publishes to any attached
    /// [`RoomBroker`], and drains outbound packets.
    pub fn mutate_room_doc(
        &self,
        room_id: RoomId,
        f: impl FnOnce(&mut SyncDoc) -> Result<Vec<CrdtRecord>, SyncError>,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<usize, SyncServerError> {
        let has_broker = self.has_broker();
        let (count, broker_delta) = {
            let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
            let entry = guard
                .rooms
                .get_mut(&room_id)
                .ok_or(SyncServerError::RoomNotFound(room_id))?;

            let records = f(entry.room.doc_mut())?;
            let count = records.len();
            if count == 0 {
                return Ok(0);
            }

            let ui_bytes = encode_ui_delta_bytes(
                room_id,
                entry.room.room_epoch(),
                entry.room.doc().local_peer(),
                entry.room.doc().version_vector().clone(),
                records.clone(),
            )?;
            let broker_delta = has_broker.then(|| ui_bytes.clone());
            entry.room.broadcast_server_records(records)?;
            let _ = entry.room.drain_all_outbound(outbound);
            notify_ui_sync(&mut entry.ui_subs, ui_bytes, None);
            (count, broker_delta)
        };
        if let Some(bytes) = broker_delta {
            self.publish_broker_packet(RoomBrokerKind::CrdtDelta, room_id, &bytes);
        }
        Ok(count)
    }

    /// Merges server-side `UiHostSession` records (produced by `RoomProvider` sync hooks) into
    /// `room_id`'s authoritative `SyncDoc`, broadcasts 1 ref-counted `Bytes` `SyncDelta` to CRDT
    /// peers, wakes all sibling `UiHostSession`s (`sub_id != exclude_sub_id`), publishes to any
    /// attached [`RoomBroker`], and drains outbound.
    pub fn commit_host_records(
        &self,
        room_id: RoomId,
        host_peer: PeerId,
        records: Vec<CrdtRecord>,
        exclude_sub_id: Option<u64>,
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<usize, SyncServerError> {
        if records.is_empty() {
            return Ok(0);
        }
        let has_broker = self.has_broker();
        let (count, broker_delta) = {
            let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
            let entry = guard
                .rooms
                .get_mut(&room_id)
                .ok_or(SyncServerError::RoomNotFound(room_id))?;

            let mut vv = VersionVector::new();
            for rec in &records {
                vv.observe(rec.op_ids().last());
            }
            let delta =
                nativeview_crdt::NvCrdtDelta::new(host_peer, vv.clone(), records.clone());
            let _ = entry
                .room
                .doc_mut()
                .apply_delta_with_frontier(&delta, now_ms, false)?;
            let count = records.len();
            let ui_bytes = encode_ui_delta_bytes(
                room_id,
                entry.room.room_epoch(),
                host_peer,
                vv,
                records.clone(),
            )?;
            let broker_delta = has_broker.then(|| ui_bytes.clone());
            entry.room.broadcast_server_records_from(host_peer, records)?;
            let _ = entry.room.drain_all_outbound(outbound);
            notify_ui_sync(&mut entry.ui_subs, ui_bytes, exclude_sub_id);
            (count, broker_delta)
        };
        if let Some(bytes) = broker_delta {
            self.publish_broker_packet(RoomBrokerKind::CrdtDelta, room_id, &bytes);
        }
        Ok(count)
    }

    /// Processes an incoming `StateSync` `SyncFrame` payload from `session_id`, draining outbound
    /// packets, waking subscribed `UiHostSession`s and publishing accepted deltas/leaves to any
    /// attached [`RoomBroker`], and cleanly evicting prior room membership on room switch.
    pub fn handle_sync_frame_bytes(
        &self,
        session_id: SessionId,
        payload: &[u8],
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<RoomId, SyncServerError> {
        // Whoever cannot join has to hear it, or it waits for an answer for good.
        let refuse = |reason, outbound: &mut Vec<_>| {
            outbound.extend(SyncFrame::refuse_join(payload, reason).map(|refusal| {
                let packet = OutboundPacket {
                    channel: OutboundChannel::ReliableSync,
                    payload: Bytes::from(refusal),
                };
                (session_id, packet)
            }));
        };
        let frame = match SyncFrame::decode(payload, MAX_WIRE_BYTES) {
            Ok(frame) => frame,
            Err(error) => {
                if let SyncError::UnsupportedVersion(_) = error {
                    refuse(SyncRejectReason::UnsupportedVersion, outbound);
                }
                return Err(error.into());
            }
        };
        let room_id = frame.room_id;
        let join_peer_id = match &frame.body {
            SyncBody::JoinRoom { peer_id, .. } => Some(*peer_id),
            _ => None,
        };
        let is_join = join_peer_id.is_some();
        let is_leave = matches!(frame.body, SyncBody::LeaveRoom { .. });
        let has_broker = self.has_broker();

        let (broker_deltas, broker_leave, broker_rejoin_old, broker_old_evict) = {
            let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
            if !guard.rooms.contains_key(&room_id) {
                refuse(SyncRejectReason::RoomNotFound, outbound);
                return Err(SyncServerError::RoomNotFound(room_id));
            }

            let mut applied_deltas = Vec::new();
            let leaving_peer;
            let same_room_old_peer;
            let res = {
                let entry = guard
                    .rooms
                    .get_mut(&room_id)
                    .ok_or(SyncServerError::RoomNotFound(room_id))?;
                leaving_peer = is_leave
                    .then(|| {
                        entry
                            .room
                            .presence()
                            .get_by_session(session_id)
                            .map(|(slot, _)| slot.peer_id)
                    })
                    .flatten();
                same_room_old_peer = join_peer_id.and_then(|new_peer| {
                    entry
                        .room
                        .peer_for_session(session_id)
                        .filter(|&old_peer| old_peer != new_peer)
                });
                let res = if !has_broker && entry.ui_subs.is_empty() {
                    entry.room.handle_sync_frame(session_id, frame, now_ms)
                } else {
                    entry.room.handle_sync_frame_with_applied(
                        session_id,
                        frame,
                        now_ms,
                        &mut applied_deltas,
                    )
                };
                let _ = entry.room.drain_all_outbound(outbound);
                if !entry.ui_subs.is_empty() {
                    for bytes in &applied_deltas {
                        notify_ui_sync(&mut entry.ui_subs, bytes.clone(), None);
                    }
                    let ui_left_peer = if is_leave && res.is_ok() {
                        leaving_peer
                    } else if is_join && res.is_ok() {
                        same_room_old_peer
                    } else {
                        None
                    };
                    if let Some(pid) = ui_left_peer
                        && let Some(bytes) = encode_peer_left_bytes(room_id, pid, now_ms)
                    {
                        notify_ui_presence(&mut entry.ui_subs, bytes, true);
                    }
                }
                let _ = entry.room.take_presence_ui_dirty();
                res
            };

            let mut old_evict = None;
            if is_join && res.is_ok() {
                if let Some(old_room_id) = guard.session_to_room.insert(session_id, room_id)
                    && old_room_id != room_id
                    && let Some(old_entry) = guard.rooms.get_mut(&old_room_id)
                    && let Some(peer_id) = old_entry.room.on_peer_disconnected(session_id, now_ms)
                {
                    let _ = old_entry.room.drain_all_outbound(outbound);
                    let _ = old_entry.room.take_presence_ui_dirty();
                    if !old_entry.ui_subs.is_empty()
                        && let Some(bytes) = encode_peer_left_bytes(old_room_id, peer_id, now_ms)
                    {
                        notify_ui_presence(&mut old_entry.ui_subs, bytes, true);
                    }
                    if has_broker {
                        old_evict = Some((old_room_id, peer_id));
                    }
                }
            } else if is_leave
                && res.is_ok()
                && guard.session_to_room.get(&session_id) == Some(&room_id)
            {
                guard.session_to_room.remove(&session_id);
            }
            res?;
            (
                if has_broker {
                    applied_deltas
                } else {
                    Vec::new()
                },
                (has_broker && is_leave).then_some(leaving_peer).flatten(),
                (has_broker && is_join).then_some(same_room_old_peer).flatten(),
                old_evict,
            )
        };

        for bytes in broker_deltas {
            self.publish_broker_packet(RoomBrokerKind::CrdtDelta, room_id, &bytes);
        }
        if let Some(pid) = broker_leave {
            self.publish_broker_peer_left(room_id, pid, now_ms);
        }
        if let Some(old_pid) = broker_rejoin_old {
            self.publish_broker_peer_left(room_id, old_pid, now_ms);
        }
        if let Some((old_rid, old_pid)) = broker_old_evict {
            self.publish_broker_peer_left(old_rid, old_pid, now_ms);
        }
        Ok(room_id)
    }

    /// Processes an incoming `PresenceFrame` payload from `session_id`.
    /// Pure 20–30 Hz cursor moves (`meta_dirty == false`) NEVER wake `PresenceSubscription::MetaOnly`.
    pub fn handle_presence_bytes(
        &self,
        session_id: SessionId,
        payload: &[u8],
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<RoomId, SyncServerError> {
        let has_broker = self.has_broker();
        let (room_id, accepted) = {
            let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
            let room_id = match guard.session_to_room.get(&session_id).copied() {
                Some(rid) => rid,
                None => PresenceFrameView::decode(payload)?.header.room_id,
            };
            let entry = guard
                .rooms
                .get_mut(&room_id)
                .ok_or(SyncServerError::RoomNotFound(room_id))?;

            let accepted = entry.room.handle_presence_bytes(session_id, payload, now_ms)?;
            let _ = entry.room.drain_all_outbound(outbound);
            // Always consume `ui_meta_dirty` / `ui_cursor_dirty` even when `ui_subs` is empty so
            // earlier joins/meta edits never leak stale `meta_dirty` into future `MetaOnly` sessions.
            let (meta_dirty, cursor_dirty) = entry.room.take_presence_ui_dirty();
            if accepted > 0 {
                notify_ui_presence_if_interested(
                    &mut entry.ui_subs,
                    payload,
                    meta_dirty,
                    cursor_dirty,
                );
            }
            (room_id, accepted)
        };
        if has_broker && accepted > 0 {
            let is_leave = PresenceFrameView::decode(payload).is_ok_and(|view| {
                view.header.op == PresenceOp::PeerLeft
                    || view.entries().any(|entry| entry.header.is_leaving())
            });
            let kind = if is_leave {
                RoomBrokerKind::PresenceLeave
            } else {
                RoomBrokerKind::PresenceUpdate
            };
            self.publish_broker_packet(kind, room_id, payload);
        }
        Ok(room_id)
    }

    /// Evicts `session_id` immediately on abrupt or clean disconnect, freeing its `PresenceTable`
    /// slot in O(1), queueing reliable `PeerLeft` to all remaining peers, propagating `PresenceLeave`
    /// to any attached [`RoomBroker`], and notifying UI sessions.
    pub fn on_peer_disconnected(
        &self,
        session_id: SessionId,
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Option<RoomId> {
        let has_broker = self.has_broker();
        let (room_id, evicted_peer) = {
            let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
            let room_id = guard.session_to_room.remove(&session_id)?;
            let entry = guard.rooms.get_mut(&room_id)?;
            let evicted = entry.room.on_peer_disconnected(session_id, now_ms);
            if let Some(peer_id) = evicted {
                let _ = entry.room.drain_all_outbound(outbound);
                let _ = entry.room.take_presence_ui_dirty();
                if !entry.ui_subs.is_empty()
                    && let Some(bytes) = encode_peer_left_bytes(room_id, peer_id, now_ms)
                {
                    notify_ui_presence(&mut entry.ui_subs, bytes, true);
                }
            }
            (room_id, evicted)
        };
        if has_broker
            && let Some(peer_id) = evicted_peer
        {
            self.publish_broker_peer_left(room_id, peer_id, now_ms);
        }
        Some(room_id)
    }

    /// Marks `session_id` as needing anti-entropy catch-up after bounded transport backpressure
    /// and drains the resulting `SyncDigest` into `outbound`.
    pub fn mark_peer_needs_digest_and_drain(
        &self,
        session_id: SessionId,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) {
        let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(&room_id) = guard.session_to_room.get(&session_id) else {
            return;
        };
        let Some(entry) = guard.rooms.get_mut(&room_id) else {
            return;
        };
        entry.room.mark_peer_needs_digest(session_id);
        let mut peer_out = Vec::new();
        let _ = entry.room.drain_peer_outbound(session_id, &mut peer_out);
        outbound.extend(peer_out.into_iter().map(|pkt| (session_id, pkt)));
    }

    /// Drains pending outbound packets across `room_id` (e.g. after TTL peer expiry).
    pub fn drain_room_outbound(
        &self,
        room_id: RoomId,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) {
        let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.rooms.get_mut(&room_id) {
            let _ = entry.room.drain_all_outbound(outbound);
        }
    }

    /// Executes one 20–30 Hz presence tick across ALL rooms into caller-owned `scratch` with
    /// **0 heap allocations** in steady state (when no peers expired and `scratch` is warm).
    pub fn tick_presence_into(
        &self,
        now_ms: u64,
        scratch: &mut SyncPresenceTickScratch,
        mut on_datagram: impl FnMut(RoomId, &[SessionId], &[u8]),
    ) -> Result<(usize, bool), SyncServerError> {
        let has_broker = self.has_broker();
        let mut total_frames = 0usize;
        let mut any_expired = false;
        let mut broker_expired: Vec<(RoomId, PeerId)> = Vec::new();
        {
            let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
            for (&room_id, entry) in &mut guard.rooms {
                let frame_count = entry
                    .room
                    .flush_presence_tick_into(now_ms, &mut scratch.presence)?;
                // Clear `ui_meta_dirty` set by `sweep_expired` so subsequent cursor moves never wake
                // `PresenceSubscription::MetaOnly` 0-JS sessions (0 heap allocations).
                let _ = entry.room.take_presence_ui_dirty();
                if !scratch.presence.expired_peers.is_empty() {
                    any_expired = true;
                    if !entry.ui_subs.is_empty() {
                        for &expired in &scratch.presence.expired_peers {
                            if let Some(bytes) = encode_peer_left_bytes(room_id, expired, now_ms) {
                                notify_ui_presence(&mut entry.ui_subs, bytes, true);
                            }
                        }
                    }
                    if has_broker {
                        for &expired in &scratch.presence.expired_local_peers {
                            broker_expired.push((room_id, expired));
                        }
                    }
                }
                if frame_count == 0 {
                    continue;
                }
                scratch.sessions.clear();
                scratch.sessions.extend(entry.room.joined_sessions());
                for i in 0..frame_count {
                    let Some(payload) = scratch.presence.frame_slice(i) else {
                        continue;
                    };
                    let seq = self
                        .shared
                        .next_presence_seq
                        .fetch_add(1, Ordering::Relaxed);
                    let header = NvWireHeader {
                        channel: NvWireChannel::Presence,
                        kind: NvWireKind::Presence,
                        flags: NV_WIRE_FLAG_DATAGRAM,
                        sequence: seq,
                        payload_len: payload.len() as u32,
                    };
                    let _ =
                        encode_wire_frame_into_vec(header, payload, &mut scratch.wire_frame_buf)?;
                    on_datagram(room_id, &scratch.sessions, &scratch.wire_frame_buf);
                    total_frames += 1;
                }
            }
        }
        for (room_id, peer_id) in broker_expired {
            self.publish_broker_peer_left(room_id, peer_id, now_ms);
        }
        Ok((total_frames, any_expired))
    }

    /// Drains all pending reliable outbound packets across every room (used when TTL expiry fires).
    pub fn drain_all_rooms_outbound(&self, outbound: &mut Vec<(SessionId, OutboundPacket)>) {
        let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        for entry in guard.rooms.values_mut() {
            let _ = entry.room.drain_all_outbound(outbound);
        }
    }
}
