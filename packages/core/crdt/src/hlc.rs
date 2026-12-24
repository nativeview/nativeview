//! Hybrid Logical Clock (HLC), peer/operation identifiers, and version vectors.
//!
//! All types are zero-dependency, deterministic, and use fixed little-endian binary encodings.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;

use nativeview_codec::{NvCodec, NvDecode};

/// Fixed little-endian encoded byte length of [`OpId`] (`peer: u64` + `seq: u64`).
pub const OP_ID_ENCODED_LEN: usize = 16;

/// Fixed little-endian encoded byte length of [`HlcTimestamp`]
/// (`physical_ms: u64` + `logical: u16` + `peer_id: u64`).
pub const HLC_ENCODED_LEN: usize = 18;

/// Unique replica/peer identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, NvCodec)]
pub struct PeerId(pub u64);

impl PeerId {
    /// Reserved deterministic peer ID used for shared initial snapshot seeds.
    pub const SEED: Self = Self(0);

    /// Wraps a raw 64-bit peer identifier.
    #[inline]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    /// Returns the raw 64-bit peer identifier.
    #[inline]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl PartialEq<u64> for PeerId {
    #[inline]
    fn eq(&self, other: &u64) -> bool {
        self.0 == *other
    }
}

impl fmt::Display for PeerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "peer:{}", self.0)
    }
}

/// Globally unique operation identifier `(peer, seq)` with a strict total order
/// `(seq, peer)` suitable for Lamport/RGA tie-breaking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, NvCodec)]
pub struct OpId {
    /// Peer that originated this operation.
    pub peer: PeerId,
    /// Per-peer monotonically increasing sequence number.
    pub seq: u64,
}

impl OpId {
    /// Sentinel zero operation ID `(peer = 0, seq = 0)`.
    pub const ZERO: Self = Self {
        peer: PeerId(0),
        seq: 0,
    };

    /// Constructs an [`OpId`] from `peer` and sequence number `seq`.
    #[inline]
    pub const fn new(peer: PeerId, seq: u64) -> Self {
        Self { peer, seq }
    }
}

impl Ord for OpId {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        (self.seq, self.peer).cmp(&(other.seq, other.peer))
    }
}

impl PartialOrd for OpId {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for OpId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.seq, self.peer.0)
    }
}

/// Physical wall-clock component of a Hybrid Logical Clock timestamp (milliseconds since epoch).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, NvCodec)]
pub struct HlcPhysicalMs(pub u64);

impl PartialEq<u64> for HlcPhysicalMs {
    #[inline]
    fn eq(&self, other: &u64) -> bool {
        self.0 == *other
    }
}

/// Hybrid Logical Clock timestamp with strict total order `(physical_ms, logical, peer_id)`
/// and 18-byte fixed little-endian binary encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, NvCodec)]
pub struct HlcTimestamp {
    /// Physical wall-clock milliseconds since epoch.
    pub physical_ms: HlcPhysicalMs,
    /// Logical sub-millisecond counter for events within the same millisecond.
    pub logical: u16,
    /// Deterministic tie-breaking peer identifier.
    pub peer_id: PeerId,
}

impl HlcTimestamp {
    /// Zero sentinel timestamp `(0, 0, 0)`.
    pub const ZERO: Self = Self {
        physical_ms: HlcPhysicalMs(0),
        logical: 0,
        peer_id: PeerId(0),
    };

    /// Constructs an [`HlcTimestamp`] from raw `(physical_ms, logical, peer_id)` parts.
    #[inline]
    pub const fn new(physical_ms: u64, logical: u16, peer_id: u64) -> Self {
        Self {
            physical_ms: HlcPhysicalMs(physical_ms),
            logical,
            peer_id: PeerId(peer_id),
        }
    }

    /// Decodes an 18-byte little-endian [`HlcTimestamp`], returning `None` if malformed.
    #[inline]
    pub fn decode_slice(bytes: &[u8]) -> Option<Self> {
        <Self as NvDecode>::decode_exact(bytes).ok()
    }
}

/// Per-peer Hybrid Logical Clock generator enforcing strict monotonicity even under
/// backward wall-clock jumps, rapid same-millisecond ticks, and skewed remote clocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HlcClock {
    peer_id: PeerId,
    last_physical_ms: HlcPhysicalMs,
    last_logical: u16,
}

impl HlcClock {
    /// Creates a new [`HlcClock`] for `peer_id` starting at epoch `0`.
    #[inline]
    pub const fn new(peer_id: PeerId) -> Self {
        Self {
            peer_id,
            last_physical_ms: HlcPhysicalMs(0),
            last_logical: 0,
        }
    }

    /// Creates a new [`HlcClock`] for `peer_id` seeded at `physical_ms`.
    #[inline]
    pub const fn with_initial(peer_id: PeerId, physical_ms: u64) -> Self {
        Self {
            peer_id,
            last_physical_ms: HlcPhysicalMs(physical_ms),
            last_logical: 0,
        }
    }

