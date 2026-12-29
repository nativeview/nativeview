//! Pluggable [`RoomHandle`] & [`SyncRoomRuntime`] backing both local-first [`SyncClient`]
//! sessions and in-process server/SSR [`SyncDoc`] + [`PresenceTable`] sessions with zero-polling
//! UI wake callbacks and zero-allocation dirty draining.

mod ingest;
mod ops;
mod people;
mod presence;
#[cfg(not(target_arch = "wasm32"))]
pub mod service;
mod state;
mod text;
mod unit;

use std::collections::BTreeMap;

use crate::client::RejectedOp;
use crate::clock::{SyncClock, default_sync_clock};
use crate::random::SyncRandom;
use crate::{
    PeerId, PeerRole, People, PresenceTable, RoomId, RoomStatus, Shared, StateKey, SyncClient,
    SyncDoc, SyncError, SyncSlotId, SyncSlotKind,
};

pub(crate) use state::{InProcessRoom, RuntimeState, SyncLock, SyncRoomBackend};
pub use state::{DirtyUiSnapshot, OutboundWakeCb, OutboundWakeKind, SyncListItem, UiWakeCb};
pub use text::TextEditor;

/// Shared interior-mutable runtime backing [`RoomHandle`].
pub struct SyncRoomRuntime {
    pub(crate) state: SyncLock<RuntimeState>,
}

/// Ergonomic alias for [`SyncRoomRuntime`].
pub type SyncRuntime = SyncRoomRuntime;

/// Cloneable, `PartialEq` room handle shared across
/// `nativeview-sync-view`, `nativeview-sync-web`, and `nativeview-sync-server`.
#[derive(Clone)]
pub struct RoomHandle(pub(crate) Shared<SyncRoomRuntime>);

impl PartialEq for RoomHandle {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Shared::ptr_eq(&self.0, &other.0)
    }
}

impl RoomHandle {
    /// Wraps a local-first [`SyncClient`] with the platform default clock.
    pub fn from_client(client: SyncClient) -> Self {
        Self::from_client_with_clock(client, default_sync_clock())
    }

    /// Wraps a local-first [`SyncClient`] with an explicit [`SyncClock`].
    pub fn from_client_with_clock(client: SyncClient, clock: Shared<dyn SyncClock>) -> Self {
        Self(Shared::new(SyncRoomRuntime {
            state: SyncLock::new(RuntimeState::new(
                SyncRoomBackend::Client(Box::new(client)),
                clock,
            )),
        }))
    }

    /// Creates a fresh local-first offline-ready [`SyncClient`] room handle.
    ///
    /// Fails with [`SyncError::NoRandom`] when `random` does.
    pub fn local_client(room_id: RoomId, random: &dyn SyncRandom) -> Result<Self, SyncError> {
        SyncClient::new(room_id, random).map(Self::from_client)
    }

    /// Wraps an in-process server/SSR [`SyncDoc`] + [`PresenceTable`] directly (default status
    /// [`RoomStatus::Connected`]) so identical UI components mount inside server host sessions.
    pub fn from_doc(room_id: RoomId, doc: SyncDoc, presence: PresenceTable) -> Self {
        Self::from_doc_with_clock(room_id, doc, presence, default_sync_clock())
    }

    /// Wraps an in-process [`SyncDoc`] + [`PresenceTable`] with an explicit [`SyncClock`].
    pub fn from_doc_with_clock(
        room_id: RoomId,
        doc: SyncDoc,
        presence: PresenceTable,
        clock: Shared<dyn SyncClock>,
    ) -> Self {
        Self(Shared::new(SyncRoomRuntime {
            state: SyncLock::new(RuntimeState::new(
                SyncRoomBackend::InProcess(Box::new(InProcessRoom {
                    room_id,
                    doc,
                    presence,
                    status: RoomStatus::Connected,
                    host_records: Vec::new(),
                    open_unit: None,
                    person: None,
                    role: PeerRole::CrdtPeer,
                    people: People::default(),
                    key_rejections: BTreeMap::new(),
                })),
                clock,
            )),
        }))
    }

    /// Returns this room's [`RoomId`].
    #[inline]
    pub fn room_id(&self) -> RoomId {
        self.0.state.with(|st| st.backend.room_id())
    }

