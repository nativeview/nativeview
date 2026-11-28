//! Data-oriented `SyncDoc` hot/cold CRDT slab (`SyncSlotMeta` 64-byte cache-line aligned +
//! cold `SyncSlotPayload`), `IdentityBuildHasher` index, and O(changed) dirty-slot queue.

mod delta;
mod ops;

use core::mem::{align_of, offset_of, size_of};
use std::collections::{BTreeMap, BTreeSet, HashMap};

use nve_codec::{canonical_f32_bits, canonical_f64_bits, NveCodec};
use nve_interop::crdt::{
    CrdtValue, GCounter, HlcClock, HlcTimestamp, LwwRegister, OpId, OrSet, PeerId, PnCounter,
    RgaList, VersionVector,
};

use crate::error::SyncError;
use crate::handles::{
    downcast_shared, IdentityBuildHasher, MaybeSend, MaybeSync, Shared, SharedAny, StateKey,
    SyncSlotId,
};
use crate::value::SyncValue;

/// Slot flag bit 0: slot is currently queued in `SyncDoc::dirty_slots`.
pub const SLOT_FLAG_IN_DIRTY_QUEUE: u8 = 1 << 0;
/// Slot flag bit 1: slot holds at least one committed value/op.
pub const SLOT_FLAG_HAS_VALUE: u8 = 1 << 1;
/// Slot flag bit 2: slot has unacknowledged local writes in flight.
pub const SLOT_FLAG_PENDING_ACK: u8 = 1 << 2;
/// Slot flag bit 3: slot uses a non-zero `(namespace, field_id)` wire address.
pub const SLOT_FLAG_SCOPED_KEY: u8 = 1 << 3;

/// CRDT family stored in a [`SyncDoc`] slot.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NveCodec)]
pub enum SyncSlotKind {
    Lww = 1,
    RgaList = 2,
    OrSet = 3,
    PnCounter = 4,
    GCounter = 5,
}

/// Hot per-slot metadata packed into exactly one 64-byte cache line with zero heap pointers.
#[repr(C, align(64))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncSlotMeta {
    pub state_key: StateKey,
    pub hlc_ms: u64,
    pub hlc_peer: PeerId,
    pub op_seq: u64,
    pub op_peer: PeerId,
    pub data_version: u32,
    pub slot_gen: u32,
    pub subscriber_count: u32,
    pub room_epoch: u32,
    pub hlc_logical: u16,
    pub namespace: u16,
    pub field_id: u16,
    pub kind: SyncSlotKind,
    pub flags: u8,
}

impl SyncSlotMeta {
    #[inline]
    pub const fn new(
        state_key: StateKey,
        kind: SyncSlotKind,
        namespace: u16,
        field_id: u16,
        room_epoch: u32,
    ) -> Self {
        let scoped = if namespace != 0 || field_id != 0 {
            SLOT_FLAG_SCOPED_KEY
        } else {
            0
        };
        Self {
            state_key,
            hlc_ms: 0,
            hlc_peer: PeerId::SEED,
            op_seq: 0,
            op_peer: PeerId::SEED,
            data_version: 0,
            slot_gen: 1,
            subscriber_count: 0,
            room_epoch,
            hlc_logical: 0,
            namespace,
            field_id,
            kind,
            flags: scoped,
        }
    }

    #[inline]
    pub const fn hlc_timestamp(&self) -> HlcTimestamp {
        HlcTimestamp::new(self.hlc_ms, self.hlc_logical, self.hlc_peer.as_u64())
    }

    #[inline]
    pub const fn op_id(&self) -> OpId {
        OpId::new(self.op_peer, self.op_seq)
    }

    #[inline]
    pub const fn is_dirty(&self) -> bool {
        (self.flags & SLOT_FLAG_IN_DIRTY_QUEUE) != 0
    }
}

