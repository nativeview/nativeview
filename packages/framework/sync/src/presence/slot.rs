//! 48-byte POD [`PresenceSlotMeta`], RFC 1982 serial comparison, and ingest outcome types.

use core::mem::{align_of, offset_of, size_of};

use nativeview_codec::{canonical_f32_bits, CANONICAL_F32_NAN_BITS};
use nativeview_crdt::PeerId;

use crate::handles::SessionId;
use crate::wire::{PresenceEntryHeader, PRESENCE_FLAG_HAS_CURSOR};

/// RFC 1982 32-bit wrapping serial comparison: returns `true` iff `incoming` is strictly newer
/// than `current` (`0 < incoming.wrapping_sub(current) < 2^31`).
#[inline]
pub const fn seq_is_newer(incoming: u32, current: u32) -> bool {
    let diff = incoming.wrapping_sub(current);
    diff != 0 && diff < (1u32 << 31)
}

/// 48-byte `#[repr(C)]` POD metadata slot stored densely in [`super::PresenceTable`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PresenceSlotMeta {
    /// Identifier of the peer occupying this slot.
    pub peer_id: PeerId,
    /// Optional bound transport [`SessionId`] for O(1) disconnect eviction.
    pub session_id: Option<SessionId>,
    /// Latest accepted RFC 1982 presence sequence number.
    pub seq: u32,
    /// Wall-clock timestamp (ms) when this peer was last updated.
    pub last_seen_ms: u64,
    /// `XXH64` hash of the stored custom metadata bytes.
    pub custom_hash: u64,
    /// Latest cursor X coordinate (canonical quiet NaN when absent).
    pub cursor_x: f32,
    /// Latest cursor Y coordinate (canonical quiet NaN when absent).
    pub cursor_y: f32,
    /// Bitmask of `PRESENCE_FLAG_*` flags.
    pub flags: u16,
    /// Byte length of the peer's custom metadata slice in the flat arena.
    pub custom_len: u16,
    /// Non-zero when this slot is currently occupied by an active peer.
    pub active: u8,
    /// Non-zero when metadata changed since the last presence tick flush.
    pub meta_dirty: u8,
    /// Non-zero when cursor coordinates changed since the last presence tick flush.
    pub cursor_dirty: u8,
    /// Explicit struct alignment padding byte (always `0`).
    pub _pad: u8,
}

impl PresenceSlotMeta {
    /// Returns a zeroed inactive presence slot with canonical quiet-NaN cursor bits.
    #[inline]
    pub const fn empty() -> Self {
        Self {
            peer_id: PeerId::SEED,
            session_id: None,
            seq: 0,
            last_seen_ms: 0,
            custom_hash: 0,
            cursor_x: f32::from_bits(CANONICAL_F32_NAN_BITS),
            cursor_y: f32::from_bits(CANONICAL_F32_NAN_BITS),
            flags: 0,
            custom_len: 0,
            active: 0,
            meta_dirty: 0,
            cursor_dirty: 0,
            _pad: 0,
        }
    }

    /// Returns `true` when this slot holds an active peer.
    #[inline]
    pub const fn is_active(&self) -> bool {
        self.active != 0
    }

    /// Returns `(cursor_x, cursor_y)` when [`PRESENCE_FLAG_HAS_CURSOR`] is set.
    #[inline]
    pub const fn cursor(&self) -> Option<(f32, f32)> {
        if (self.flags & PRESENCE_FLAG_HAS_CURSOR) != 0 {
            Some((self.cursor_x, self.cursor_y))
        } else {
            None
        }
    }

    /// Converts this slot's metadata into a wire [`PresenceEntryHeader`].
    #[inline]
    pub const fn to_entry_header(&self) -> PresenceEntryHeader {
        let (x_bits, y_bits) = if (self.flags & PRESENCE_FLAG_HAS_CURSOR) != 0 {
            (
                canonical_f32_bits(self.cursor_x),
                canonical_f32_bits(self.cursor_y),
            )
        } else {
            (CANONICAL_F32_NAN_BITS, CANONICAL_F32_NAN_BITS)
        };
        PresenceEntryHeader {
            peer_id: self.peer_id,
            seq: self.seq,
            cursor_x_bits: x_bits,
            cursor_y_bits: y_bits,
            flags: self.flags,
            meta_len: self.custom_len,
        }
    }
}

/// Outcome returned by [`super::PresenceTable::ingest_update`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresenceIngestOutcome {
    /// New peer acquired a slot in the table.
    Joined,
    /// Existing peer updated in place (0 heap allocations).
    Updated {
        /// `true` if the peer's custom metadata bytes changed.
        meta_changed: bool,
        /// `true` if the peer's cursor visibility or coordinates changed.
        cursor_changed: bool,
    },
    /// Peer advertised `PRESENCE_FLAG_LEAVING` and was evicted immediately.
    PeerLeft,
    /// Out-of-order or duplicate datagram rejected by RFC 1982 `seq` filter.
    StaleIgnored,
}

const _: () = {
    assert!(size_of::<PresenceSlotMeta>() == 48);
    assert!(align_of::<PresenceSlotMeta>() == 8);
    assert!(offset_of!(PresenceSlotMeta, peer_id) == 0);
    assert!(offset_of!(PresenceSlotMeta, session_id) == 8);
    assert!(offset_of!(PresenceSlotMeta, seq) == 12);
    assert!(offset_of!(PresenceSlotMeta, last_seen_ms) == 16);
    assert!(offset_of!(PresenceSlotMeta, custom_hash) == 24);
    assert!(offset_of!(PresenceSlotMeta, cursor_x) == 32);
    assert!(offset_of!(PresenceSlotMeta, cursor_y) == 36);
    assert!(offset_of!(PresenceSlotMeta, flags) == 40);
    assert!(offset_of!(PresenceSlotMeta, custom_len) == 42);
    assert!(offset_of!(PresenceSlotMeta, active) == 44);
    assert!(offset_of!(PresenceSlotMeta, meta_dirty) == 45);
    assert!(offset_of!(PresenceSlotMeta, cursor_dirty) == 46);
    assert!(offset_of!(PresenceSlotMeta, _pad) == 47);
};
