//! Local presence state, wire-compatible `SyncValue` presence metadata codec, and split
//! metadata/cursor typed snapshot caches (so 30 Hz cursor moves never invalidate peer-metadata
//! caches or allocate on the pointer hot path).

use core::any::TypeId;

use nativeview_codec::canonical_f32_bits;

use crate::handles::SharedAny;
use crate::{
    MAX_PRESENCE_PAYLOAD_BYTES, MaybeSend, MaybeSync, PeerId, People, Person, PresenceTable,
    Shared, SyncError, SyncValue, decode_presence_meta,
};

/// Lightweight POD remote cursor entry returned by `presence.cursors()` (zero CBOR decoding).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PeerCursor {
    /// Remote peer advertising this cursor.
    pub peer_id: PeerId,
    /// Horizontal cursor coordinate.
    pub x: f32,
    /// Vertical cursor coordinate.
    pub y: f32,
}

/// Peer identity and custom metadata snapshot returned by `presence.peers_meta()` (updates only
/// on join/leave/metadata changes — never on 30 Hz cursor moves).
#[derive(Debug, Clone, PartialEq)]
pub struct PeerMeta<P> {
    /// Peer identifier.
    pub peer_id: PeerId,
    /// `true` when this entry represents the local peer.
    pub is_self: bool,
    /// Who this is, as the server knows it. `None` when it does not, or has not told yet.
    pub person: Option<Person>,
    /// What the peer says about itself, decoded: anyone can claim anything here. `None` if absent
    /// or incompatible with `P`.
    pub meta: Option<P>,
}

/// Full peer presence snapshot (identity + optional cursor + optional metadata) returned by
/// `presence.others()` and `presence.all()`.
#[derive(Debug, Clone, PartialEq)]
pub struct PeerPresence<P> {
    /// Peer identifier.
    pub peer_id: PeerId,
    /// `true` when this entry represents the local peer.
    pub is_self: bool,
    /// Who this is, as the server knows it. `None` when it does not, or has not told yet.
    pub person: Option<Person>,
    /// Current `(x, y)` cursor coordinates, if advertised.
    pub cursor: Option<(f32, f32)>,
    /// What the peer says about itself, if anything: anyone can claim anything here.
    pub meta: Option<P>,
}

/// A person who is in the room right now, with all their devices and tabs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentPerson {
    /// Who this is, as the server knows it. `None` when it does not.
    pub person: Option<Person>,
    /// `true` when this is the user of this room handle.
    pub is_self: bool,
    /// Their peers. Each has its own cursor and its own metadata.
    pub peers: Vec<PeerId>,
}

/// Inline stack-backed local peer presence state (`0` heap allocations on cursor updates).
pub(crate) struct LocalPresenceState {
    pub(crate) holders: u32,
    pub(crate) registered: bool,
    pub(crate) has_cursor: bool,
    pub(crate) cursor_x_bits: u32,
    pub(crate) cursor_y_bits: u32,
    pub(crate) meta_buf: [u8; MAX_PRESENCE_PAYLOAD_BYTES],
    pub(crate) meta_len: u16,
    pub(crate) meta_dirty: bool,
    pub(crate) cursor_dirty: bool,
}

impl Default for LocalPresenceState {
    fn default() -> Self {
        Self {
            holders: 0,
            registered: false,
            has_cursor: false,
            cursor_x_bits: 0,
            cursor_y_bits: 0,
            meta_buf: [0u8; MAX_PRESENCE_PAYLOAD_BYTES],
            meta_len: 0,
            meta_dirty: false,
            cursor_dirty: false,
        }
    }
}

impl LocalPresenceState {
    #[inline]
    pub(crate) fn cursor(&self) -> Option<(f32, f32)> {
        self.has_cursor.then(|| {
            (
                f32::from_bits(self.cursor_x_bits),
                f32::from_bits(self.cursor_y_bits),
            )
        })
    }

    #[inline]
    pub(crate) fn meta_slice(&self) -> &[u8] {
        &self.meta_buf[..usize::from(self.meta_len)]
    }

