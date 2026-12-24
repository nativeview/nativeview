//! Pluggable [`RoomHandle`] & [`SyncRoomRuntime`] backing both local-first [`SyncClient`]
//! sessions and in-process server/SSR [`SyncDoc`] + [`PresenceTable`] sessions with zero-polling
//! UI wake callbacks and zero-allocation dirty draining.

mod ops;
mod text;
#[cfg(not(target_arch = "wasm32"))]
pub mod service;

use core::any::TypeId;

use nativeview_crdt::text::TextHistory;

use crate::clock::{default_sync_clock, SyncClock};
use crate::handles::SharedAny;
use crate::presence::state::{LocalPresenceState, PresenceSnapshotCaches};
use crate::{
    CrdtRecord, OpId, PeerId, PresenceTable, RoomId, RoomStatus, Shared, StateKey, SyncBody,
    SyncClient, SyncDoc, SyncError, SyncFrame, SyncSlotId, SyncSlotKind,
};

pub use text::TextEditor;

/// Visible item in a synced RGA list (`use_synced_list`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncListItem<T> {
    /// Stable RGA insertion [`OpId`] uniquely identifying this item.
    pub id: OpId,
    /// Decoded item value.
    pub value: T,
}

/// Reason a transport layer is woken to flush outbound traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundWakeKind {
    /// Local CRDT mutation queued for reliable `SyncDelta` delivery.
    SyncDelta,
    /// Local presence cursor or metadata changed (throttled/datagram delivery).
    Presence,
    /// Room lifecycle change (connect/disconnect/digest).
    Lifecycle,
}

/// Snapshot of non-slot room signal versions returned by [`RoomHandle::drain_dirty_ui`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirtyUiSnapshot {
    /// Monotonic version counter bumped when [`RoomStatus`] changes.
    pub status_version: u32,
    /// Monotonic version counter bumped on peer join, leave, or metadata edits.
    pub presence_meta_version: u32,
    /// Monotonic version counter bumped on remote cursor or metadata updates.
    pub presence_cursor_version: u32,
    /// Monotonic version counter bumped when the local peer's cursor changes.
    pub presence_local_cursor_version: u32,
}

/// Target-adaptive UI wake callback (`Send + Sync` on native, single-threaded on `wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub type UiWakeCb = Shared<dyn Fn() + Send + Sync>;
/// Target-adaptive UI wake callback (`Send + Sync` on native, single-threaded on `wasm32`).
#[cfg(target_arch = "wasm32")]
pub type UiWakeCb = Shared<dyn Fn()>;

/// Target-adaptive transport outbound wake callback (`Send + Sync` on native, single-threaded on `wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub type OutboundWakeCb = Shared<dyn Fn(OutboundWakeKind) + Send + Sync>;
/// Target-adaptive transport outbound wake callback (`Send + Sync` on native, single-threaded on `wasm32`).
#[cfg(target_arch = "wasm32")]
pub type OutboundWakeCb = Shared<dyn Fn(OutboundWakeKind)>;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct SyncLock<T>(std::sync::Mutex<T>);

#[cfg(not(target_arch = "wasm32"))]
impl<T> SyncLock<T> {
    #[inline]
    pub(crate) fn new(val: T) -> Self {
        Self(std::sync::Mutex::new(val))
    }

    #[inline]
    pub(crate) fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) struct SyncLock<T>(core::cell::RefCell<T>);

#[cfg(target_arch = "wasm32")]
impl<T> SyncLock<T> {
    #[inline]
    pub(crate) fn new(val: T) -> Self {
        Self(core::cell::RefCell::new(val))
    }

    #[inline]
    pub(crate) fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self.0.borrow_mut())
    }
}

pub(crate) struct InProcessRoom {
    pub(crate) room_id: RoomId,
    pub(crate) doc: SyncDoc,
    pub(crate) presence: PresenceTable,
    pub(crate) status: RoomStatus,
    pub(crate) host_records: Vec<CrdtRecord>,
}

pub(crate) enum SyncRoomBackend {
    Client(Box<SyncClient>),
    InProcess(Box<InProcessRoom>),
}

