//! Unified UI-session room subscription ([`UiRoomSubscription`]) backed by
//! [`nativeview_sync::RoomHandle`], shared across Dioxus and `nativeview-view` host sessions.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_interop::crdt::{CrdtRecord, PeerId};
use nativeview_sync::{
    AllowAllPolicy, OutboundPacket, PresenceFrameView, RoomHandle, RoomId, RoomPolicy, SessionId,
};
use tokio::sync::mpsc;

use super::{PresenceSubscription, RoomRegistry, RoomUiEvent};
use crate::SyncServerError;

/// Live UI-session subscription into a room, pairing a pre-seeded in-process [`RoomHandle`]
/// with its bounded [`RoomUiEvent`] receiver, overflow catch-up flags, and automatic unsubscribe
/// on drop.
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

/// Alias for [`UiRoomSubscription`] used by `feature = "view"` callers.
#[cfg(feature = "view")]
pub type ViewUiRoomSubscription<P = AllowAllPolicy> = UiRoomSubscription<P>;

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

    /// Opens an in-process [`ViewUiRoomSubscription`] seeded with `room_id`'s current authoritative
    /// `SyncDoc` and `PresenceTable` for `nativeview-sync-view` / `ReactiveSurface` host sessions.
    #[cfg(feature = "view")]
    #[inline]
    pub fn open_view_ui_subscription(
        &self,
        room_id: RoomId,
        presence_sub: PresenceSubscription,
        now_ms: u64,
    ) -> Result<ViewUiRoomSubscription<P>, SyncServerError> {
        self.open_ui_subscription(room_id, presence_sub, now_ms)
    }
}
