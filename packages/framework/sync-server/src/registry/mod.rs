//! Multi-room registry ([`RoomRegistry`]) coordinating authoritative `nativeview-sync::Room` instances,
//! zero-allocation 20–30 Hz presence ticks ([`SyncPresenceTickScratch`]), CRDT peer routing,
//! abrupt disconnect eviction, and presence-isolated subscriptions for server-side `UiHostSession`s.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_interop::crdt::{CrdtRecord, PeerId, VersionVector, MAX_WIRE_BYTES};
use nativeview_sync::{
    record_op_id, AllowAllPolicy, OutboundPacket, PresenceFrameView, PresenceTable, Room,
    RoomConfig, RoomId, RoomPolicy, SessionId, SyncBody, SyncDoc, SyncError, SyncFrame,
    RESERVED_SERVER_PEER_MIN, SYNC_FLAG_FULL_SNAPSHOT,
};
use nativeview_sync_dioxus::RoomHandle;
use nativeview_wire_core::{
    encode_wire_frame_into_vec, NvWireChannel, NvWireHeader, NvWireKind, NV_WIRE_FLAG_DATAGRAM,
};
use tokio::sync::mpsc;

mod encode;

pub use self::encode::{
    current_epoch_ms, PresenceSubscription, RoomUiEvent, SyncPresenceTickScratch,
};
use self::encode::{
    encode_peer_left_bytes, encode_presence_snapshot_bytes, encode_ui_delta_bytes,
    notify_ui_presence, notify_ui_sync, snapshot_presence_into_table, UiSubscriber,
};
use crate::SyncServerError;

/// Bounded per-UI-session room notification queue capacity.
const UI_SUBSCRIPTION_CAP: usize = 128;

/// Span of reserved server-side UI host peer IDs (`RESERVED_SERVER_PEER_MIN..u64::MAX`,
/// strictly disjoint from `RoomConfig::server_peer_id == u64::MAX` and all client peer IDs).
const HOST_PEER_RANGE_LEN: u64 = u64::MAX - RESERVED_SERVER_PEER_MIN;

struct RoomEntry<P: RoomPolicy> {
    room: Room<P>,
    ui_subs: Vec<UiSubscriber>,
}

struct RegistryInner<P: RoomPolicy> {
    rooms: HashMap<RoomId, RoomEntry<P>>,
    session_to_room: HashMap<SessionId, RoomId>,
}

/// Live UI-session subscription into a room, pairing a pre-seeded in-process [`RoomHandle`] with
/// its bounded [`RoomUiEvent`] receiver, overflow catch-up flags, and automatic unsubscribe on drop.
pub struct UiRoomSubscription<P: RoomPolicy + Send + 'static = AllowAllPolicy> {
    pub sub_id: u64,
    pub room_id: RoomId,
    pub host_peer: PeerId,
    pub presence_sub: PresenceSubscription,
    pub room_handle: RoomHandle,
    pub rx: mpsc::Receiver<RoomUiEvent>,
    needs_sync_resync: Arc<AtomicBool>,
    needs_presence_resync: Arc<AtomicBool>,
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

    /// Catches up `room_handle` from authoritative `Room::doc` / `PresenceTable` whenever the
    /// bounded `RoomUiEvent` queue shed frames under burst backpressure. Returns `true` if any
    /// catch-up snapshot was applied.
    pub fn resync_if_needed(&self, now_ms: u64) -> Result<bool, SyncServerError> {
        let need_sync = self.needs_sync_resync.swap(false, Ordering::AcqRel);
        let need_presence = self.needs_presence_resync.swap(false, Ordering::AcqRel)
            && self.presence_sub != PresenceSubscription::None;
        if !need_sync && !need_presence {
            return Ok(false);
        }
        self.registry.resync_ui_handle(
            self.room_id,
            &self.room_handle,
            need_sync,
            need_presence,
            now_ms,
        )?;
        Ok(true)
    }
}

impl<P: RoomPolicy + Send + 'static> Drop for UiRoomSubscription<P> {
    fn drop(&mut self) { self.registry.unsubscribe_ui(self.room_id, self.sub_id); }
}

/// Thread-safe multi-room registry owning authoritative `nativeview-sync::Room` instances and routing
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
    fn default() -> Self { Self::new() }
}

