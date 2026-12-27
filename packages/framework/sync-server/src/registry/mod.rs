//! Multi-room registry ([`RoomRegistry`]) coordinating authoritative `nativeview-sync::Room` instances,
//! zero-allocation 20–30 Hz presence ticks ([`SyncPresenceTickScratch`]), per-room locking so a
//! busy or abusive room never stalls unrelated rooms, CRDT peer routing, abrupt disconnect
//! eviction, horizontal [`crate::broker::RoomBroker`] bridging, and presence-isolated
//! subscriptions for server-side `UiHostSession`s.

use std::collections::{HashMap, VecDeque};
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use nativeview_crdt::{CrdtRecord, PeerId, VersionVector};
use nativeview_sync::{
    AllowAllPolicy, Connection, DocCompactionStats, OutboundPacket, PeerRole, Person, PersonId,
    RESERVED_SERVER_PEER_MIN, Room, RoomConfig, RoomId, RoomPolicy, SessionId, SyncDoc, SyncError,
    SystemSyncRandom,
};
use nativeview_wire_core::{
    NV_WIRE_FLAG_DATAGRAM, NvWireChannel, NvWireHeader, NvWireKind, encode_wire_frame_into_vec,
};

mod access;
mod broker_bridge;
mod encode;
mod frames;
mod ui_sub;

pub(crate) use self::access::PacketFate;
pub(crate) use self::broker_bridge::WireOutboundHookGuard;
pub use self::encode::{
    PresenceSubscription, RoomUiEvent, SyncPresenceTickScratch, current_epoch_ms,
};
use self::encode::{
    UiSubscriber, encode_peer_left_bytes, encode_ui_delta_bytes, notify_ui_presence, notify_ui_sync,
};
pub use self::ui_sub::UiRoomSubscription;
use crate::SyncServerError;
use crate::broker::{RoomBroker, RoomBrokerKind};

/// Low 16-bit slot mask for registry-allocated hosted peer IDs.
pub(crate) const HOST_PEER_LOCAL_MASK: u64 = 0xFFFF;

/// Draws a per-registry 16-bit prefix in `0..=0xFFFE` (strictly excluding `0xFFFF`, which is
/// reserved for `RESERVED_SERVER_NODE_PEER_MIN..=u64::MAX` node `server_peer_id`s).
fn next_host_peer_prefix() -> u64 {
    static BASE_PREFIX: OnceLock<u64> = OnceLock::new();
    static NEXT_REGISTRY_SEQ: AtomicU64 = AtomicU64::new(0);
    let base = *BASE_PREFIX.get_or_init(|| RandomState::new().hash_one(0x9E37_79B9_7F4A_7C15u64));
    let seq = NEXT_REGISTRY_SEQ.fetch_add(1, Ordering::Relaxed);
    base.wrapping_add(seq) % 0xFFFF
}

pub(crate) struct RoomEntry<P: RoomPolicy> {
    /// Monotonic generation stamped when this entry was inserted into `RegistryShared::rooms`,
    /// preventing a replaced room's in-flight join from clobbering routes of the new room.
    pub(crate) room_gen: u64,
    pub(crate) room: Room<P>,
    pub(crate) ui_subs: Vec<UiSubscriber>,
    /// Per-room session join epoch guarding deferred cross-room migration cleanup (`A->B->A` vs `A->B->C`).
    pub(crate) member_epochs: HashMap<SessionId, u64>,
    /// Deterministic hosted peer IDs reused per authenticated `PersonId` for no-JS form actions.
    pub(crate) form_peers: HashMap<PersonId, PeerId>,
    pub(crate) last_resync_snapshot: Option<(u64, u64)>,
    pub(crate) last_resync_request_ms: Option<u64>,
    pub(crate) needs_broker_resync: bool,
    /// Revision of the room's people that hosted sessions and other nodes were told about.
    pub(crate) people_announced: u64,
}

impl<P: RoomPolicy> RoomEntry<P> {
    fn new(room: Room<P>, room_gen: u64) -> Self {
        Self {
            room_gen,
            people_announced: room.people().revision(),
            room,
            ui_subs: Vec::new(),
            member_epochs: HashMap::new(),
            form_peers: HashMap::new(),
            last_resync_snapshot: None,
            last_resync_request_ms: None,
            needs_broker_resync: false,
        }
    }
}

