//! Multi-room registry ([`RoomRegistry`]) coordinating authoritative `nativeview-sync::Room` instances,
//! zero-allocation 20–30 Hz presence ticks ([`SyncPresenceTickScratch`]), CRDT peer routing,
//! abrupt disconnect eviction, horizontal [`crate::broker::RoomBroker`] bridging, and
//! presence-isolated subscriptions for server-side `UiHostSession`s.

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use nativeview_crdt::{CrdtRecord, PeerId};
use nativeview_sync::{
    AllowAllPolicy, Connection, OutboundPacket, Room, RoomConfig, RoomId, RoomPolicy, SessionId,
    SyncDoc, SyncError, SystemSyncRandom,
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
    /// Revision of the room's people that hosted sessions and other nodes were told about.
    pub(crate) people_announced: u64,
}

impl<P: RoomPolicy> RoomEntry<P> {
    fn new(room: Room<P>) -> Self {
        Self {
            people_announced: room.people().revision(),
            room,
            ui_subs: Vec::new(),
            last_resync_snapshot: None,
            last_resync_request_ms: None,
            needs_broker_resync: false,
        }
    }
}

pub(crate) struct RegistryInner<P: RoomPolicy> {
    pub(crate) rooms: HashMap<RoomId, RoomEntry<P>>,
    pub(crate) session_to_room: HashMap<SessionId, RoomId>,
    /// Who the server found behind each transport session.
    pub(crate) connections: HashMap<SessionId, Connection>,
}

pub(crate) struct BrokerAttachment {
    pub(crate) attachment_id: u64,
    pub(crate) node_id: u64,
    pub(crate) broker: Arc<dyn RoomBroker>,
}

pub(crate) type WireOutboundHook = Arc<dyn Fn(&mut Vec<(SessionId, OutboundPacket)>) + Send + Sync>;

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
                    connections: HashMap::new(),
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
    ///
    /// # Panics
    ///
    /// When the operating system has no random numbers.
    pub fn create_room(&self, config: RoomConfig, policy: P) -> RoomId {
        let room_id = config.room_id;
        let room = Room::with_policy(config, policy, &SystemSyncRandom);
        self.insert_room(room_id, room.expect("the system has random numbers"));
        room_id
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
    fn insert_room(&self, room_id: RoomId, mut room: Room<P>) {
        let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = guard.rooms.remove(&room_id) {
            room.ask_to_join(old.room.joined_sessions());
            guard.session_to_room.retain(|_, room| *room != room_id);
        }
        guard.rooms.insert(room_id, RoomEntry::new(room));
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
