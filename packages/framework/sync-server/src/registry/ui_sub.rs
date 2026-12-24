//! Unified UI-session room subscription ([`UiRoomSubscription`]) backed by
//! [`nativeview_sync::RoomHandle`] for `nativeview-view` host sessions.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bytes::Bytes;
use nativeview_crdt::{CrdtRecord, PeerId, VersionVector};
use nativeview_sync::{
    AllowAllPolicy, OutboundPacket, PeerPrincipal, PeerRole, People, Person, PresenceFrameView,
    PresenceTable, RESERVED_SERVER_PEER_MIN, RoomHandle, RoomId, RoomPolicy, SessionId, SyncBody,
    SyncDoc, SyncError, SyncFrame, SyncRejectReason,
};
use tokio::sync::{mpsc, watch};

use super::encode::{
    UiSubscriber, encode_presence_snapshot_bytes, notify_ui_sync, snapshot_presence_into_table,
};
use super::{PresenceSubscription, RoomRegistry, RoomUiEvent};
use crate::SyncServerError;
use crate::broker::RoomBrokerKind;

/// Bounded per-UI-session room notification queue capacity.
const UI_SUBSCRIPTION_CAP: usize = 128;

/// Number of per-registry host-session slots in the low 16 bits (`0..=0xFFFF`).
/// Combined with `RegistryShared::host_peer_prefix` in `0..=0xFFFE`, every UI host peer ID
/// falls strictly inside `RESERVED_SERVER_PEER_MIN..RESERVED_SERVER_NODE_PEER_MIN`, guaranteeing
/// zero collisions across cluster nodes and zero overlap with `RoomConfig::server_peer_id`.
const HOST_PEER_LOCAL_MASK: u64 = 0xFFFF;

pub(crate) struct RawUiSubscription {
    pub(crate) sub_id: u64,
    pub(crate) host_peer: PeerId,
    pub(crate) host_doc: SyncDoc,
    pub(crate) host_presence: PresenceTable,
    pub(crate) principal: PeerPrincipal,
    pub(crate) people: People,
    pub(crate) access: watch::Receiver<Option<PeerRole>>,
    pub(crate) rx: mpsc::Receiver<RoomUiEvent>,
    pub(crate) needs_sync_resync: Arc<AtomicBool>,
    pub(crate) needs_presence_resync: Arc<AtomicBool>,
}

/// Live UI-session subscription into a room, pairing a pre-seeded in-process [`RoomHandle`]
/// with its bounded [`RoomUiEvent`] receiver, overflow catch-up flags, and automatic unsubscribe
/// on drop.
pub struct UiRoomSubscription<P: RoomPolicy + Send + 'static = AllowAllPolicy> {
    /// Unique subscription identifier assigned by [`RoomRegistry`].
    pub sub_id: u64,
    /// Target room identifier.
    pub room_id: RoomId,
    /// Reserved server-side [`PeerId`] attributed to mutations originating from this UI session.
    pub host_peer: PeerId,
    /// Presence delivery filter (`None`, `MetaOnly`, or `Full`).
    pub presence_sub: PresenceSubscription,
    /// Pre-seeded in-process [`RoomHandle`] passed to the UI component tree.
    pub room_handle: RoomHandle,
    /// Bounded receiver delivering incremental [`RoomUiEvent`] updates.
    pub rx: mpsc::Receiver<RoomUiEvent>,
    /// Role of this session, `None` once its person lost access: then nothing more may be shown.
    pub access: watch::Receiver<Option<PeerRole>>,
    needs_sync_resync: Arc<AtomicBool>,
    needs_presence_resync: Arc<AtomicBool>,
    registry: RoomRegistry<P>,
}

