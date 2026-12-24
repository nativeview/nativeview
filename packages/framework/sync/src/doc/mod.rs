//! Data-oriented `SyncDoc` hot/cold CRDT slab (`SyncSlotMeta` 64-byte cache-line aligned +
//! cold `SyncSlotPayload`), CSPRNG-seeded index, bounded slot & gap caps, and O(changed)
//! dirty-slot queue.

mod delta;
mod ops;
mod gaps;
mod snapshot;
mod text;

use core::mem::{align_of, offset_of, size_of};
use std::collections::{BTreeMap, HashMap};

use nativeview_codec::{canonical_f32_bits, canonical_f64_bits, NvCodec};
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{
    CrdtValue, GCounter, HlcClock, HlcTimestamp, LwwRegister, OpId, OrSet, PeerId, PnCounter,
    RgaList, SeqRanges, VersionVector,
};

pub use text::{
    SyncedTextChange, TextCommand, TextRevision, TextSlot, TextUpdate, MAX_TEXT_CHANGES,
};
pub(crate) use delta::record_state_key;
pub(crate) use snapshot::SlotSnapshot;
pub(crate) use ops::record_timestamp;
pub(crate) use text::{text_part, text_record};

use crate::error::SyncError;
use crate::handles::{
    MaybeSend, MaybeSync, SeededKeyBuildHasher, Shared, SharedAny, StateKey, SyncSlotId,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvCodec)]
pub enum SyncSlotKind {
    /// Last-Write-Wins register (`LwwRegister<CrdtValue>`).
    Lww = 1,
    /// Replicated Growable Array ordered list (`RgaList<CrdtValue>`).
    RgaList = 2,
    /// Observed-Remove Set (`OrSet<u64>` / `OrSet<String>`).
    OrSet = 3,
    /// Signed Positive-Negative counter (`PnCounter`).
    PnCounter = 4,
    /// Grow-only unsigned counter (`GCounter`).
    GCounter = 5,
    /// Collaborative text ([`nativeview_crdt::TextSeq`]).
    Text = 6,
}

/// Hot per-slot metadata packed into exactly one 64-byte cache line with zero heap pointers.
#[repr(C, align(64))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncSlotMeta {
    /// Canonical 64-bit state key identifying this slot.
    pub state_key: StateKey,
    /// HLC physical wall-clock timestamp (ms) of the latest winning write.
    pub hlc_ms: u64,
    /// HLC peer tie-breaker of the latest winning write.
    pub hlc_peer: PeerId,
    /// Sequence component of the latest applied [`OpId`].
    pub op_seq: u64,
    /// Peer component of the latest applied [`OpId`].
    pub op_peer: PeerId,
    /// Monotonic local revision counter incremented on every visible mutation.
    pub data_version: u32,
    /// Slot generation counter (`>= 1`).
    pub slot_gen: u32,
    /// Number of active UI hook subscribers retaining this slot.
    pub subscriber_count: u32,
    /// Room epoch in which this slot was last mutated.
    pub room_epoch: u32,
    /// HLC logical sub-millisecond counter of the latest winning write.
    pub hlc_logical: u16,
    /// Optional wire namespace for scoped CRDT addressing (`0` when unscoped).
    pub namespace: u16,
    /// Optional wire field ID for scoped CRDT addressing (`0` when unscoped).
    pub field_id: u16,
    /// CRDT family stored in the paired [`SyncSlotPayload`].
    pub kind: SyncSlotKind,
    /// Bitmask of `SLOT_FLAG_*` flags.
    pub flags: u8,
}

impl SyncSlotMeta {
    /// Creates an empty 64-byte [`SyncSlotMeta`] entry for `(state_key, kind)`.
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

    /// Reconstructs the [`HlcTimestamp`] packed into this slot's hot metadata.
    #[inline]
    pub const fn hlc_timestamp(&self) -> HlcTimestamp {
        HlcTimestamp::new(self.hlc_ms, self.hlc_logical, self.hlc_peer.as_u64())
    }

    /// Reconstructs the latest [`OpId`] packed into this slot's hot metadata.
    #[inline]
    pub const fn op_id(&self) -> OpId {
        OpId::new(self.op_peer, self.op_seq)
    }

    /// Returns `true` when this slot is currently queued in `SyncDoc::dirty_slots`.
    #[inline]
    pub const fn is_dirty(&self) -> bool {
        (self.flags & SLOT_FLAG_IN_DIRTY_QUEUE) != 0
    }
}

