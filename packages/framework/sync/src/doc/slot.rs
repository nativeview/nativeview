//! One slot of a [`super::SyncDoc`]: hot metadata in a cache line, and the value next to it.

use core::mem::{align_of, offset_of, size_of};
use std::collections::BTreeMap;

use nativeview_codec::NvCodec;
use nativeview_crdt::{
    CrdtValue, GCounter, HlcTimestamp, LwwRegister, OpId, OrSet, PeerId, PnCounter, RgaList,
};

use super::text::TextSlot;
use crate::handles::{SharedAny, StateKey};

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

impl SyncSlotPayload {
    pub(crate) fn empty(kind: SyncSlotKind, wire_entity_id: u64) -> Self {
        let data = match kind {
            SyncSlotKind::Lww => SyncSlotData::Lww {
                register: LwwRegister::new(CrdtValue::Unit, HlcTimestamp::ZERO),
                cached: None,
            },
            SyncSlotKind::RgaList => SyncSlotData::RgaList {
                list: RgaList::new(),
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
            SyncSlotKind::Text => SyncSlotData::Text(Box::default()),
        };
        Self {
            wire_entity_id,
            data,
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