pub(crate) type SharedRoom<P> = Arc<Mutex<RoomEntry<P>>>;

pub(crate) struct BrokerAttachment {
    pub(crate) attachment_id: u64,
    pub(crate) node_id: u64,
    pub(crate) broker: Arc<dyn RoomBroker>,
}

pub(crate) type WireOutboundHook = Arc<dyn Fn(&mut Vec<(SessionId, OutboundPacket)>) + Send + Sync>;

/// Bounded per-session disconnect/join event epochs + in-flight join counters guarded under
/// `RegistryShared::session_events`.
#[derive(Default)]
pub(crate) struct SessionEventEpochs {
    pub(crate) disconnect_epochs: HashMap<SessionId, u64>,
    pub(crate) join_epochs: HashMap<SessionId, u64>,
    pub(crate) in_flight_joins: HashMap<SessionId, u32>,
    pub(crate) order: VecDeque<SessionId>,
}

/// Bounded per-session disconnect epoch ring preventing unbounded memory growth while detecting
/// racing disconnects against in-flight joins.
pub(crate) const MAX_DISCONNECT_EPOCHS: usize = 16_384;

pub(crate) struct RegistryShared<P: RoomPolicy + Send + 'static> {
    /// Directory of rooms; each room owns its own `Mutex<RoomEntry<P>>` so operations on one
    /// room never contend with unrelated rooms.
    pub(crate) rooms: RwLock<HashMap<RoomId, SharedRoom<P>>>,
    /// Reusable room-handle scratch buffer for zero-alloc `tick_presence_into` and
    /// `has_any_pending_outbound` without holding the directory lock across room mutexes.
    pub(crate) tick_rooms_scratch: Mutex<Vec<(RoomId, SharedRoom<P>)>>,
    /// Routing table guarded by one lock boundary together with `session_events` and
    /// `room_gens` (strict lock order: `rooms` -> `RoomEntry` -> `session_to_room` ->
    /// `session_events` / `room_gens`).
    pub(crate) session_to_room: RwLock<HashMap<SessionId, RoomId>>,
    /// Bounded per-session disconnect/join event epochs & in-flight join counters.
    pub(crate) session_events: RwLock<SessionEventEpochs>,
    pub(crate) next_session_event_epoch: AtomicU64,
    /// Active room generation per `RoomId` updated under `session_to_room.write()`.
    pub(crate) room_gens: RwLock<HashMap<RoomId, u64>>,
    pub(crate) next_room_gen: AtomicU64,
    /// Who the server found behind each transport session.
    pub(crate) connections: RwLock<HashMap<SessionId, Connection>>,
    pub(crate) host_peer_prefix: u64,
    pub(crate) next_sub_id: AtomicU64,
    pub(crate) next_host_peer_offset: AtomicU64,
    next_presence_seq: AtomicU32,
    pub(crate) next_attachment_id: AtomicU64,
    pub(crate) broker_attached: AtomicBool,
    pub(crate) broker: Mutex<Option<BrokerAttachment>>,
    pub(crate) wire_outbound_hook: Mutex<Option<(u64, WireOutboundHook)>>,
}

impl<P: RoomPolicy + Send + 'static> RegistryShared<P> {
    #[inline]
    pub(crate) fn get_room(&self, room_id: RoomId) -> Option<SharedRoom<P>> {
        self.rooms
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&room_id)
            .cloned()
    }

    pub(crate) fn snapshot_rooms(&self) -> Vec<(RoomId, SharedRoom<P>)> {
        self.rooms
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(&id, room)| (id, Arc::clone(room)))
            .collect()
    }

    pub(crate) fn allocate_host_peer(&self, entry: &RoomEntry<P>) -> Result<PeerId, SyncServerError> {
        (0..=HOST_PEER_LOCAL_MASK)
            .map(|_| {
                let slot = self.next_host_peer_offset.fetch_add(1, Ordering::Relaxed)
                    & HOST_PEER_LOCAL_MASK;
                PeerId::new(RESERVED_SERVER_PEER_MIN | (self.host_peer_prefix << 16) | slot)
            })
            .find(|&peer| {
                let taken = entry.ui_subs.iter().any(|s| s.principal.peer_id == peer);
                !taken && entry.room.is_unused_peer(peer)
            })
            .ok_or(SyncServerError::PoolOverloaded)
    }
}

