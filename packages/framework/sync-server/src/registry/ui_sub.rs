//! Unified UI-session room subscription ([`UiRoomSubscription`]) backed by
//! [`nativeview_sync::RoomHandle`] for `nativeview-view` host sessions.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use bytes::Bytes;
use nativeview_interop::crdt::{CrdtRecord, PeerId, VersionVector};
use nativeview_sync::{
    AllowAllPolicy, OutboundPacket, PresenceFrameView, PresenceTable, RoomHandle, RoomId,
    RoomPolicy, SessionId, SyncBody, SyncDoc, SyncFrame, RESERVED_SERVER_PEER_MIN,
    SYNC_FLAG_FULL_SNAPSHOT,
};
use tokio::sync::mpsc;

use super::encode::{
    encode_presence_snapshot_bytes, snapshot_presence_into_table, UiSubscriber,
};
use super::{PresenceSubscription, RoomRegistry, RoomUiEvent};
use crate::SyncServerError;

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
        let local_vv = need_sync.then(|| self.room_handle.with_doc(|d| d.version_vector().clone()));
        let (sync_frame, presence_frames) = self.registry.collect_resync_frames(
            self.room_id,
            local_vv.as_ref(),
            need_presence,
            now_ms,
        )?;
        if let Some(frame) = sync_frame {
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
    pub fn open_ui_subscription(
        &self,
        room_id: RoomId,
        presence_sub: PresenceSubscription,
        now_ms: u64,
    ) -> Result<UiRoomSubscription<P>, SyncServerError> {
        let raw = self.open_ui_subscription_raw(room_id, presence_sub, now_ms)?;
        Ok(UiRoomSubscription {
            sub_id: raw.sub_id,
            room_id,
            host_peer: raw.host_peer,
            presence_sub,
            room_handle: RoomHandle::from_doc(room_id, raw.host_doc, raw.host_presence),
            rx: raw.rx,
            needs_sync_resync: raw.needs_sync_resync,
            needs_presence_resync: raw.needs_presence_resync,
            registry: self.clone(),
        })
    }

    pub(crate) fn open_ui_subscription_raw(
        &self,
        room_id: RoomId,
        presence_sub: PresenceSubscription,
        now_ms: u64,
    ) -> Result<RawUiSubscription, SyncServerError> {
        let sub_id = self.shared.next_sub_id.fetch_add(1, Ordering::Relaxed);
        let local_slot = self
            .shared
            .next_host_peer_offset
            .fetch_add(1, Ordering::Relaxed)
            & HOST_PEER_LOCAL_MASK;
        let host_peer = PeerId::new(
            RESERVED_SERVER_PEER_MIN | (self.shared.host_peer_prefix << 16) | local_slot,
        );
        let (tx, rx) = mpsc::channel(UI_SUBSCRIPTION_CAP);
        let needs_sync_resync = Arc::new(AtomicBool::new(false));
        let needs_presence_resync = Arc::new(AtomicBool::new(false));

        let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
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

        Ok(RawUiSubscription {
            sub_id,
            host_peer,
            host_doc,
            host_presence,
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
    ) -> Result<(Option<SyncFrame>, Vec<Bytes>), SyncServerError> {
        let mut sync_frame = None;
        let mut presence_frames: Vec<Bytes> = Vec::new();
        let guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard
            .rooms
            .get(&room_id)
            .ok_or(SyncServerError::RoomNotFound(room_id))?;
        if let Some(vv) = local_vv {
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
        Ok((sync_frame, presence_frames))
    }

    pub(crate) fn unsubscribe_ui(&self, room_id: RoomId, sub_id: u64) {
        let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.rooms.get_mut(&room_id) {
            entry.ui_subs.retain(|s| s.sub_id != sub_id);
        }
    }
}
