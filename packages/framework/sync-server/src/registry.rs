//! Multi-room registry ([`RoomRegistry`]) coordinating authoritative `nve-sync::Room` instances,
//! zero-allocation 20–30 Hz presence ticks ([`SyncPresenceTickScratch`]), CRDT peer routing,
//! abrupt disconnect eviction, and presence-isolated subscriptions for server-side `UiHostSession`s.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use nve_interop::crdt::{CrdtRecord, PeerId, VersionVector, MAX_WIRE_BYTES};
use nve_sync::{
    AllowAllPolicy, OutboundPacket, PresenceFrameView, PresenceTable, PresenceTickScratch, Room,
    RoomConfig, RoomId, RoomPolicy, SessionId, SyncBody, SyncDoc, SyncError, SyncFrame,
    MAX_PRESENCE_FRAME_BYTES,
};
use nve_sync_dioxus::RoomHandle;
use nve_wire_core::{
    encode_wire_frame_into_vec, NveWireChannel, NveWireHeader, NveWireKind,
    NVE_WIRE_FLAG_DATAGRAM, NVE_WIRE_HEADER_SIZE, NVE_WIRE_TRAILER_SIZE,
};
use tokio::sync::mpsc;

use crate::registry_encode::{
    encode_peer_left_bytes, encode_ui_delta_bytes, notify_ui_presence, notify_ui_sync,
    record_op_id_local, UiSubscriber,
};
use crate::SyncServerError;

/// Bounded per-UI-session room notification queue capacity.
const UI_SUBSCRIPTION_CAP: usize = 128;

/// Current wall-clock time in milliseconds since UNIX epoch (monotonic-safe fallback `1`).
#[inline]
pub fn current_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
}

/// Controls which presence updates wake a server-side `UiHostSession`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresenceSubscription {
    /// Only `SyncDoc` CRDT mutations wake this session.
    None,
    /// Only `SyncDoc` mutations + coarse membership/metadata changes (`BatchSnapshot`, `PeerLeft`,
    /// meta edits) wake this session — **NEVER** 20–30 Hz cursor-only ticks (0-JS guard!).
    MetaOnly,
    /// `SyncDoc` mutations + full presence including 20–30 Hz cursor ticks.
    Full,
}

/// Notification pushed from [`RoomRegistry`] into a subscribed `UiHostSession`.
#[derive(Debug, Clone)]
pub enum RoomUiEvent {
    /// Pre-encoded `SyncFrame` (`SyncDelta`) bytes shared across all UI subscribers via `Bytes`.
    SyncDelta(Bytes),
    /// Pre-encoded `PresenceFrame` bytes filtered by [`PresenceSubscription`].
    Presence(Bytes),
}

/// Reusable scratch buffers for zero-allocation steady-state 20–30 Hz presence ticks across rooms.
#[derive(Debug, Default)]
pub struct SyncPresenceTickScratch {
    pub presence: PresenceTickScratch,
    pub wire_frame_buf: Vec<u8>,
    pub sessions: Vec<SessionId>,
}

impl SyncPresenceTickScratch {
    /// Pre-allocates worst-case presence, session, and wire framing capacity for `max_peers` so
    /// steady-state ticks perform **0 heap allocations**.
    pub fn with_capacity(max_peers: usize) -> Self {
        Self {
            presence: PresenceTickScratch::with_capacity(max_peers),
            wire_frame_buf: Vec::with_capacity(
                NVE_WIRE_HEADER_SIZE + MAX_PRESENCE_FRAME_BYTES + NVE_WIRE_TRAILER_SIZE,
            ),
            sessions: Vec::with_capacity(max_peers),
        }
    }
}

struct RoomEntry<P: RoomPolicy> {
    room: Room<P>,
    ui_subs: Vec<UiSubscriber>,
}

struct RegistryInner<P: RoomPolicy> {
    rooms: HashMap<RoomId, RoomEntry<P>>,
    session_to_room: HashMap<SessionId, RoomId>,
}