    /// Returns the local [`PeerId`] bound to this room handle.
    #[inline]
    pub fn peer_id(&self) -> PeerId {
        self.0.state.with(|st| st.backend.peer_id())
    }

    /// Returns the current [`RoomStatus`].
    #[inline]
    pub fn status(&self) -> RoomStatus {
        self.0.state.with(|st| st.backend.status())
    }

    /// Why the room does not take this client, while [`Self::status`] is [`RoomStatus::Refused`].
    pub fn join_refusal(&self) -> Option<RejectedOp> {
        self.0.state.with(|st| match &st.backend {
            SyncRoomBackend::Client(c) => c.join_refusal().cloned(),
            SyncRoomBackend::InProcess(_) => None,
        })
    }

    /// Samples the room's configured [`SyncClock`] in milliseconds.
    #[inline]
    pub fn now_ms(&self) -> u64 {
        self.0.state.with(|st| st.clock.now_ms())
    }

    /// Replaces the [`SyncClock`] used for HLC timestamps and presence expiration checks.
    pub fn set_clock(&self, clock: Shared<dyn SyncClock>) {
        self.0.state.with(|st| st.clock = clock);
    }

    /// Registers a zero-polling UI wake callback, returning a cancellation token.
    pub fn set_ui_wake_callback(&self, cb: UiWakeCb) -> u64 {
        self.0.state.with(|st| {
            let tok = st.next_cb_token;
            st.next_cb_token = st.next_cb_token.wrapping_add(1).max(1);
            st.ui_wake = Some((tok, cb));
            tok
        })
    }

    /// Clears the UI wake callback iff `token` matches the currently installed callback.
    pub fn clear_ui_wake_callback(&self, token: u64) {
        self.0.state.with(|st| {
            if st.ui_wake.as_ref().is_some_and(|(t, _)| *t == token) {
                st.ui_wake = None;
            }
        });
    }

    /// Registers a transport outbound notification callback.
    pub fn set_outbound_callback(&self, cb: OutboundWakeCb) -> u64 {
        self.0.state.with(|st| {
            let tok = st.next_cb_token;
            st.next_cb_token = st.next_cb_token.wrapping_add(1).max(1);
            st.outbound_wake = Some((tok, cb));
            tok
        })
    }

    /// Clears the transport outbound callback iff `token` matches.
    pub fn clear_outbound_callback(&self, token: u64) {
        self.0.state.with(|st| {
            if st.outbound_wake.as_ref().is_some_and(|(t, _)| *t == token) {
                st.outbound_wake = None;
            }
        });
    }

    /// Wakes the mounted UI drain hook if one is attached.
    #[inline]
    pub fn notify_ui(&self) {
        if let Some(cb) = self.0.state.with(|st| st.ui_cb()) {
            cb();
        }
    }

    /// Updates status for in-process host rooms (or wakes UI if status changed).
    pub fn set_in_process_status(&self, new_status: RoomStatus) {
        let wake = self.0.state.with(|st| {
            if let SyncRoomBackend::InProcess(ip) = &mut st.backend {
                ip.status = new_status;
            }
            st.sync_versions_and_pick_wake(false)
        });
        if let Some(cb) = wake {
            cb();
        }
    }

    /// Runs a read-only closure over the underlying [`SyncClient`] (`None` for in-process docs).
    pub fn with_client<R>(&self, f: impl FnOnce(&SyncClient) -> R) -> Option<R> {
        self.0.state.with(|st| match &st.backend {
            SyncRoomBackend::Client(c) => Some(f(c)),
            SyncRoomBackend::InProcess(_) => None,
        })
    }

    /// Runs a mutable closure over the underlying [`SyncClient`] (`None` for in-process docs),
    /// waking UI ONLY when doc slots, status, peer ID, or presence changed.
    pub fn with_client_mut<R>(&self, f: impl FnOnce(&mut SyncClient) -> R) -> Option<R> {
        let (out, wake) = self.0.state.with(|st| match &mut st.backend {
            SyncRoomBackend::Client(c) => {
                let out = f(c);
                let dirty_slots = c.doc().has_dirty_slots();
                let wake = st.sync_versions_and_pick_wake(dirty_slots);
                (Some(out), wake)
            }
            SyncRoomBackend::InProcess(_) => (None, None),
        });
        if let Some(cb) = wake {
            cb();
        }
        out
    }