/// Cold CRDT storage for one [`SyncDoc`] slot.
pub enum SyncSlotData {
    /// Last-Write-Wins register with an optional type-erased decoded value cache.
    Lww {
        /// Underlying wire-portable LWW register.
        register: LwwRegister<CrdtValue>,
        /// Lazily populated decoded `Shared<T>` cache invalidated on write.
        cached: Option<SharedAny>,
    },
    /// Replicated Growable Array ordered list.
    RgaList {
        /// Underlying RGA list of [`CrdtValue`] items.
        list: RgaList<CrdtValue>,
    },
    /// Observed-Remove Sets keyed by `u64` and `String` elements.
    OrSet {
        /// Observed-Remove Set of `u64` elements.
        u64_set: OrSet<u64>,
        /// Observed-Remove Set of UTF-8 `String` elements.
        str_set: OrSet<String>,
    },
    /// Signed Positive-Negative counter with per-peer causal op tracking.
    PnCounter {
        /// Underlying PN-Counter state.
        counter: PnCounter,
        /// Latest [`OpId`] recorded per peer for delta export.
        peer_ops: BTreeMap<PeerId, OpId>,
    },
    /// Grow-only unsigned counter with per-peer causal op tracking.
    GCounter {
        /// Underlying G-Counter state.
        counter: GCounter,
        /// Latest [`OpId`] recorded per peer for delta export.
        peer_ops: BTreeMap<PeerId, OpId>,
    },
    /// Collaborative text with its recent changes.
    Text(Box<TextSlot>),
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
            Self::Text(text) => Self::Text(text.clone()),
        }
    }
}

/// Cold slot payload paired 1-to-1 with [`SyncSlotMeta`].
#[derive(Clone)]
pub struct SyncSlotPayload {
    /// Wire `entity_id` / `list_id` emitted into `CrdtRecord` (equals `state_key.raw()` when unscoped).
    pub wire_entity_id: u64,
    /// Underlying CRDT data container for this slot.
    pub data: SyncSlotData,
}