/// Thread-safe multi-room registry owning authoritative `nativeview-sync::Room` instances behind
/// per-room locks and routing CRDT mutations, presence ticks, disconnect evictions, horizontal
/// room broker fanout, and server-side UI subscriptions.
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
    pub fn create_default_room(&self, config: RoomConfig) -> Result<RoomId, SyncServerError> {
        self.create_room(config, AllowAllPolicy)
    }
}

impl<P: RoomPolicy + Send + 'static> RoomRegistry<P> {
    /// Creates an empty [`RoomRegistry`] parameterized by custom policy `P`.
    pub fn with_rooms() -> Self {
        Self {
            shared: Arc::new(RegistryShared {
                rooms: RwLock::new(HashMap::new()),
                tick_rooms_scratch: Mutex::new(Vec::new()),
                session_to_room: RwLock::new(HashMap::new()),
                session_events: RwLock::new(SessionEventEpochs::default()),
                next_session_event_epoch: AtomicU64::new(0),
                room_gens: RwLock::new(HashMap::new()),
                next_room_gen: AtomicU64::new(1),
                connections: RwLock::new(HashMap::new()),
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

    /// Creates or replaces a room for `config.room_id` governed by `policy` using OS CSPRNG
    /// ([`SystemSyncRandom`]).
    pub fn create_room(&self, config: RoomConfig, policy: P) -> Result<RoomId, SyncServerError> {
        let room_id = config.room_id;
        let room = Room::with_policy(config, policy, &SystemSyncRandom)?;
        self.insert_room(room_id, room);
        Ok(room_id)
    }

    /// Creates or replaces a room from what [`Self::save_room`] returned.
    pub fn restore_room(
        &self,
        config: RoomConfig,
        policy: P,
        saved: &[u8],
        now_ms: u64,
    ) -> Result<RoomId, SyncServerError> {
        let room_id = config.room_id;
        self.insert_room(
            room_id,
            Room::restore(config, policy, saved, now_ms, &SystemSyncRandom)?,
        );
        Ok(room_id)
    }

    /// Whoever takes part in a room that is replaced has to join the new one. Clients do that by
    /// themselves once they are told; sessions the server hosts end.
    fn insert_room(&self, room_id: RoomId, room: Room<P>) {
        let room_gen = self.shared.next_room_gen.fetch_add(1, Ordering::Relaxed);
        let new_arc = Arc::new(Mutex::new(RoomEntry::new(room, room_gen)));
        let old = {
            let mut rooms = self
                .shared
                .rooms
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let old = rooms.insert(room_id, Arc::clone(&new_arc));
            // Update `room_gens` and purge replaced `session_to_room` entries under one write
            // boundary so no in-flight join on the old room can race past replacement.
            let mut s2r = self
                .shared
                .session_to_room
                .write()
                .unwrap_or_else(|e| e.into_inner());
            self.shared
                .room_gens
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .insert(room_id, room_gen);
            if old.is_some() {
                s2r.retain(|_, rid| *rid != room_id);
            }
            old
        };
        if let Some(old_room) = old {
            let old_sessions: Vec<SessionId> = {
                let old_guard = old_room.lock().unwrap_or_else(|e| e.into_inner());
                old_guard.room.joined_sessions().collect()
            };
            if !old_sessions.is_empty() {
                let mut new_guard = new_arc.lock().unwrap_or_else(|e| e.into_inner());
                new_guard.room.ask_to_join(old_sessions.into_iter());
            }
        }
    }

    /// Returns `true` if `room_id` is currently registered.
    pub fn has_room(&self, room_id: RoomId) -> bool {
        self.shared
            .rooms
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&room_id)
    }

    /// Returns the number of joined wire peers in `room_id` (`0` if the room does not exist).
    pub fn room_peer_count(&self, room_id: RoomId) -> usize {
        let Some(room) = self.shared.get_room(room_id) else {
            return 0;
        };
        room.lock().unwrap_or_else(|e| e.into_inner()).room.peer_count()
    }

    /// Snapshots joined CRDT peer session IDs for `room_id` into `out` (reusing capacity).
    pub fn room_sessions_into(&self, room_id: RoomId, out: &mut Vec<SessionId>) {
        out.clear();
        let Some(room) = self.shared.get_room(room_id) else {
            return;
        };
        let entry = room.lock().unwrap_or_else(|e| e.into_inner());
        out.extend(entry.room.joined_sessions());
    }

    /// Runs a read-only closure against `room_id`'s authoritative [`SyncDoc`].
    pub fn with_room_doc<R>(&self, room_id: RoomId, f: impl FnOnce(&SyncDoc) -> R) -> Option<R> {
        let room = self.shared.get_room(room_id)?;
        let entry = room.lock().unwrap_or_else(|e| e.into_inner());
        Some(f(entry.room.doc()))
    }

    /// Runs a read-only closure against `room_id`'s authoritative [`PresenceTable`].
    pub fn with_room_presence<R>(
        &self,
        room_id: RoomId,
        f: impl FnOnce(&nativeview_sync::PresenceTable) -> R,
    ) -> Option<R> {
        let room = self.shared.get_room(room_id)?;
        let entry = room.lock().unwrap_or_else(|e| e.into_inner());
        Some(f(entry.room.presence()))
    }

    /// Applies server-originated mutations directly to `room_id`'s authoritative `SyncDoc`,
    /// broadcasts 1 ref-counted `Bytes` `SyncDelta` to all CRDT peers, wakes all subscribed
    /// `UiHostSession`s, publishes to any attached [`RoomBroker`], and drains outbound packets.
    ///
    /// For user-initiated no-JS form actions where sender identity and [`RoomPolicy`] must be
    /// enforced, prefer [`Self::mutate_room_doc_as`].
    pub fn mutate_room_doc(
        &self,
        room_id: RoomId,
        f: impl FnOnce(&mut SyncDoc) -> Result<Vec<CrdtRecord>, SyncError>,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<usize, SyncServerError> {
        let has_broker = self.has_broker();
        let room = self
            .shared
            .get_room(room_id)
            .ok_or(SyncServerError::RoomNotFound(room_id))?;
        let (count, broker_delta) = {
            let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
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

    /// Applies mutations on behalf of an authenticated `person` (e.g. from a no-JS HTTP `POST`
    /// `FormRoute` action), enforcing [`RoomPolicy::admit`] and per-record judgment via
    /// [`Room::commit_hosted_records`], attributing records to a peer owned by `person`,
    /// announcing `People`, broadcasting accepted deltas to all CRDT peers & UI subscribers,
    /// and publishing to any attached [`RoomBroker`].
    pub fn mutate_room_doc_as(
        &self,
        room_id: RoomId,
        person: &Person,
        now_ms: u64,
        f: impl FnOnce(&mut SyncDoc) -> Result<Vec<CrdtRecord>, SyncError>,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<usize, SyncServerError> {
        let has_broker = self.has_broker();
        let room = self
            .shared
            .get_room(room_id)
            .ok_or(SyncServerError::RoomNotFound(room_id))?;
        let mut frames = Vec::new();
        let (accepted, people) = {
            let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
            let host_peer = if let Some(&existing) = entry.form_peers.get(person.id()) {
                existing
            } else {
                let allocated = self.shared.allocate_host_peer(&entry)?;
                entry.form_peers.insert(person.id().clone(), allocated);
                allocated
            };
            let principal = entry
                .room
                .admit_hosted(person, host_peer, PeerRole::ThinClient)?;

            let mut staging = entry.room.doc().clone_as_peer(host_peer);
            let records = f(&mut staging)?;
            let count = records.len();
            if count == 0 {
                return Ok(0);
            }
            let refused = entry.room.commit_hosted_records(
                &principal,
                records,
                Vec::new(),
                now_ms,
                &mut frames,
            )?;
            let people = entry.announce_people(room_id, has_broker);
            let _ = entry.room.drain_all_outbound(outbound);
            for bytes in &frames {
                notify_ui_sync(&mut entry.ui_subs, bytes.clone(), None);
            }
            (count.saturating_sub(refused.len()), people)
        };
        if has_broker {
            for bytes in people.into_iter().chain(frames) {
                self.publish_broker_packet(RoomBrokerKind::CrdtDelta, room_id, &bytes);
            }
        }
        Ok(accepted)
    }

    /// Permanently retires a departed `peer` in `room_id`, closing any causal gaps so subsequent
    /// operations never stall waiting on lost sequences.
    pub fn retire_room_peer(
        &self,
        room_id: RoomId,
        peer: PeerId,
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<usize, SyncServerError> {
        let room = self
            .shared
            .get_room(room_id)
            .ok_or(SyncServerError::RoomNotFound(room_id))?;
        let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
        let active_sid = entry
            .room
            .joined_sessions()
            .find(|&sid| entry.room.peer_for_session(sid) == Some(peer));
        let closed = entry.room.retire_peer(peer, now_ms)?;
        if let Some(sid) = active_sid {
            entry.member_epochs.remove(&sid);
            entry.notify_ui_left(room_id, peer, now_ms);
            self.shared
                .drop_session_routes_locked(room_id, entry.room_gen, &[(sid, peer)]);
        }
        let _ = entry.room.drain_all_outbound(outbound);
        Ok(closed.len())
    }

    /// Compacts causally stable tombstones and delete logs inside `room_id` up to
    /// `undo_safe_frontier` (automatically intersected with the room's observed peer frontier).
    pub fn compact_room(
        &self,
        room_id: RoomId,
        undo_safe_frontier: &VersionVector,
    ) -> Result<DocCompactionStats, SyncServerError> {
        let room = self
            .shared
            .get_room(room_id)
            .ok_or(SyncServerError::RoomNotFound(room_id))?;
        let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
        Ok(entry.room.compact(undo_safe_frontier))
    }

    /// Marks `session_id` as needing anti-entropy catch-up after bounded transport backpressure
    /// and drains the resulting `SyncDigest` into `outbound`.
    pub fn mark_peer_needs_digest_and_drain(
        &self,
        session_id: SessionId,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) {
        let Some(room_id) = self
            .shared
            .session_to_room
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session_id)
            .copied()
        else {
            return;
        };
        let Some(room) = self.shared.get_room(room_id) else {
            return;
        };
        let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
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
        let Some(room) = self.shared.get_room(room_id) else {
            return;
        };
        let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
        let _ = entry.room.drain_all_outbound(outbound);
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
            // Take the reusable room-handle buffer out of its mutex (0 heap allocs when warm) so
            // NO scratch lock or directory lock is held across per-room locks or `on_datagram`.
            let mut room_list = {
                let mut guard = self
                    .shared
                    .tick_rooms_scratch
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                core::mem::take(&mut *guard)
            };
            room_list.clear();
            {
                let rooms = self.shared.rooms.read().unwrap_or_else(|e| e.into_inner());
                for (&room_id, room_arc) in rooms.iter() {
                    room_list.push((room_id, Arc::clone(room_arc)));
                }
            }
            for &(room_id, ref room_arc) in room_list.iter() {
                let frame_count = {
                    let mut entry = room_arc.lock().unwrap_or_else(|e| e.into_inner());
                    let frame_count = entry
                        .room
                        .flush_presence_tick_into(now_ms, &mut scratch.presence)?;
                    let _ = entry.room.take_presence_ui_dirty();
                    if !scratch.presence.expired_peers.is_empty() {
                        any_expired = true;
                        if !entry.ui_subs.is_empty() {
                            for &expired in &scratch.presence.expired_peers {
                                if let Some(bytes) = encode_peer_left_bytes(room_id, expired, now_ms)
                                {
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
                    if frame_count > 0 {
                        scratch.sessions.clear();
                        scratch.sessions.extend(entry.room.joined_sessions());
                    }
                    frame_count
                };
                if frame_count == 0 {
                    continue;
                }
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
            room_list.clear();
            let mut guard = self
                .shared
                .tick_rooms_scratch
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if guard.capacity() < room_list.capacity() {
                *guard = room_list;
            }
        }
        for (room_id, peer_id) in broker_expired {
            self.publish_broker_peer_left(room_id, peer_id, now_ms);
        }
        Ok((total_frames, any_expired))
    }
}