/// Cold CRDT storage for one [`SyncDoc`] slot.
pub enum SyncSlotData {
    Lww {
        register: LwwRegister<CrdtValue>,
        cached: Option<SharedAny>,
    },
    RgaList {
        list: RgaList<CrdtValue>,
        cached: Option<SharedAny>,
    },
    OrSet {
        u64_set: OrSet<u64>,
        str_set: OrSet<String>,
    },
    PnCounter {
        counter: PnCounter,
        peer_ops: BTreeMap<PeerId, OpId>,
    },
    GCounter {
        counter: GCounter,
        peer_ops: BTreeMap<PeerId, OpId>,
    },
}

/// Cold slot payload paired 1-to-1 with [`SyncSlotMeta`].
pub struct SyncSlotPayload {
    /// Wire `entity_id` / `list_id` emitted into `CrdtRecord` (equals `state_key.raw()` when unscoped).
    pub wire_entity_id: u64,
    pub data: SyncSlotData,
}

/// Convergent data-oriented CRDT document shared by offline-first peers and authoritative rooms.
pub struct SyncDoc {
    pub(crate) local_peer: PeerId,
    pub(crate) hlc: HlcClock,
    pub(crate) next_seq: u64,
    pub(crate) version_vector: VersionVector,
    pub(crate) out_of_order_seqs: BTreeMap<PeerId, BTreeSet<u64>>,
    pub(crate) room_epoch: u32,
    pub(crate) meta: Vec<SyncSlotMeta>,
    pub(crate) payloads: Vec<SyncSlotPayload>,
    pub(crate) key_index: HashMap<StateKey, SyncSlotId, IdentityBuildHasher>,
    pub(crate) dirty_slots: Vec<SyncSlotId>,
    pub(crate) dirty_bitset: Vec<u64>,
}

impl SyncDoc {
    /// Creates a new empty `SyncDoc` owned by `local_peer`.
    pub fn new(local_peer: PeerId) -> Self {
        Self {
            local_peer,
            hlc: HlcClock::new(local_peer),
            next_seq: 1,
            version_vector: VersionVector::new(),
            out_of_order_seqs: BTreeMap::new(),
            room_epoch: 0,
            meta: Vec::new(),
            payloads: Vec::new(),
            key_index: HashMap::with_hasher(IdentityBuildHasher),
            dirty_slots: Vec::new(),
            dirty_bitset: Vec::new(),
        }
    }

    #[inline]
    pub const fn local_peer(&self) -> PeerId {
        self.local_peer
    }

    #[inline]
    pub const fn hlc(&self) -> &HlcClock {
        &self.hlc
    }

    #[inline]
    pub fn hlc_mut(&mut self) -> &mut HlcClock {
        &mut self.hlc
    }

    #[inline]
    pub const fn version_vector(&self) -> &VersionVector {
        &self.version_vector
    }

    #[inline]
    pub const fn room_epoch(&self) -> u32 {
        self.room_epoch
    }

    #[inline]
    pub fn set_room_epoch(&mut self, epoch: u32) {
        self.room_epoch = epoch;
    }

    #[inline]
    pub fn slot_count(&self) -> usize {
        self.meta.len()
    }

    /// Allocates the next strictly monotonic local [`OpId`] and advances `version_vector`.
    #[inline]
    pub fn next_op_id(&mut self) -> OpId {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        let op = OpId::new(self.local_peer, seq);
        self.observe_op(op);
        op
    }

    /// Observes `op` while keeping `version_vector` a strict contiguous causal prefix
    /// (`1..=vv[peer]`) so dropped/reordered ops never skip a sequence gap.
    /// Zero heap allocations on the normal in-order path (`op.seq <= cur + 1`).
    #[inline]
    pub(crate) fn observe_op(&mut self, op: OpId) {
        if op.seq == 0 {
            return;
        }
        let cur = self.version_vector.get(op.peer);
        if op.seq <= cur {
            return;
        }
        if op.seq == cur.saturating_add(1) {
            let mut frontier = op.seq;
            if let Some(pending) = self.out_of_order_seqs.get_mut(&op.peer) {
                while pending.remove(&frontier.saturating_add(1)) {
                    frontier = frontier.saturating_add(1);
                }
                if pending.is_empty() {
                    self.out_of_order_seqs.remove(&op.peer);
                }
            }
            self.version_vector.set_max(op.peer, frontier);
        } else {
            self.out_of_order_seqs
                .entry(op.peer)
                .or_default()
                .insert(op.seq);
        }
    }