/// Live UI-session subscription into a room, pairing a pre-seeded in-process [`RoomHandle`] with
/// its bounded [`RoomUiEvent`] receiver and automatic unsubscribe on drop.
pub struct UiRoomSubscription<P: RoomPolicy + Send + 'static = AllowAllPolicy> {
    pub sub_id: u64,
    pub room_id: RoomId,
    pub host_peer: PeerId,
    pub room_handle: RoomHandle,
    pub rx: mpsc::Receiver<RoomUiEvent>,
    registry: RoomRegistry<P>,
}

impl<P: RoomPolicy + Send + 'static> UiRoomSubscription<P> {
    /// Commits host records mutated inside this UI session back into the authoritative `Room::doc`,
    /// broadcasting to all CRDT peers and waking sibling UI sessions (excluding this session).
    pub fn commit_host_records(
        &self,
        records: Vec<CrdtRecord>,
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<usize, SyncServerError> {
        self.registry.commit_host_records(
            self.room_id,
            self.host_peer,
            records,
            Some(self.sub_id),
            now_ms,
            outbound,
        )
    }
}

impl<P: RoomPolicy + Send + 'static> Drop for UiRoomSubscription<P> {
    fn drop(&mut self) {
        self.registry.unsubscribe_ui(self.room_id, self.sub_id);
    }
}

/// Thread-safe multi-room registry owning authoritative `nve-sync::Room` instances and routing
/// CRDT mutations, presence ticks, disconnect evictions, and server-side UI subscriptions.
pub struct RoomRegistry<P: RoomPolicy + Send + 'static = AllowAllPolicy> {
    inner: Arc<Mutex<RegistryInner<P>>>,
    next_sub_id: Arc<AtomicU64>,
    next_host_peer_offset: Arc<AtomicU64>,
    next_presence_seq: Arc<AtomicU32>,
}

impl<P: RoomPolicy + Send + 'static> Clone for RoomRegistry<P> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            next_sub_id: Arc::clone(&self.next_sub_id),
            next_host_peer_offset: Arc::clone(&self.next_host_peer_offset),
            next_presence_seq: Arc::clone(&self.next_presence_seq),
        }
    }
}

impl Default for RoomRegistry<AllowAllPolicy> {
    fn default() -> Self {
        Self::new()
    }
}

impl RoomRegistry<AllowAllPolicy> {
    pub fn new() -> Self {
        Self::with_rooms()
    }

    pub fn create_default_room(&self, config: RoomConfig) -> RoomId {
        self.create_room(config, AllowAllPolicy)
    }
}