/// Convergent data-oriented CRDT document shared by offline-first peers and authoritative rooms.
pub struct SyncDoc {
    pub(crate) local_peer: PeerId,
    pub(crate) hlc: HlcClock,
    pub(crate) next_seq: u64,
    pub(crate) version_vector: VersionVector,
    pub(crate) out_of_order_seqs: BTreeMap<PeerId, SeqRanges>,
    pub(crate) max_slots: usize,
    pub(crate) max_out_of_order_gaps_per_peer: usize,
    pub(crate) room_epoch: u32,
    pub(crate) meta: Vec<SyncSlotMeta>,
    pub(crate) payloads: Vec<SyncSlotPayload>,
    pub(crate) key_index: HashMap<StateKey, SyncSlotId, SeededKeyBuildHasher>,
    pub(crate) dirty_slots: Vec<SyncSlotId>,
    pub(crate) dirty_bitset: Vec<u64>,
    /// Characters the latest records made visible again, see `take_returned_text`.
    pub(crate) returned_text: Vec<(StateKey, IdSpan)>,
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
            returned_text: Vec::new(),
        }
    }

    /// Returns the local [`PeerId`] that owns this document.
    #[inline]
    pub const fn local_peer(&self) -> PeerId { self.local_peer }

    /// Returns a shared reference to the document's hybrid logical clock.
    #[inline]
    pub const fn hlc(&self) -> &HlcClock { &self.hlc }

    /// Returns a mutable reference to the document's hybrid logical clock.
    #[inline]
    pub fn hlc_mut(&mut self) -> &mut HlcClock { &mut self.hlc }

    /// Returns the causal [`VersionVector`] summarizing all observed peer sequences.
    #[inline]
    pub const fn version_vector(&self) -> &VersionVector { &self.version_vector }

    /// Returns the active room epoch stamped onto mutated slots.
    #[inline]
    pub const fn room_epoch(&self) -> u32 { self.room_epoch }

    /// Updates the room epoch stamped onto subsequently mutated slots.
    #[inline]
    pub fn set_room_epoch(&mut self, epoch: u32) { self.room_epoch = epoch; }

    /// Returns the number of allocated CRDT slots in this document.
    #[inline]
    pub fn slot_count(&self) -> usize { self.meta.len() }

    /// Allocates the next strictly monotonic local [`OpId`] and advances `version_vector`.
    #[inline]
    pub fn next_op_id(&mut self) -> OpId {
        let op = OpId::new(self.local_peer, self.next_seq);
        self.next_seq = self.next_seq.saturating_add(1);
        self.observe_ops(IdSpan::new(op, 1));
        op
    }

    /// Sequence number of the latest local operation (`0` before the first one).
    #[inline]
    pub(crate) fn last_local_seq(&self) -> u64 {
        self.next_seq - 1
    }

    /// Makes sure that no new local operation takes an id up to `seq`. A peer that lost its local
    /// state and comes back learns this way which ids it used before.
    #[inline]
    pub(crate) fn reserve_local_seq(&mut self, seq: u64) {
        self.next_seq = self.next_seq.max(seq.saturating_add(1));
    }

    /// Looks up the dense [`SyncSlotId`] assigned to `key`, if allocated.
    #[inline]
    pub fn slot_for_key(&self, key: StateKey) -> Option<SyncSlotId> {
        self.key_index.get(&key).copied()
    }

    /// Returns the hot 64-byte [`SyncSlotMeta`] for `slot`, if in bounds.
    #[inline]
    pub fn meta(&self, slot: SyncSlotId) -> Option<&SyncSlotMeta> {
        self.meta.get(slot.index())
    }

    /// Returns the contiguous slice of all hot [`SyncSlotMeta`] records.
    #[inline]
    pub fn meta_slice(&self) -> &[SyncSlotMeta] { &self.meta }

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

    /// Reads a `bool` LWW register value without allocating.
    #[inline]
    pub fn read_lww_bool(&self, key: StateKey) -> Option<bool> {
        match self.read_lww_scalar(key)? {
            CrdtValue::Bool(v) => Some(*v),
            _ => None,
        }
    }

    /// Reads a `u32` LWW register value without allocating.
    #[inline]
    pub fn read_lww_u32(&self, key: StateKey) -> Option<u32> {
        match self.read_lww_scalar(key)? {
            CrdtValue::U32(v) => Some(*v),
            _ => None,
        }
    }

    /// Reads a `u64` LWW register value without allocating.
    #[inline]
    pub fn read_lww_u64(&self, key: StateKey) -> Option<u64> {
        match self.read_lww_scalar(key)? {
            CrdtValue::U64(v) => Some(*v),
            _ => None,
        }
    }

    /// Reads an `i64` LWW register value without allocating.
    #[inline]
    pub fn read_lww_i64(&self, key: StateKey) -> Option<i64> {
        match self.read_lww_scalar(key)? {
            CrdtValue::I64(v) => Some(*v),
            _ => None,
        }
    }

    /// Reads a canonical `f32` LWW register value without allocating.
    #[inline]
    pub fn read_lww_f32(&self, key: StateKey) -> Option<f32> {
        self.read_lww_u32(key)
            .map(|bits| f32::from_bits(canonical_f32_bits(f32::from_bits(bits))))
    }

    /// Reads a canonical `f64` LWW register value without allocating.
    #[inline]
    pub fn read_lww_f64(&self, key: StateKey) -> Option<f64> {
        self.read_lww_u64(key)
            .map(|bits| f64::from_bits(canonical_f64_bits(f64::from_bits(bits))))
    }

    /// Reads a UTF-8 string slice from an LWW register without allocating.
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
        self.read_lww_typed_slot(slot)
    }

    /// Zero-allocation read of an RGA list's eagerly linearized visible [`OpId`] slice.
    #[inline]
    pub fn read_rga_visible_ids(&self, key: StateKey) -> Option<&[OpId]> {
        self.read_rga(key).map(RgaList::visible_ids)
    }

    /// Returns a shared reference to the underlying [`RgaList`] for `key`, if present.
    #[inline]
    pub fn read_rga(&self, key: StateKey) -> Option<&RgaList<CrdtValue>> {
        self.read_rga_slot(self.slot_for_key(key)?)
    }

    /// Reads the signed value of a [`PnCounter`] slot by [`StateKey`].
    #[inline]
    pub fn read_pn_counter(&self, key: StateKey) -> Option<i64> {
        self.read_pn_counter_slot(self.slot_for_key(key)?)
    }

    /// Reads the unsigned value of a [`GCounter`] slot by [`StateKey`].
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

    /// Returns a shared reference to the `OrSet<u64>` stored under `namespace`.
    #[inline]
    pub fn read_orset_u64(&self, namespace: u16) -> Option<&OrSet<u64>> {
        let slot = self.slot_for_key(StateKey::orset(namespace))?;
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::OrSet { u64_set, .. } => Some(u64_set),
            _ => None,
        }
    }

    /// Returns a shared reference to the `OrSet<String>` stored under `namespace`.
    #[inline]
    pub fn read_orset_string(&self, namespace: u16) -> Option<&OrSet<String>> {
        let slot = self.slot_for_key(StateKey::orset(namespace))?;
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::OrSet { str_set, .. } => Some(str_set),
            _ => None,
        }
    }

    /// Returns `true` iff at least one slot has pending changes awaiting [`Self::drain_dirty_slots`].
    #[inline]
    pub fn has_dirty_slots(&self) -> bool {
        !self.dirty_slots.is_empty()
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
