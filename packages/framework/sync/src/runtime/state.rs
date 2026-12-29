//! Interior-mutable runtime state, backend enum, target-adaptive lock, and signal version types.

use core::any::TypeId;
use std::collections::BTreeMap;

use nativeview_crdt::History;

use super::unit;
use crate::clock::SyncClock;
use crate::handles::SharedAny;
use crate::presence::state::{LocalPresenceState, PresenceSnapshotCaches};
use crate::{
    CrdtRecord, OpId, PeerId, PeerRole, People, Person, PresenceTable, RoomId, RoomStatus, Shared,
    StateKey, SyncClient, SyncDoc, SyncRejectReason, SyncSlotId,
};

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

/// Snapshot of non-slot room signal versions returned by [`super::RoomHandle::drain_dirty_ui`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirtyUiSnapshot {
    /// Monotonic version counter bumped when [`RoomStatus`], the role, or what was set aside
    /// changes.
    pub status_version: u32,
    /// Monotonic version counter bumped on peer join, leave, or metadata edits, and when
    /// something about the people of the room changes.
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
        f(&mut self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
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
    pub(crate) open_unit: Option<unit::OpenUnit>,
    /// For whom this handle works, if the server knows.
    pub(crate) person: Option<Person>,
    pub(crate) role: PeerRole,
    pub(crate) people: People,
    /// Why the room last refused a write, by key, until the next write.
    pub(crate) key_rejections: BTreeMap<StateKey, SyncRejectReason>,
}

impl InProcessRoom {
    /// The room lists a peer once it has written; its own user knows who it is before that.
    pub(crate) fn claim_own_peer(&mut self) {
        if let Some(person) = &self.person {
            let peer = self.doc.local_peer();
            self.people.bind(peer, person, 0, 0, |_| true);
        }
    }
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
    pub(crate) fn people(&self) -> &People {
        match self {
            Self::Client(c) => c.people(),
            Self::InProcess(ip) => &ip.people,
        }
    }

    /// Everything that counts as a change of status.
    fn standing(&self) -> (RoomStatus, PeerRole, usize, usize) {
        let (set_aside, orphaned) = match self {
            Self::Client(c) => (c.set_aside().len(), c.orphaned_texts().len()),
            Self::InProcess(_) => (0, 0),
        };
        (self.status(), self.role(), set_aside, orphaned)
    }

    fn role(&self) -> PeerRole {
        match self {
            Self::Client(c) => c.role(),
            Self::InProcess(ip) => ip.role,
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
    /// Status, role, set-aside count, and orphaned-text count.
    pub(crate) last_status: (RoomStatus, PeerRole, usize, usize),
    pub(crate) last_people: u64,
    pub(crate) last_peer_id: PeerId,
    pub(crate) status_version: u32,
    pub(crate) presence_meta_version: u32,
    pub(crate) presence_cursor_version: u32,
    pub(crate) presence_local_cursor_version: u32,
    pub(crate) local_cursor_watched: bool,
    pub(crate) local_presence: LocalPresenceState,
    pub(crate) presence_caches: PresenceSnapshotCaches,
    pub(crate) list_caches: Vec<Option<(u32, TypeId, SharedAny)>>,
    pub(crate) text_history: History,
    pub(crate) dirty_id_scratch: Vec<SyncSlotId>,
    pub(crate) next_cb_token: u64,
    pub(crate) ui_wake: Option<(u64, UiWakeCb)>,
    pub(crate) outbound_wake: Option<(u64, OutboundWakeCb)>,
}

impl RuntimeState {
    pub(super) fn new(backend: SyncRoomBackend, clock: Shared<dyn SyncClock>) -> Self {
        let initial_status = backend.standing();
        let last_people = backend.people().revision();
        let initial_peer = backend.peer_id();
        Self {
            backend,
            clock,
            last_status: initial_status,
            last_people,
            last_peer_id: initial_peer,
            status_version: 1,
            presence_meta_version: 1,
            presence_cursor_version: 1,
            presence_local_cursor_version: 1,
            local_cursor_watched: false,
            local_presence: LocalPresenceState::default(),
            presence_caches: PresenceSnapshotCaches::default(),
            list_caches: Vec::new(),
            text_history: History::new(),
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
        let cur_status = self.backend.standing();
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
        let people = self.backend.people().revision();
        let people_changed = core::mem::replace(&mut self.last_people, people) != people;
        let meta_changed =
            remote_meta || self.local_presence.take_meta_dirty() || peer_rebound || people_changed;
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