    /// Updates local cursor coordinates in place with 0 heap allocations. Returns `true` if changed.
    #[inline]
    pub(crate) fn set_cursor(&mut self, x: f32, y: f32) -> bool {
        let xb = canonical_f32_bits(x);
        let yb = canonical_f32_bits(y);
        if self.has_cursor && self.cursor_x_bits == xb && self.cursor_y_bits == yb {
            return false;
        }
        self.has_cursor = true;
        self.cursor_x_bits = xb;
        self.cursor_y_bits = yb;
        self.cursor_dirty = true;
        true
    }

    /// Clears local cursor coordinates in place with 0 heap allocations. Returns `true` if changed.
    #[inline]
    pub(crate) fn clear_cursor(&mut self) -> bool {
        if !self.has_cursor {
            return false;
        }
        self.has_cursor = false;
        self.cursor_x_bits = 0;
        self.cursor_y_bits = 0;
        self.cursor_dirty = true;
        true
    }

    /// Writes bounded local metadata bytes in place (0 heap allocs). Returns `true` if changed.
    pub(crate) fn set_meta_bytes(&mut self, bytes: &[u8]) -> Result<bool, SyncError> {
        if bytes.len() > MAX_PRESENCE_PAYLOAD_BYTES {
            return Err(SyncError::PayloadTooLarge {
                kind: "presence_meta",
                len: bytes.len(),
                max: MAX_PRESENCE_PAYLOAD_BYTES,
            });
        }
        let cur = self.meta_slice();
        if cur == bytes {
            return Ok(false);
        }
        self.meta_buf[..bytes.len()].copy_from_slice(bytes);
        self.meta_len = bytes.len() as u16;
        self.meta_dirty = true;
        Ok(true)
    }

    #[inline]
    pub(crate) fn take_meta_dirty(&mut self) -> bool {
        core::mem::replace(&mut self.meta_dirty, false)
    }

    #[inline]
    pub(crate) fn take_cursor_dirty(&mut self) -> bool {
        core::mem::replace(&mut self.cursor_dirty, false)
    }
}

/// Cached typed presence slices invalidated independently by `meta_version` vs `cursor_version`.
#[derive(Default)]
pub(crate) struct PresenceSnapshotCaches {
    peers_meta: Option<(u32, TypeId, SharedAny)>,
    others: Option<(u32, TypeId, SharedAny)>,
    all: Option<((u32, u32), TypeId, SharedAny)>,
    cursors: Option<(u32, Shared<[PeerCursor]>)>,
}

impl PresenceSnapshotCaches {
    #[inline]
    pub(crate) fn invalidate_meta(&mut self) {
        self.peers_meta = None;
    }

    #[inline]
    pub(crate) fn invalidate_cursor(&mut self) {
        self.others = None;
        self.all = None;
        self.cursors = None;
    }

    #[inline]
    pub(crate) fn invalidate_all(&mut self) {
        self.all = None;
    }

    pub(crate) fn get_or_build_peers_meta<P>(
        &mut self,
        meta_ver: u32,
        local_peer: PeerId,
        local: &LocalPresenceState,
        table: &PresenceTable,
        people: &People,
    ) -> Shared<[PeerMeta<P>]>
    where
        P: SyncValue + MaybeSend + MaybeSync + 'static,
    {
        let ty = TypeId::of::<P>();
        if let Some((v, tid, any)) = self.peers_meta.as_ref()
            && *v == meta_ver
            && *tid == ty
            && let Some(hit) = any.downcast::<Shared<[PeerMeta<P>]>>()
        {
            return Shared::clone(&*hit);
        }

        let who = |peer| people.of_peer(peer).filter(|p| !p.is_anonymous()).cloned();
        let mut list = Vec::with_capacity(table.active_count() + usize::from(local.registered));
        if local.registered {
            list.push(PeerMeta {
                peer_id: local_peer,
                is_self: true,
                person: who(local_peer),
                meta: decode_presence_meta::<P>(local.meta_slice()),
            });
        }
        for (slot, meta_bytes) in table.iter_active() {
            if slot.peer_id == local_peer && local.registered {
                continue;
            }
            list.push(PeerMeta {
                peer_id: slot.peer_id,
                is_self: slot.peer_id == local_peer,
                person: who(slot.peer_id),
                meta: decode_presence_meta::<P>(meta_bytes),
            });
        }
        list.sort_unstable_by_key(|p| (!p.is_self, p.peer_id));
        let built: Shared<[PeerMeta<P>]> = Shared::from(list);
        let wrapped = SharedAny::from_shared(Shared::new(Shared::clone(&built)));
        self.peers_meta = Some((meta_ver, ty, wrapped));
        built
    }