impl SyncRoomBackend {
    #[inline]
    pub(crate) fn room_id(&self) -> RoomId {
        match self {
            Self::Client(c) => c.room_id(),
            Self::InProcess(ip) => ip.room_id,
        }
    }

    #[inline]
    pub(crate) fn peer_id(&self) -> PeerId {
        match self {
            Self::Client(c) => c.peer_id(),
            Self::InProcess(ip) => ip.doc.local_peer(),
        }
    }

    #[inline]
    pub(crate) fn status(&self) -> RoomStatus {
        match self {
            Self::Client(c) => c.status(),
            Self::InProcess(ip) => ip.status,
        }
    }

    #[inline]
    pub(crate) fn doc(&self) -> &SyncDoc {
        match self {
            Self::Client(c) => c.doc(),
            Self::InProcess(ip) => &ip.doc,
        }
    }

    #[inline]
    pub(crate) fn doc_mut(&mut self) -> &mut SyncDoc {
        match self {
            Self::Client(c) => c.doc_mut(),
            Self::InProcess(ip) => &mut ip.doc,
        }
    }

    #[inline]
    pub(crate) fn presence(&self) -> &PresenceTable {
        match self {
            Self::Client(c) => c.presence(),
            Self::InProcess(ip) => &ip.presence,
        }
    }

    #[inline]
    pub(crate) fn presence_mut(&mut self) -> &mut PresenceTable {
        match self {
            Self::Client(c) => c.presence_mut(),
            Self::InProcess(ip) => &mut ip.presence,
        }
    }
}

pub(crate) struct RuntimeState {
    pub(crate) backend: SyncRoomBackend,
    pub(crate) clock: Shared<dyn SyncClock>,
    pub(crate) last_status: RoomStatus,
    pub(crate) last_peer_id: PeerId,
    pub(crate) status_version: u32,
    pub(crate) presence_meta_version: u32,
    pub(crate) presence_cursor_version: u32,
    pub(crate) presence_local_cursor_version: u32,
    pub(crate) local_cursor_watched: bool,
    pub(crate) local_presence: LocalPresenceState,
    pub(crate) presence_caches: PresenceSnapshotCaches,
    pub(crate) list_caches: Vec<Option<(u32, TypeId, SharedAny)>>,
    pub(crate) text_history: TextHistory<StateKey>,
    pub(crate) dirty_id_scratch: Vec<SyncSlotId>,
    pub(crate) next_cb_token: u64,
    pub(crate) ui_wake: Option<(u64, UiWakeCb)>,
    pub(crate) outbound_wake: Option<(u64, OutboundWakeCb)>,
}

impl RuntimeState {
    fn new(backend: SyncRoomBackend, clock: Shared<dyn SyncClock>) -> Self {
        let initial_status = backend.status();
        let initial_peer = backend.peer_id();
        Self {
            backend,
            clock,
            last_status: initial_status,
            last_peer_id: initial_peer,
            status_version: 1,
            presence_meta_version: 1,
            presence_cursor_version: 1,
            presence_local_cursor_version: 1,
            local_cursor_watched: false,
            local_presence: LocalPresenceState::default(),
            presence_caches: PresenceSnapshotCaches::default(),
            list_caches: Vec::new(),
            text_history: TextHistory::new(),
            dirty_id_scratch: Vec::with_capacity(32),
            next_cb_token: 1,
            ui_wake: None,
            outbound_wake: None,
        }
    }