    /// Runs a read-only closure over the underlying [`SyncDoc`].
    pub fn with_doc<R>(&self, f: impl FnOnce(&SyncDoc) -> R) -> R {
        self.0.state.with(|st| f(st.backend.doc()))
    }

    /// Runs a mutable closure over the underlying [`SyncDoc`] and wakes UI iff any slot, status,
    /// peer ID, or presence became dirty.
    pub fn with_doc_mut<R>(&self, f: impl FnOnce(&mut SyncDoc) -> R) -> R {
        let (out, wake) = self.0.state.with(|st| {
            let out = f(st.backend.doc_mut());
            let dirty_slots = st.backend.doc().has_dirty_slots();
            let wake = st.sync_versions_and_pick_wake(dirty_slots);
            (out, wake)
        });
        if let Some(cb) = wake {
            cb();
        }
        out
    }

    /// Runs a mutable closure over the underlying [`PresenceTable`] and wakes UI if presence
    /// metadata or cursors changed.
    pub fn with_presence_mut<R>(&self, f: impl FnOnce(&mut PresenceTable) -> R) -> R {
        let (out, wake) = self.0.state.with(|st| {
            let out = f(st.backend.presence_mut());
            let wake = st.sync_versions_and_pick_wake(false);
            (out, wake)
        });
        if let Some(cb) = wake {
            cb();
        }
        out
    }

    /// Ensures a dense [`SyncSlotId`] exists for `(key, kind)` and returns `(slot, data_version)`.
    pub fn ensure_slot(
        &self,
        key: StateKey,
        kind: SyncSlotKind,
    ) -> Result<(SyncSlotId, u32), SyncError> {
        self.0.state.with(|st| {
            let doc = st.backend.doc_mut();
            let slot = doc.ensure_slot_for_key(key, kind)?;
            let ver = doc.meta(slot).map_or(0, |m| m.data_version);
            Ok((slot, ver))
        })
    }

    /// Retains a UI subscriber reference on `slot`.
    #[inline]
    pub fn retain_slot(&self, slot: SyncSlotId) {
        self.0.state.with(|st| {
            let _ = st.backend.doc_mut().retain_slot(slot);
        });
    }

    /// Releases a UI subscriber reference on `slot`.
    #[inline]
    pub fn release_slot(&self, slot: SyncSlotId) {
        self.0.state.with(|st| {
            let _ = st.backend.doc_mut().release_slot(slot);
        });
    }

    /// Drains all dirty `(SyncSlotId, data_version)` pairs into caller-owned `out` with **0 heap
    /// allocations** (when `out` has capacity) and returns the latest non-slot versions.
    pub fn drain_dirty_ui(&self, out: &mut Vec<(SyncSlotId, u32)>) -> DirtyUiSnapshot {
        out.clear();
        self.0.state.with(|st| {
            let _ = st.sync_versions_and_pick_wake(false);
            let RuntimeState {
                backend,
                dirty_id_scratch,
                status_version,
                presence_meta_version,
                presence_cursor_version,
                presence_local_cursor_version,
                ..
            } = st;
            let doc = backend.doc_mut();
            doc.drain_dirty_slots(dirty_id_scratch);
            for &slot in dirty_id_scratch.iter() {
                if let Some(meta) = doc.meta(slot) {
                    out.push((slot, meta.data_version));
                }
            }
            DirtyUiSnapshot {
                status_version: *status_version,
                presence_meta_version: *presence_meta_version,
                presence_cursor_version: *presence_cursor_version,
                presence_local_cursor_version: *presence_local_cursor_version,
            }
        })
    }

    /// Enables reactive UI wakeups when local cursor coordinates change (lazily enabled by `.all()`).
    #[inline]
    pub fn mark_local_cursor_watched(&self) {
        self.0.state.with(|st| {
            st.local_cursor_watched = true;
        });
    }

    /// Returns the current signal versions without draining dirty slots.
    pub fn current_ui_versions(&self) -> DirtyUiSnapshot {
        self.0.state.with(|st| DirtyUiSnapshot {
            status_version: st.status_version,
            presence_meta_version: st.presence_meta_version,
            presence_cursor_version: st.presence_cursor_version,
            presence_local_cursor_version: st.presence_local_cursor_version,
        })
    }
}
