//! Data-oriented `SyncDoc` hot/cold CRDT slab (`SyncSlotMeta` 64-byte cache-line aligned +
//! cold `SyncSlotPayload`), CSPRNG-seeded index, bounded slot & gap caps, and O(changed)
//! dirty-slot queue.

mod delta;
mod ops;
mod snapshot;

use core::mem::{align_of, offset_of, size_of};
use std::collections::{BTreeMap, BTreeSet, HashMap};

use nve_codec::{canonical_f32_bits, canonical_f64_bits, NveCodec};
use nve_interop::crdt::{
    CrdtValue, GCounter, HlcClock, HlcTimestamp, LwwRegister, OpId, OrSet, PeerId, PnCounter,
    RgaList, VersionVector,
};

pub(crate) use delta::{record_op_id, record_state_key};
pub(crate) use snapshot::SlotSnapshot;

use crate::error::SyncError;
use crate::handles::{
    downcast_shared, MaybeSend, MaybeSync, SeededKeyBuildHasher, Shared, SharedAny, StateKey,
    SyncSlotId,
};
use crate::value::SyncValue;

/// Default maximum CRDT slots allocated per [`SyncDoc`] (`65,536`).
pub const DEFAULT_MAX_SYNC_SLOTS: usize = 65_536;

/// Hard upper bound on CRDT slots per [`SyncDoc`] (`1,048,576`, strictly within `u32::MAX`).
pub const HARD_MAX_SYNC_SLOTS: usize = 1_048_576;

/// Default maximum buffered out-of-order sequence gaps tracked per peer.
pub const DEFAULT_MAX_OUT_OF_ORDER_GAPS_PER_PEER: usize = 1_024;

/// Hard bound on distinct peers tracked in `out_of_order_seqs`.
pub(crate) const MAX_TRACKED_OUT_OF_ORDER_PEERS: usize = 4_096;

/// Slot flag bit 0: slot is currently queued in `SyncDoc::dirty_slots`.
pub const SLOT_FLAG_IN_DIRTY_QUEUE: u8 = 1 << 0;
/// Slot flag bit 1: slot holds at least one committed value/op.
pub const SLOT_FLAG_HAS_VALUE: u8 = 1 << 1;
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

impl Clone for SyncSlotData {
    fn clone(&self) -> Self {
        match self {
            Self::Lww { register, .. } => Self::Lww {
                register: register.clone(),
                cached: None,
            },
            Self::RgaList { list } => Self::RgaList { list: list.clone() },
            Self::OrSet { u64_set, str_set } => Self::OrSet {
                u64_set: u64_set.clone(),
                str_set: str_set.clone(),
            },
            Self::PnCounter { counter, peer_ops } => Self::PnCounter {
                counter: counter.clone(),
                peer_ops: peer_ops.clone(),
            },
            Self::GCounter { counter, peer_ops } => Self::GCounter {
                counter: counter.clone(),
                peer_ops: peer_ops.clone(),
            },
        }
    }
}

/// Cold slot payload paired 1-to-1 with [`SyncSlotMeta`].
#[derive(Clone)]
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
    pub(crate) max_slots: usize,
    pub(crate) max_out_of_order_gaps_per_peer: usize,
    pub(crate) room_epoch: u32,
    pub(crate) meta: Vec<SyncSlotMeta>,
    pub(crate) payloads: Vec<SyncSlotPayload>,
    pub(crate) key_index: HashMap<StateKey, SyncSlotId, SeededKeyBuildHasher>,
    pub(crate) dirty_slots: Vec<SyncSlotId>,
    pub(crate) dirty_bitset: Vec<u64>,
}

impl SyncDoc {
    /// Creates a new empty `SyncDoc` owned by `local_peer` with default resource bounds.
    pub fn new(local_peer: PeerId) -> Self {
        Self::with_limits(
            local_peer,
            DEFAULT_MAX_SYNC_SLOTS,
            DEFAULT_MAX_OUT_OF_ORDER_GAPS_PER_PEER,
        )
    }

    /// Creates a new empty `SyncDoc` with explicit `max_slots` (`1..=HARD_MAX_SYNC_SLOTS`) and
    /// `max_out_of_order_gaps_per_peer` caps.
    pub fn with_limits(
        local_peer: PeerId,
        max_slots: usize,
        max_out_of_order_gaps_per_peer: usize,
    ) -> Self {
        Self {
            local_peer,
            hlc: HlcClock::new(local_peer),
            next_seq: 1,
            version_vector: VersionVector::new(),
            out_of_order_seqs: BTreeMap::new(),
            max_slots: max_slots.clamp(1, HARD_MAX_SYNC_SLOTS),
            max_out_of_order_gaps_per_peer: max_out_of_order_gaps_per_peer.max(1),
            room_epoch: 0,
            meta: Vec::new(),
            payloads: Vec::new(),
            key_index: HashMap::with_hasher(SeededKeyBuildHasher::new_random()),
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
        if (self.meta.get(slot.index())?.flags & SLOT_FLAG_HAS_VALUE) == 0 {
            return None;
        }
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::PnCounter { counter, .. } => Some(counter.value()),
            _ => None,
        }
    }

    #[inline]
    pub fn read_g_counter(&self, key: StateKey) -> Option<u64> {
        let slot = self.slot_for_key(key)?;
        if (self.meta.get(slot.index())?.flags & SLOT_FLAG_HAS_VALUE) == 0 {
            return None;
        }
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

    /// Checks slot kind compatibility and `max_slots` capacity without mutating `self`.
    #[inline]
    pub(crate) fn validate_slot_access(
        &self,
        key: StateKey,
        kind: SyncSlotKind,
    ) -> Result<(), SyncError> {
        if let Some(&slot) = self.key_index.get(&key) {
            let actual = self.meta[slot.index()].kind;
            if actual != kind {
                return Err(SyncError::SlotKindMismatch {
                    key,
                    expected: kind,
                    actual,
                });
            }
            return Ok(());
        }
        if self.meta.len() >= self.max_slots || u32::try_from(self.meta.len()).is_err() {
            return Err(SyncError::SlotLimitExceeded {
                max_slots: self.max_slots,
            });
        }
        Ok(())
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
        if idx >= self.max_slots {
            return Err(SyncError::SlotLimitExceeded {
                max_slots: self.max_slots,
            });
        }
        let slot_raw = u32::try_from(idx).map_err(|_| SyncError::SlotLimitExceeded {
            max_slots: self.max_slots,
        })?;
        let slot = SyncSlotId::new(slot_raw);
        self.meta.push(SyncSlotMeta::new(
            key,
            kind,
            namespace,
            field_id,
            self.room_epoch,
        ));
        self.payloads
            .push(SyncSlotPayload::empty(kind, wire_entity_id));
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