    pub(crate) fn get_or_build_others<P>(
        &mut self,
        meta_ver: u32,
        cursor_ver: u32,
        local_peer: PeerId,
        local: &LocalPresenceState,
        table: &PresenceTable,
        people: &People,
    ) -> Shared<[PeerPresence<P>]>
    where
        P: SyncValue + Clone + MaybeSend + MaybeSync + 'static,
    {
        let ty = TypeId::of::<P>();
        if let Some((v, tid, any)) = self.others.as_ref()
            && *v == cursor_ver
            && *tid == ty
            && let Some(hit) = any.downcast::<Shared<[PeerPresence<P>]>>()
        {
            return Shared::clone(&*hit);
        }

        // Join against cached `peers_meta` so 30 Hz cursor moves perform ZERO CBOR decodes
        // while `meta_ver` is unchanged (`peers_meta` is already sorted by `(!is_self, peer_id)`).
        let peers_meta =
            self.get_or_build_peers_meta::<P>(meta_ver, local_peer, local, table, people);
        let mut list = Vec::with_capacity(peers_meta.len());
        for pm in peers_meta.iter() {
            if pm.is_self {
                continue;
            }
            let cursor = table.get(pm.peer_id).and_then(|(slot, _)| slot.cursor());
            list.push(PeerPresence {
                peer_id: pm.peer_id,
                is_self: false,
                person: pm.person.clone(),
                cursor,
                meta: pm.meta.clone(),
            });
        }
        let built: Shared<[PeerPresence<P>]> = Shared::from(list);
        let wrapped = SharedAny::from_shared(Shared::new(Shared::clone(&built)));
        self.others = Some((cursor_ver, ty, wrapped));
        built
    }

    /// `key` holds the versions of the remote cursors and of the local one.
    pub(crate) fn get_or_build_all<P>(
        &mut self,
        meta_ver: u32,
        key: (u32, u32),
        local_peer: PeerId,
        local: &LocalPresenceState,
        table: &PresenceTable,
        people: &People,
    ) -> Shared<[PeerPresence<P>]>
    where
        P: SyncValue + Clone + MaybeSend + MaybeSync + 'static,
    {
        let ty = TypeId::of::<P>();
        if let Some((v, tid, any)) = self.all.as_ref()
            && *v == key
            && *tid == ty
            && let Some(hit) = any.downcast::<Shared<[PeerPresence<P>]>>()
        {
            return Shared::clone(&*hit);
        }

        let peers_meta =
            self.get_or_build_peers_meta::<P>(meta_ver, local_peer, local, table, people);
        let mut list = Vec::with_capacity(peers_meta.len());
        for pm in peers_meta.iter() {
            let cursor = if pm.is_self && local.registered {
                local.cursor()
            } else {
                table.get(pm.peer_id).and_then(|(slot, _)| slot.cursor())
            };
            list.push(PeerPresence {
                peer_id: pm.peer_id,
                is_self: pm.is_self,
                person: pm.person.clone(),
                cursor,
                meta: pm.meta.clone(),
            });
        }
        let built: Shared<[PeerPresence<P>]> = Shared::from(list);
        let wrapped = SharedAny::from_shared(Shared::new(Shared::clone(&built)));
        self.all = Some((key, ty, wrapped));
        built
    }

    pub(crate) fn get_or_build_cursors(
        &mut self,
        cursor_ver: u32,
        local_peer: PeerId,
        table: &PresenceTable,
    ) -> Shared<[PeerCursor]> {
        if let Some((v, cached)) = self.cursors.as_ref()
            && *v == cursor_ver
        {
            return Shared::clone(cached);
        }
        let mut list = Vec::with_capacity(table.active_count());
        for (slot, _) in table.iter_active() {
            if slot.peer_id == local_peer {
                continue;
            }
            if let Some((x, y)) = slot.cursor() {
                list.push(PeerCursor {
                    peer_id: slot.peer_id,
                    x,
                    y,
                });
            }
        }
        list.sort_unstable_by_key(|c| c.peer_id);
        let built: Shared<[PeerCursor]> = Shared::from(list);
        self.cursors = Some((cursor_ver, Shared::clone(&built)));
        built
    }
}