impl RoomRegistry<AllowAllPolicy> {
    pub fn new() -> Self { Self::with_rooms() }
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
            next_host_peer_offset: Arc::new(AtomicU64::new(0)),
            next_presence_seq: Arc::new(AtomicU32::new(1)),
        }
    }

    /// Creates or replaces a room for `config.room_id` governed by `policy`.
    pub fn create_room(&self, config: RoomConfig, policy: P) -> RoomId {
        let room_id = config.room_id;
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.rooms.insert(room_id, RoomEntry { room: Room::with_policy(config, policy), ui_subs: Vec::new() });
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
        let offset = self.next_host_peer_offset.fetch_add(1, Ordering::Relaxed) % HOST_PEER_RANGE_LEN;
        let host_peer = PeerId::new(RESERVED_SERVER_PEER_MIN + offset);
        let (tx, rx) = mpsc::channel(UI_SUBSCRIPTION_CAP);
        let needs_sync_resync = Arc::new(AtomicBool::new(false));
        let needs_presence_resync = Arc::new(AtomicBool::new(false));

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
            snapshot_presence_into_table(
                room_id,
                entry.room.presence(),
                &mut host_presence,
                now_ms,
                false,
            )?;
            let _ = host_presence.take_ui_dirty();

            entry.ui_subs.push(UiSubscriber {
                sub_id,
                presence_sub,
                tx,
                needs_sync_resync: Arc::clone(&needs_sync_resync),
                needs_presence_resync: Arc::clone(&needs_presence_resync),
            });
            RoomHandle::from_doc(room_id, host_doc, host_presence)
        };

        Ok(UiRoomSubscription {
            sub_id,
            room_id,
            host_peer,
            presence_sub,
            room_handle,
            rx,
            needs_sync_resync,
            needs_presence_resync,
            registry: self.clone(),
        })
    }

    pub(crate) fn resync_ui_handle(
        &self,
        room_id: RoomId,
        room_handle: &RoomHandle,
        need_sync: bool,
        need_presence: bool,
        now_ms: u64,
    ) -> Result<(), SyncServerError> {
        let local_vv = need_sync.then(|| room_handle.with_doc(|d| d.version_vector().clone()));
        let mut sync_frame = None;
        let mut presence_frames: Vec<Bytes> = Vec::new();
        {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let entry = guard
                .rooms
                .get(&room_id)
                .ok_or(SyncServerError::RoomNotFound(room_id))?;
            if let Some(ref vv) = local_vv {
                let catchup = entry.room.doc().delta_since(vv);
                if !catchup.records.is_empty() || !vv.dominates(entry.room.doc().version_vector()) {
                    sync_frame = Some(
                        SyncFrame::new(
                            room_id,
                            SyncBody::SyncDelta {
                                room_epoch: entry.room.room_epoch(),
                                delta: catchup,
                            },
                        )
                        .with_flags(SYNC_FLAG_FULL_SNAPSHOT),
                    );
                }
            }
            if need_presence {
                presence_frames =
                    encode_presence_snapshot_bytes(room_id, entry.room.presence(), now_ms)?;
            }
        }
        if let Some(frame) = sync_frame {
            room_handle.ingest_sync_frame(frame, now_ms)?;
        }
        if need_presence {
            room_handle.with_presence_mut(|tbl| {
                tbl.clear();
                for raw in &presence_frames {
                    if let Ok(view) = PresenceFrameView::decode(raw) {
                        for pe in view.entries() {
                            let _ = tbl.ingest_snapshot_entry(pe, now_ms);
                        }
                    }
                }
            });
        }
        Ok(())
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
            vv.observe(record_op_id(rec));
        }
        let delta = nativeview_interop::crdt::NvCrdtDelta::new(host_peer, vv.clone(), records.clone());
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
        entry.room.broadcast_server_records_from(host_peer, records)?;
        let _ = entry.room.drain_all_outbound(outbound);
        notify_ui_sync(&mut entry.ui_subs, ui_bytes, exclude_sub_id);
        Ok(count)
    }

    /// Processes an incoming `StateSync` `SyncFrame` payload from `session_id`, draining outbound
    /// packets and waking subscribed `UiHostSession`s for every accepted record (including
    /// out-of-order CRDT records and `ServerValidated` overrides) and cleanly evicting any prior
    /// room membership if `session_id` switches rooms.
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
            let leaving_peer = is_leave
                .then(|| {
                    entry
                        .room
                        .presence()
                        .get_by_session(session_id)
                        .map(|(slot, _)| slot.peer_id)
                })
                .flatten();
            let mut applied_deltas = Vec::new();
            let res = if entry.ui_subs.is_empty() {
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
            for bytes in applied_deltas {
                notify_ui_sync(&mut entry.ui_subs, bytes, None);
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
            }
        } else if is_leave
            && res.is_ok()
            && guard.session_to_room.get(&session_id) == Some(&room_id)
        {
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
        // Always consume `ui_meta_dirty` / `ui_cursor_dirty` even when `ui_subs` is empty so
        // earlier joins/meta edits never leak stale `meta_dirty` into future `MetaOnly` sessions.
        let (meta_dirty, cursor_dirty) = entry.room.take_presence_ui_dirty();
        if accepted > 0 && !entry.ui_subs.is_empty() {
            let want_any = (meta_dirty || cursor_dirty)
                && entry.ui_subs.iter().any(|s| match s.presence_sub {
                    PresenceSubscription::None => false,
                    PresenceSubscription::MetaOnly => meta_dirty,
                    PresenceSubscription::Full => true,
                });
            if want_any {
                notify_ui_presence(
                    &mut entry.ui_subs,
                    Bytes::copy_from_slice(payload),
                    meta_dirty,
                );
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
                let header = NvWireHeader {
                    channel: NvWireChannel::Presence,
                    kind: NvWireKind::Presence,
                    flags: NV_WIRE_FLAG_DATAGRAM,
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