impl<P: RoomPolicy + Send + 'static> RoomRegistry<P> {
    pub fn with_rooms() -> Self {
        Self {
            inner: Arc::new(Mutex::new(RegistryInner {
                rooms: HashMap::new(),
                session_to_room: HashMap::new(),
            })),
            next_sub_id: Arc::new(AtomicU64::new(1)),
            next_host_peer_offset: Arc::new(AtomicU64::new(1)),
            next_presence_seq: Arc::new(AtomicU32::new(1)),
        }
    }

    /// Creates or replaces a room for `config.room_id` governed by `policy`.
    pub fn create_room(&self, config: RoomConfig, policy: P) -> RoomId {
        let room_id = config.room_id;
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.rooms.insert(
            room_id,
            RoomEntry {
                room: Room::with_policy(config, policy),
                ui_subs: Vec::new(),
            },
        );
        room_id
    }

    pub fn has_room(&self, room_id: RoomId) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rooms
            .contains_key(&room_id)
    }

    pub fn room_peer_count(&self, room_id: RoomId) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rooms
            .get(&room_id)
            .map_or(0, |e| e.room.peer_count())
    }

    /// Snapshots joined CRDT peer session IDs for `room_id` into `out` (reusing capacity).
    pub fn room_sessions_into(&self, room_id: RoomId, out: &mut Vec<SessionId>) {
        out.clear();
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.rooms.get(&room_id) {
            out.extend(entry.room.joined_sessions());
        }
    }

    /// Runs a read-only closure against `room_id`'s authoritative [`SyncDoc`].
    pub fn with_room_doc<R>(&self, room_id: RoomId, f: impl FnOnce(&SyncDoc) -> R) -> Option<R> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.rooms.get(&room_id).map(|e| f(e.room.doc()))
    }

    /// Runs a read-only closure against `room_id`'s authoritative [`PresenceTable`].
    pub fn with_room_presence<R>(
        &self,
        room_id: RoomId,
        f: impl FnOnce(&PresenceTable) -> R,
    ) -> Option<R> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.rooms.get(&room_id).map(|e| f(e.room.presence()))
    }

    /// Opens an in-process [`UiRoomSubscription`] seeded with `room_id`'s current authoritative
    /// `SyncDoc` and `PresenceTable`, filtering presence updates by `presence_sub`.
    pub fn open_ui_subscription(
        &self,
        room_id: RoomId,
        presence_sub: PresenceSubscription,
        now_ms: u64,
    ) -> Result<UiRoomSubscription<P>, SyncServerError> {
        let sub_id = self.next_sub_id.fetch_add(1, Ordering::Relaxed);
        let offset = self.next_host_peer_offset.fetch_add(1, Ordering::Relaxed);
        let host_peer = PeerId::new(u64::MAX.saturating_sub(offset));
        let (tx, rx) = mpsc::channel(UI_SUBSCRIPTION_CAP);

        let room_handle = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let entry = guard
                .rooms
                .get_mut(&room_id)
                .ok_or(SyncServerError::RoomNotFound(room_id))?;

            let cfg = *entry.room.config();
            let mut host_doc =
                SyncDoc::with_limits(host_peer, cfg.max_slots, cfg.max_out_of_order_gaps);
            host_doc.set_room_epoch(entry.room.room_epoch());
            let initial_delta = entry.room.doc().delta_since(&VersionVector::new());
            if !initial_delta.records.is_empty() || !entry.room.doc().version_vector().is_empty() {
                let _ = host_doc.apply_delta_with_frontier(&initial_delta, now_ms, true)?;
            }

            let mut host_presence = PresenceTable::new(cfg.max_peers, cfg.presence_ttl_ms);
            if entry.room.presence().active_count() > 0 {
                let mut snap_scratch =
                    PresenceTickScratch::with_capacity(entry.room.presence().active_count());
                let count = entry.room.presence().encode_snapshot_frames_into(
                    room_id,
                    now_ms as u32,
                    &mut snap_scratch,
                )?;
                for i in 0..count {
                    if let Some(slice) = snap_scratch.frame_slice(i)
                        && let Ok(view) = PresenceFrameView::decode(slice)
                    {
                        for pe in view.entries() {
                            let _ = host_presence.ingest_snapshot_entry(pe, now_ms);
                        }
                    }
                }
                let _ = host_presence.take_ui_dirty();
            }

            entry.ui_subs.push(UiSubscriber {
                sub_id,
                presence_sub,
                tx,
            });
            RoomHandle::from_doc(room_id, host_doc, host_presence)
        };

        Ok(UiRoomSubscription {
            sub_id,
            room_id,
            host_peer,
            room_handle,
            rx,
            registry: self.clone(),
        })
    }

    pub(crate) fn unsubscribe_ui(&self, room_id: RoomId, sub_id: u64) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.rooms.get_mut(&room_id) {
            entry.ui_subs.retain(|s| s.sub_id != sub_id);
        }
    }

    /// Applies server-originated mutations directly to `room_id`'s authoritative `SyncDoc`
    /// (e.g. from an HTTP `POST` `FormRoute` action), broadcasts 1 ref-counted `Bytes` `SyncDelta`
    /// to all CRDT peers, wakes all subscribed `UiHostSession`s, and drains outbound packets.
    pub fn mutate_room_doc(
        &self,
        room_id: RoomId,
        f: impl FnOnce(&mut SyncDoc) -> Result<Vec<CrdtRecord>, SyncError>,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<usize, SyncServerError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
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
        entry.room.broadcast_server_records(records)?;
        let _ = entry.room.drain_all_outbound(outbound);
        notify_ui_sync(&mut entry.ui_subs, ui_bytes, None);
        Ok(count)
    }

    /// Merges server-side `UiHostSession` records (produced by `InProcessRoom` Dioxus hooks) into
    /// `room_id`'s authoritative `SyncDoc`, broadcasts 1 ref-counted `Bytes` `SyncDelta` to CRDT
    /// peers, wakes all sibling `UiHostSession`s (`sub_id != exclude_sub_id`), and drains outbound.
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
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard
            .rooms
            .get_mut(&room_id)
            .ok_or(SyncServerError::RoomNotFound(room_id))?;

        let mut vv = VersionVector::new();
        for rec in &records {
            vv.observe(record_op_id_local(rec));
        }
        let delta = nve_interop::crdt::NveCrdtDelta::new(host_peer, vv.clone(), records.clone());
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
        entry.room.broadcast_server_records(records)?;
        let _ = entry.room.drain_all_outbound(outbound);
        notify_ui_sync(&mut entry.ui_subs, ui_bytes, exclude_sub_id);
        Ok(count)
    }

    /// Processes an incoming `StateSync` `SyncFrame` payload from `session_id`, draining outbound
    /// packets and waking subscribed `UiHostSession`s whenever `Room::doc` changed.
    pub fn handle_sync_frame_bytes(
        &self,
        session_id: SessionId,
        payload: &[u8],
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<RoomId, SyncServerError> {
        let frame = SyncFrame::decode(payload, MAX_WIRE_BYTES)?;
        let room_id = frame.room_id;
        let is_join = matches!(frame.body, SyncBody::JoinRoom { .. });
        let is_leave = matches!(frame.body, SyncBody::LeaveRoom { .. });

        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.rooms.contains_key(&room_id) {
            return Err(SyncServerError::RoomNotFound(room_id));
        }

        let res = {
            let entry = guard
                .rooms
                .get_mut(&room_id)
                .ok_or(SyncServerError::RoomNotFound(room_id))?;
            let before_vv = entry.room.doc().version_vector().clone();
            let leaving_peer = is_leave.then(|| {
                entry
                    .room
                    .presence()
                    .get_by_session(session_id)
                    .map(|(slot, _)| slot.peer_id)
            }).flatten();
            let res = entry.room.handle_sync_frame(session_id, frame, now_ms);
            let _ = entry.room.drain_all_outbound(outbound);

            if entry.room.doc().version_vector() != &before_vv && !entry.ui_subs.is_empty() {
                let diff = entry.room.doc().delta_since(&before_vv);
                if !diff.records.is_empty()
                    && let Ok(bytes) = encode_ui_delta_bytes(
                        room_id,
                        entry.room.room_epoch(),
                        diff.sender,
                        diff.version_vector,
                        diff.records,
                    )
                {
                    notify_ui_sync(&mut entry.ui_subs, bytes, None);
                }
            }
            if is_leave
                && res.is_ok()
                && let Some(pid) = leaving_peer
                && let Some(bytes) = encode_peer_left_bytes(room_id, pid, now_ms)
            {
                notify_ui_presence(&mut entry.ui_subs, bytes, true);
            }
            let _ = entry.room.take_presence_ui_dirty();
            res
        };

        if is_join && res.is_ok() {
            guard.session_to_room.insert(session_id, room_id);
        } else if is_leave && res.is_ok() {
            guard.session_to_room.remove(&session_id);
        }
        res?;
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
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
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
        if accepted > 0 && !entry.ui_subs.is_empty() {
            let (meta_dirty, cursor_dirty) = entry.room.take_presence_ui_dirty();
            let want_any = (meta_dirty || cursor_dirty)
                && entry.ui_subs.iter().any(|s| match s.presence_sub {
                    PresenceSubscription::None => false,
                    PresenceSubscription::MetaOnly => meta_dirty,
                    PresenceSubscription::Full => true,
                });
            if want_any {
                notify_ui_presence(&mut entry.ui_subs, Bytes::copy_from_slice(payload), meta_dirty);
            }
        }
        Ok(room_id)
    }

    /// Evicts `session_id` immediately on abrupt or clean disconnect, freeing its `PresenceTable`
    /// slot in O(1), queueing reliable `PeerLeft` to all remaining peers, and notifying UI sessions.
    pub fn on_peer_disconnected(
        &self,
        session_id: SessionId,
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Option<RoomId> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let room_id = guard.session_to_room.remove(&session_id)?;
        let entry = guard.rooms.get_mut(&room_id)?;
        if let Some(peer_id) = entry.room.on_peer_disconnected(session_id, now_ms) {
            let _ = entry.room.drain_all_outbound(outbound);
            let _ = entry.room.take_presence_ui_dirty();
            if !entry.ui_subs.is_empty()
                && let Some(bytes) = encode_peer_left_bytes(room_id, peer_id, now_ms)
            {
                notify_ui_presence(&mut entry.ui_subs, bytes, true);
            }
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
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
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
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.rooms.get_mut(&room_id) {
            let _ = entry.room.drain_all_outbound(outbound);
        }
    }

    /// Executes one 20–30 Hz presence tick across ALL rooms into caller-owned `scratch` with
    /// **0 heap allocations** in steady state (when no peers expired and `scratch` is warm).
    ///
    /// Invokes `on_datagram(room_id, joined_sessions, wire_frame_bytes)` for each MTU-bounded frame,
    /// and returns `(frames_emitted, any_expired_peers)`.
    pub fn tick_presence_into(
        &self,
        now_ms: u64,
        scratch: &mut SyncPresenceTickScratch,
        mut on_datagram: impl FnMut(RoomId, &[SessionId], &[u8]),
    ) -> Result<(usize, bool), SyncServerError> {
        let mut total_frames = 0usize;
        let mut any_expired = false;
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        for (&room_id, entry) in &mut guard.rooms {
            let frame_count = entry
                .room
                .flush_presence_tick_into(now_ms, &mut scratch.presence)?;
            if !scratch.presence.expired_peers.is_empty() {
                any_expired = true;
                if !entry.ui_subs.is_empty() {
                    for &expired in &scratch.presence.expired_peers {
                        if let Some(bytes) = encode_peer_left_bytes(room_id, expired, now_ms) {
                            notify_ui_presence(&mut entry.ui_subs, bytes, true);
                        }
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
                let seq = self.next_presence_seq.fetch_add(1, Ordering::Relaxed);
                let header = NveWireHeader {
                    channel: NveWireChannel::Presence,
                    kind: NveWireKind::Presence,
                    flags: NVE_WIRE_FLAG_DATAGRAM,
                    sequence: seq,
                    payload_len: payload.len() as u32,
                };
                let _ = encode_wire_frame_into_vec(header, payload, &mut scratch.wire_frame_buf)?;
                on_datagram(room_id, &scratch.sessions, &scratch.wire_frame_buf);
                total_frames += 1;
            }
        }
        Ok((total_frames, any_expired))
    }

    /// Drains all pending reliable outbound packets across every room (used when TTL expiry fires).
    pub fn drain_all_rooms_outbound(&self, outbound: &mut Vec<(SessionId, OutboundPacket)>) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        for entry in guard.rooms.values_mut() {
            let _ = entry.room.drain_all_outbound(outbound);
        }
    }
}