    /// Returns the [`PeerId`] owned by this clock.
    #[inline]
    pub const fn peer_id(&self) -> PeerId {
        self.peer_id
    }

    /// Returns the most recently generated [`HlcTimestamp`].
    #[inline]
    pub const fn last_timestamp(&self) -> HlcTimestamp {
        HlcTimestamp {
            physical_ms: self.last_physical_ms,
            logical: self.last_logical,
            peer_id: self.peer_id,
        }
    }

    /// Generates a new strictly monotonic timestamp for a local event at wall clock `now_ms`.
    pub fn tick(&mut self, now_ms: u64) -> HlcTimestamp {
        if now_ms > self.last_physical_ms.0 {
            self.last_physical_ms.0 = now_ms;
            self.last_logical = 0;
        } else {
            self.bump_logical_from(self.last_physical_ms.0, self.last_logical);
        }
        self.last_timestamp()
    }

    /// Updates the local clock upon observing `remote` at wall clock `now_ms`, returning a
    /// timestamp strictly greater than both the previous local timestamp and `remote`.
    pub fn receive(&mut self, now_ms: u64, remote: HlcTimestamp) -> HlcTimestamp {
        let max_phys = now_ms.max(self.last_physical_ms.0).max(remote.physical_ms.0);
        if max_phys == self.last_physical_ms.0 && max_phys == remote.physical_ms.0 {
            let max_log = self.last_logical.max(remote.logical);
            self.bump_logical_from(max_phys, max_log);
        } else if max_phys == self.last_physical_ms.0 {
            self.bump_logical_from(self.last_physical_ms.0, self.last_logical);
        } else if max_phys == remote.physical_ms.0 {
            self.bump_logical_from(remote.physical_ms.0, remote.logical);
        } else {
            self.last_physical_ms.0 = max_phys;
            self.last_logical = 0;
        }
        self.last_timestamp()
    }

    #[inline]
    fn bump_logical_from(&mut self, base_phys: u64, base_logical: u16) {
        if base_logical == u16::MAX {
            self.last_physical_ms.0 = base_phys.saturating_add(1);
            self.last_logical = 0;
        } else {
            self.last_physical_ms.0 = base_phys;
            self.last_logical = base_logical + 1;
        }
    }
}

/// Causal frontier mapping each [`PeerId`] to its highest observed sequence number.
///
/// Backed by a `BTreeMap` for canonical deterministic iteration and wire encoding.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VersionVector {
    entries: BTreeMap<PeerId, u64>,
}

impl VersionVector {
    /// Creates an empty [`VersionVector`].
    #[inline]
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }

    /// Returns the number of peers tracked in this version vector.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no peer sequence numbers are recorded.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the highest observed sequence number for `peer` (`0` if unseen).
    #[inline]
    pub fn get(&self, peer: PeerId) -> u64 {
        self.entries.get(&peer).copied().unwrap_or(0)
    }

    /// Advances `peer`'s frontier to at least `seq`. Returns `true` if the frontier grew.
    #[inline]
    pub fn set_max(&mut self, peer: PeerId, seq: u64) -> bool {
        if seq == 0 {
            return false;
        }
        let slot = self.entries.entry(peer).or_insert(0);
        if seq > *slot {
            *slot = seq;
            true
        } else {
            false
        }
    }

    /// Records `op` as observed in this version vector.
    #[inline]
    pub fn observe(&mut self, op: OpId) -> bool {
        self.set_max(op.peer, op.seq)
    }

    /// Returns `true` iff `op.seq > 0` and `op` has already been observed.
    #[inline]
    pub fn contains(&self, op: OpId) -> bool {
        op.seq > 0 && self.get(op.peer) >= op.seq
    }

    /// Pointwise maximum merge (commutative, associative, idempotent).
    pub fn merge(&mut self, other: &Self) -> bool {
        let mut changed = false;
        for (&peer, &seq) in &other.entries {
            if self.set_max(peer, seq) {
                changed = true;
            }
        }
        changed
    }

    /// Returns `true` iff `self[p] >= other[p]` for every peer `p`.
    pub fn dominates(&self, other: &Self) -> bool {
        other
            .entries
            .iter()
            .all(|(&peer, &seq)| self.get(peer) >= seq)
    }

    /// Counts the operations of `peer` only up to `seq`, to get the later ones again.
    pub fn lower(&mut self, peer: PeerId, seq: u64) {
        if seq == 0 {
            self.forget(peer);
        } else if let Some(entry) = self.entries.get_mut(&peer) {
            *entry = (*entry).min(seq);
        }
    }

    /// Drops what is known about `peer`.
    #[inline]
    pub fn forget(&mut self, peer: PeerId) {
        self.entries.remove(&peer);
    }

    /// Iterates over all `(peer, max_seq)` entries in canonical ascending [`PeerId`] order.
    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = (PeerId, u64)> + '_ {
        self.entries.iter().map(|(&p, &s)| (p, s))
    }
}