    /// Advances `peer`'s causal frontier to at least `seq` after applying a complete causal
    /// catch-up delta for `peer`, draining any out-of-order entries now covered.
    pub(crate) fn advance_causal_peer(&mut self, peer: PeerId, seq: u64) {
        let cur = self.version_vector.get(peer);
        if seq <= cur {
            return;
        }
        let mut frontier = seq;
        if let Some(pending) = self.out_of_order_seqs.get_mut(&peer) {
            while let Some(&first) = pending.first() {
                if first <= frontier {
                    let _ = pending.pop_first();
                } else if first == frontier.saturating_add(1) {
                    let _ = pending.pop_first();
                    frontier = first;
                } else {
                    break;
                }
            }
            if pending.is_empty() {
                self.out_of_order_seqs.remove(&peer);
            }
        }
        self.version_vector.set_max(peer, frontier);
    }

    /// Advances the causal frontier across every peer in `remote_vv` (used after applying a
    /// complete `SYNC_FLAG_FULL_SNAPSHOT` causal catch-up delta).
    pub(crate) fn merge_causal_frontier(&mut self, remote_vv: &VersionVector) {
        for (peer, seq) in remote_vv.iter() {
            self.advance_causal_peer(peer, seq);
        }
    }

    #[inline]
    pub fn slot_for_key(&self, key: StateKey) -> Option<SyncSlotId> {
        self.key_index.get(&key).copied()
    }

    #[inline]
    pub fn meta(&self, slot: SyncSlotId) -> Option<&SyncSlotMeta> {
        self.meta.get(slot.index())
    }

    #[inline]
    pub fn meta_slice(&self) -> &[SyncSlotMeta] {
        &self.meta
    }

    /// Increments `subscriber_count` for `slot` (used by reactive bridges).
    #[inline]
    pub fn retain_slot(&mut self, slot: SyncSlotId) -> bool {
        if let Some(m) = self.meta.get_mut(slot.index()) {
            m.subscriber_count = m.subscriber_count.saturating_add(1);
            true
        } else {
            false
        }
    }

    /// Decrements `subscriber_count` for `slot`.
    #[inline]
    pub fn release_slot(&mut self, slot: SyncSlotId) -> bool {
        if let Some(m) = self.meta.get_mut(slot.index()) {
            m.subscriber_count = m.subscriber_count.saturating_sub(1);
            true
        } else {
            false
        }
    }

    /// Zero-allocation read of an LWW slot's raw [`CrdtValue`] by [`StateKey`].
    #[inline]
    pub fn read_lww_scalar(&self, key: StateKey) -> Option<&CrdtValue> {
        let slot = self.slot_for_key(key)?;
        self.read_lww_scalar_slot(slot)
    }