    /// Reconciles status + remote/local presence dirty flags into monotonic versions and returns
    /// the UI wake callback iff any UI-visible state changed.
    pub(crate) fn sync_versions_and_pick_wake(&mut self, slots_changed: bool) -> Option<UiWakeCb> {
        let mut any_changed = slots_changed;
        let cur_status = self.backend.status();
        if cur_status != self.last_status {
            self.last_status = cur_status;
            self.status_version = self.status_version.wrapping_add(1);
            any_changed = true;
        }

        let cur_peer = self.backend.peer_id();
        let peer_rebound = cur_peer != self.last_peer_id;
        if peer_rebound {
            self.last_peer_id = cur_peer;
        }

        let (remote_meta, remote_cursor) = self.backend.presence_mut().take_ui_dirty();
        let meta_changed = remote_meta || self.local_presence.take_meta_dirty() || peer_rebound;
        let remote_cursor_changed = remote_cursor || meta_changed;
        let local_cursor_changed = self.local_presence.take_cursor_dirty() || meta_changed;

        if meta_changed {
            self.presence_meta_version = self.presence_meta_version.wrapping_add(1);
            self.presence_caches.invalidate_meta();
            any_changed = true;
        }
        if remote_cursor_changed {
            self.presence_cursor_version = self.presence_cursor_version.wrapping_add(1);
            self.presence_caches.invalidate_cursor();
            any_changed = true;
        }
        if local_cursor_changed {
            self.presence_local_cursor_version = self.presence_local_cursor_version.wrapping_add(1);
            self.presence_caches.invalidate_all();
            if self.local_cursor_watched {
                any_changed = true;
            }
        }

        if any_changed {
            self.ui_wake.as_ref().map(|(_, cb)| Shared::clone(cb))
        } else {
            None
        }
    }

    #[inline]
    pub(crate) fn outbound_cb(&self) -> Option<OutboundWakeCb> {
        self.outbound_wake.as_ref().map(|(_, cb)| Shared::clone(cb))
    }

    #[inline]
    pub(crate) fn ui_cb(&self) -> Option<UiWakeCb> {
        self.ui_wake.as_ref().map(|(_, cb)| Shared::clone(cb))
    }
}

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
    pub fn local_client(room_id: RoomId, peer_id: PeerId) -> Self {
        Self::from_client(SyncClient::new(room_id, peer_id))
    }

    /// Creates a fresh local-first [`SyncClient`] room handle with an explicit [`SyncClock`].
    pub fn local_client_with_clock(
        room_id: RoomId,
        peer_id: PeerId,
        clock: Shared<dyn SyncClock>,
    ) -> Self {
        Self::from_client_with_clock(SyncClient::new(room_id, peer_id), clock)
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

    /// Ingests a decoded [`SyncFrame`] into the room runtime and wakes UI on change.
    pub fn ingest_sync_frame(&self, frame: SyncFrame, now_ms: u64) -> Result<(), SyncError> {
        let (res, wake, outbound) = self.0.state.with(|st| match &mut st.backend {
            SyncRoomBackend::Client(c) => {
                let res = c.handle_sync_frame(frame, now_ms);
                if let Some(shift) = c.take_renumbered() {
                    st.text_history.renumber(&shift);
                }
                for (key, ids) in c.take_refused_text() {
                    st.text_history.forget(&key, ids);
                }
                let has_out = c.has_sync_outbound();
                let dirty_slots = c.doc().has_dirty_slots();
                let wake = st.sync_versions_and_pick_wake(dirty_slots);
                let outbound = has_out.then(|| st.outbound_cb()).flatten();
                (res, wake, outbound)
            }
            SyncRoomBackend::InProcess(ip) => {
                let completes = frame.completes(ip.doc.version_vector());
                let res = if frame.room_id != ip.room_id {
                    Err(SyncError::RoomMismatch {
                        expected: ip.room_id,
                        actual: frame.room_id,
                    })
                } else {
                    match frame.body {
                        SyncBody::SyncDelta { room_epoch, delta } => {
                            let expected_epoch = ip.doc.room_epoch();
                            if expected_epoch != 0 && room_epoch != expected_epoch {
                                Err(SyncError::EpochMismatch {
                                    expected: expected_epoch,
                                    actual: room_epoch,
                                })
                            } else {
                                ip.doc
                                    .apply_delta_with_frontier(
                                        &delta,
                                        now_ms,
                                        completes,
                                    )
                                    .map(|_| ())
                            }
                        }
                        _ => Ok(()),
                    }
                };
                let dirty_slots = ip.doc.has_dirty_slots();
                let wake = st.sync_versions_and_pick_wake(dirty_slots);
                (res, wake, None)
            }
        });
        if let Some(cb) = wake {
            cb();
        }
        if let Some(cb) = outbound {
            cb(OutboundWakeKind::SyncDelta);
        }
        res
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