impl<P: RoomPolicy + Send + 'static> UiRoomSubscription<P> {
    /// Commits host records mutated inside this UI session back into the authoritative `Room::doc`,
    /// broadcasting to all CRDT peers and waking sibling UI sessions (excluding this session).
    ///
    /// The room policy judges them like those of any other peer. What it refuses, this session takes
    /// back. Returns the number of accepted records.
    pub fn commit_host_records(
        &self,
        records: Vec<CrdtRecord>,
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<usize, SyncServerError> {
        self.registry
            .commit_host_records(self, records, now_ms, outbound)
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
        let local_vv = need_sync.then(|| self.room_handle.with_doc(|d| d.version_vector().clone()));
        let (sync_frames, presence_frames) = self.registry.collect_resync_frames(
            self.room_id,
            local_vv.as_ref(),
            need_presence,
            now_ms,
        )?;
        for frame in sync_frames {
            self.room_handle.ingest_sync_frame(frame, now_ms)?;
        }
        if need_presence {
            self.room_handle.with_presence_mut(|tbl| {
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
        Ok(true)
    }
}

impl<P: RoomPolicy + Send + 'static> Drop for UiRoomSubscription<P> {
    fn drop(&mut self) {
        self.registry.unsubscribe_ui(self.room_id, self.sub_id);
    }
}

impl<P: RoomPolicy + Send + 'static> RoomRegistry<P> {
    /// Opens an in-process [`UiRoomSubscription`] seeded with `room_id`'s current authoritative
    /// `SyncDoc` and `PresenceTable`, filtering presence updates by `presence_sub`.
    ///
    /// The room policy decides whether `person` may take part, now and whenever access is checked
    /// again ([`Self::recheck_access`]).
    pub fn open_ui_subscription(
        &self,
        room_id: RoomId,
        person: &Person,
        presence_sub: PresenceSubscription,
        now_ms: u64,
    ) -> Result<UiRoomSubscription<P>, SyncServerError> {
        let raw = self.open_ui_subscription_raw(room_id, person, presence_sub, now_ms)?;
        let room_handle = RoomHandle::from_doc(room_id, raw.host_doc, raw.host_presence);
        let PeerPrincipal { person, role, .. } = raw.principal;
        room_handle.set_in_process_people(person, role, raw.people);
        Ok(UiRoomSubscription {
            sub_id: raw.sub_id,
            room_id,
            host_peer: raw.host_peer,
            presence_sub,
            room_handle,
            access: raw.access,
            rx: raw.rx,
            needs_sync_resync: raw.needs_sync_resync,
            needs_presence_resync: raw.needs_presence_resync,
            registry: self.clone(),
        })
    }

    pub(crate) fn open_ui_subscription_raw(
        &self,
        room_id: RoomId,
        person: &Person,
        presence_sub: PresenceSubscription,
        now_ms: u64,
    ) -> Result<RawUiSubscription, SyncServerError> {
        let sub_id = self.shared.next_sub_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel(UI_SUBSCRIPTION_CAP);
        let needs_sync_resync = Arc::new(AtomicBool::new(false));
        let needs_presence_resync = Arc::new(AtomicBool::new(false));

        let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard
            .rooms
            .get_mut(&room_id)
            .ok_or(SyncServerError::RoomNotFound(room_id))?;

        // The numbers start over after 65,536 sessions, and a restarted server may draw the prefix of
        // an earlier one. What was written then must keep its author.
        let host_peer = (0..=HOST_PEER_LOCAL_MASK)
            .map(|_| {
                let offset = &self.shared.next_host_peer_offset;
                let slot = offset.fetch_add(1, Ordering::Relaxed) & HOST_PEER_LOCAL_MASK;
                PeerId::new(RESERVED_SERVER_PEER_MIN | (self.shared.host_peer_prefix << 16) | slot)
            })
            .find(|&peer| {
                let taken = entry.ui_subs.iter().any(|s| s.principal.peer_id == peer);
                !taken && entry.room.is_unused_peer(peer)
            })
            .ok_or(SyncServerError::PoolOverloaded)?;
        let principal = entry
            .room
            .admit_hosted(person, host_peer, PeerRole::ThinClient)?;
        let (access_tx, access) = watch::channel(Some(principal.role));

        let cfg = *entry.room.config();
        let mut host_doc =
            SyncDoc::with_limits(host_peer, cfg.max_slots, cfg.max_out_of_order_gaps);
        host_doc.set_room_epoch(entry.room.room_epoch());
        let initial_delta = entry.room.doc().full_delta_since(&VersionVector::new());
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
            principal: principal.clone(),
            access: access_tx,
            tx,
            needs_sync_resync: Arc::clone(&needs_sync_resync),
            needs_presence_resync: Arc::clone(&needs_presence_resync),
        });

        Ok(RawUiSubscription {
            sub_id,
            host_peer,
            host_doc,
            host_presence,
            principal,
            people: entry.room.people().clone(),
            access,
            rx,
            needs_sync_resync,
            needs_presence_resync,
        })
    }

    pub(crate) fn collect_resync_frames(
        &self,
        room_id: RoomId,
        local_vv: Option<&VersionVector>,
        need_presence: bool,
        now_ms: u64,
    ) -> Result<(Vec<SyncFrame>, Vec<Bytes>), SyncServerError> {
        let mut sync_frames = Vec::new();
        let mut presence_frames: Vec<Bytes> = Vec::new();
        let guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard
            .rooms
            .get(&room_id)
            .ok_or(SyncServerError::RoomNotFound(room_id))?;
        if let Some(vv) = local_vv {
            let people = entry.room.people().update_since(0, |_| true);
            sync_frames.push(SyncFrame::new(room_id, SyncBody::People(people)));
            let catchup = entry.room.doc().full_delta_since(vv);
            if !catchup.records.is_empty() || !vv.dominates(entry.room.doc().version_vector()) {
                sync_frames.push(
                    SyncFrame::new(
                        room_id,
                        SyncBody::SyncDelta {
                            room_epoch: entry.room.room_epoch(),
                            delta: catchup,
                        },
                    )
                    .as_catch_up(vv.clone()),
                );
            }
        }
        if need_presence {
            presence_frames =
                encode_presence_snapshot_bytes(room_id, entry.room.presence(), now_ms)?;
        }
        Ok((sync_frames, presence_frames))
    }

    /// Merges what a hosted session wrote into the room, as far as the policy allows, and passes it
    /// on to peers, other hosted sessions, and other nodes.
    fn commit_host_records(
        &self,
        sub: &UiRoomSubscription<P>,
        records: Vec<CrdtRecord>,
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<usize, SyncServerError> {
        if records.is_empty() {
            return Ok(0);
        }
        let room_id = sub.room_id;
        let has_broker = self.has_broker();
        let count = records.len();
        let units = sub.room_handle.units_among(&records);
        let mut frames = Vec::new();
        let (accepted, people) = {
            let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
            let entry = guard
                .rooms
                .get_mut(&room_id)
                .ok_or(SyncServerError::RoomNotFound(room_id))?;
            let own = entry.ui_subs.iter().find(|s| s.sub_id == sub.sub_id);
            let Some(principal) = own.map(|s| s.principal.clone()) else {
                let reason = SyncRejectReason::AccessRevoked;
                return Err(SyncError::Unauthorized(reason).into());
            };
            let refused =
                entry
                    .room
                    .commit_hosted_records(&principal, records, units, now_ms, &mut frames)?;
            if !refused.is_empty() {
                sub.room_handle.take_back_refused(&entry.room, &refused);
                sub.needs_sync_resync.store(true, Ordering::Release);
            }
            let people = entry.announce_people(room_id, has_broker);
            let _ = entry.room.drain_all_outbound(outbound);
            for bytes in &frames {
                notify_ui_sync(&mut entry.ui_subs, bytes.clone(), Some(sub.sub_id));
            }
            (count - refused.len(), people)
        };
        if has_broker {
            for bytes in people.into_iter().chain(frames) {
                self.publish_broker_packet(RoomBrokerKind::CrdtDelta, room_id, &bytes);
            }
        }
        Ok(accepted)
    }

    pub(crate) fn unsubscribe_ui(&self, room_id: RoomId, sub_id: u64) {
        let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.rooms.get_mut(&room_id) {
            entry.ui_subs.retain(|s| s.sub_id != sub_id);
        }
    }
}