    /// Zero-allocation read of an LWW slot's raw [`CrdtValue`] by dense [`SyncSlotId`].
    #[inline]
    pub fn read_lww_scalar_slot(&self, slot: SyncSlotId) -> Option<&CrdtValue> {
        let meta = self.meta.get(slot.index())?;
        if (meta.flags & SLOT_FLAG_HAS_VALUE) == 0 {
            return None;
        }
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::Lww { register, .. } => Some(register.value()),
            _ => None,
        }
    }

    #[inline]
    pub fn read_lww_bool(&self, key: StateKey) -> Option<bool> {
        match self.read_lww_scalar(key)? {
            CrdtValue::Bool(v) => Some(*v),
            _ => None,
        }
    }

    #[inline]
    pub fn read_lww_u32(&self, key: StateKey) -> Option<u32> {
        match self.read_lww_scalar(key)? {
            CrdtValue::U32(v) => Some(*v),
            _ => None,
        }
    }

    #[inline]
    pub fn read_lww_u64(&self, key: StateKey) -> Option<u64> {
        match self.read_lww_scalar(key)? {
            CrdtValue::U64(v) => Some(*v),
            _ => None,
        }
    }

    #[inline]
    pub fn read_lww_i64(&self, key: StateKey) -> Option<i64> {
        match self.read_lww_scalar(key)? {
            CrdtValue::I64(v) => Some(*v),
            _ => None,
        }
    }

    #[inline]
    pub fn read_lww_f32(&self, key: StateKey) -> Option<f32> {
        self.read_lww_u32(key)
            .map(|bits| f32::from_bits(canonical_f32_bits(f32::from_bits(bits))))
    }

    #[inline]
    pub fn read_lww_f64(&self, key: StateKey) -> Option<f64> {
        self.read_lww_u64(key)
            .map(|bits| f64::from_bits(canonical_f64_bits(f64::from_bits(bits))))
    }

    #[inline]
    pub fn read_lww_str(&self, key: StateKey) -> Option<&str> {
        match self.read_lww_scalar(key)? {
            CrdtValue::Utf8(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Reads and caches a typed `Shared<T>` value for an LWW slot (zero decode / zero clone on
    /// repeated reads until the next mutation invalidates `cached`).
    pub fn read_lww_typed<T>(&mut self, key: StateKey) -> Result<Option<Shared<T>>, SyncError>
    where
        T: SyncValue + MaybeSend + MaybeSync + 'static,
    {
        let Some(slot) = self.slot_for_key(key) else {
            return Ok(None);
        };
        if (self.meta[slot.index()].flags & SLOT_FLAG_HAS_VALUE) == 0 {
            return Ok(None);
        }
        let SyncSlotData::Lww { register, cached } = &mut self.payloads[slot.index()].data else {
            return Err(SyncError::SlotKindMismatch {
                key,
                expected: SyncSlotKind::Lww,
                actual: self.meta[slot.index()].kind,
            });
        };
        if let Some(any) = cached.as_ref()
            && let Some(hit) = downcast_shared::<T>(any)
        {
            return Ok(Some(hit));
        }
        let decoded = T::from_crdt_value(register.value())?;
        let shared = Shared::new(decoded);
        let cloned = Shared::clone(&shared);
        let any: SharedAny = cloned;
        *cached = Some(any);
        Ok(Some(shared))
    }

    /// Zero-allocation read of an RGA list's eagerly linearized visible [`OpId`] slice.
    #[inline]
    pub fn read_rga_visible_ids(&self, key: StateKey) -> Option<&[OpId]> {
        self.read_rga(key).map(RgaList::visible_ids)
    }

    #[inline]
    pub fn read_rga(&self, key: StateKey) -> Option<&RgaList<CrdtValue>> {
        let slot = self.slot_for_key(key)?;
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::RgaList { list, .. } => Some(list),
            _ => None,
        }
    }

    #[inline]
    pub fn read_pn_counter(&self, key: StateKey) -> Option<i64> {
        let slot = self.slot_for_key(key)?;
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::PnCounter { counter, .. } => Some(counter.value()),
            _ => None,
        }
    }

    #[inline]
    pub fn read_g_counter(&self, key: StateKey) -> Option<u64> {
        let slot = self.slot_for_key(key)?;
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::GCounter { counter, .. } => Some(counter.value()),
            _ => None,
        }
    }

    #[inline]
    pub fn read_orset_u64(&self, namespace: u16) -> Option<&OrSet<u64>> {
        let slot = self.slot_for_key(StateKey::orset(namespace))?;
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::OrSet { u64_set, .. } => Some(u64_set),
            _ => None,
        }
    }

    #[inline]
    pub fn read_orset_string(&self, namespace: u16) -> Option<&OrSet<String>> {
        let slot = self.slot_for_key(StateKey::orset(namespace))?;
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::OrSet { str_set, .. } => Some(str_set),
            _ => None,
        }
    }

    /// Drains all dirty [`SyncSlotId`]s into caller-owned `out` with **0 heap allocations**
    /// (when `out` already has sufficient capacity) and clears `SLOT_FLAG_IN_DIRTY_QUEUE`.
    pub fn drain_dirty_slots(&mut self, out: &mut Vec<SyncSlotId>) {
        out.clear();
        for slot in self.dirty_slots.drain(..) {
            let idx = slot.index();
            if let Some(m) = self.meta.get_mut(idx) {
                m.flags &= !SLOT_FLAG_IN_DIRTY_QUEUE;
            }
            let word = idx >> 6;
            if let Some(w) = self.dirty_bitset.get_mut(word) {
                *w &= !(1u64 << (idx & 63));
            }
            out.push(slot);
        }
    }

    pub(crate) fn ensure_slot(
        &mut self,
        key: StateKey,
        kind: SyncSlotKind,
        namespace: u16,
        wire_entity_id: u64,
        field_id: u16,
    ) -> Result<SyncSlotId, SyncError> {
        if let Some(&slot) = self.key_index.get(&key) {
            let actual = self.meta[slot.index()].kind;
            if actual != kind {
                return Err(SyncError::SlotKindMismatch {
                    key,
                    expected: kind,
                    actual,
                });
            }
            return Ok(slot);
        }
        let idx = self.meta.len();
        let slot = SyncSlotId::new(idx as u32);
        self.meta.push(SyncSlotMeta::new(
            key,
            kind,
            namespace,
            field_id,
            self.room_epoch,
        ));
        let data = match kind {
            SyncSlotKind::Lww => SyncSlotData::Lww {
                register: LwwRegister::new(CrdtValue::Unit, HlcTimestamp::ZERO),
                cached: None,
            },
            SyncSlotKind::RgaList => SyncSlotData::RgaList {
                list: RgaList::new(),
                cached: None,
            },
            SyncSlotKind::OrSet => SyncSlotData::OrSet {
                u64_set: OrSet::new(),
                str_set: OrSet::new(),
            },
            SyncSlotKind::PnCounter => SyncSlotData::PnCounter {
                counter: PnCounter::new(),
                peer_ops: BTreeMap::new(),
            },
            SyncSlotKind::GCounter => SyncSlotData::GCounter {
                counter: GCounter::new(),
                peer_ops: BTreeMap::new(),
            },
        };
        self.payloads.push(SyncSlotPayload {
            wire_entity_id,
            data,
        });
        let needed_words = (idx + 64) >> 6;
        if self.dirty_bitset.len() < needed_words {
            self.dirty_bitset.resize(needed_words, 0);
        }
        self.key_index.insert(key, slot);
        Ok(slot)
    }

    #[inline]
    pub(crate) fn mark_slot_dirty(&mut self, slot: SyncSlotId) {
        let idx = slot.index();
        let meta = &mut self.meta[idx];
        meta.data_version = meta.data_version.wrapping_add(1);
        meta.room_epoch = self.room_epoch;
        if (meta.flags & SLOT_FLAG_IN_DIRTY_QUEUE) == 0 {
            meta.flags |= SLOT_FLAG_IN_DIRTY_QUEUE;
            let word = idx >> 6;
            if let Some(w) = self.dirty_bitset.get_mut(word) {
                *w |= 1u64 << (idx & 63);
            }
            self.dirty_slots.push(slot);
        }
    }
}

const _: () = {
    assert!(size_of::<SyncSlotMeta>() == 64);
    assert!(align_of::<SyncSlotMeta>() == 64);
    assert!(offset_of!(SyncSlotMeta, state_key) == 0);
    assert!(offset_of!(SyncSlotMeta, hlc_ms) == 8);
    assert!(offset_of!(SyncSlotMeta, hlc_peer) == 16);
    assert!(offset_of!(SyncSlotMeta, op_seq) == 24);
    assert!(offset_of!(SyncSlotMeta, op_peer) == 32);
    assert!(offset_of!(SyncSlotMeta, data_version) == 40);
    assert!(offset_of!(SyncSlotMeta, slot_gen) == 44);
    assert!(offset_of!(SyncSlotMeta, subscriber_count) == 48);
    assert!(offset_of!(SyncSlotMeta, room_epoch) == 52);
    assert!(offset_of!(SyncSlotMeta, hlc_logical) == 56);
    assert!(offset_of!(SyncSlotMeta, namespace) == 58);
    assert!(offset_of!(SyncSlotMeta, field_id) == 60);
    assert!(offset_of!(SyncSlotMeta, kind) == 62);
    assert!(offset_of!(SyncSlotMeta, flags) == 63);
};
