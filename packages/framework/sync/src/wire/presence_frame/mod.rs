//! Zero-allocation `PresenceFrame` binary codec (`NvWireChannel::Presence`, `NvWireKind::Presence`).
//!
//! Hard-capped at [`MAX_PRESENCE_FRAME_BYTES`] (`1,180` bytes) so `16 B NvWireHeader + <= 1,180 B`
//! fits inside a single QUIC RFC 9221 MTU datagram with zero IP fragmentation.
//!
//! Layout (little-endian, natural alignment, zero padding):
//! - [`PresenceFrameHeader`] (16 bytes): `version(u8=1)`, `op(u8)`, `entry_count(u16)`,
//!   `epoch_ms(u32)`, `room_id(u64)`.
//! - Repeated `entry_count` times (`1..=64`):
//!   - [`PresenceEntryHeader`] (24 bytes): `peer_id(u64)`, `seq(u32)`, `cursor_x_bits(u32)`,
//!     `cursor_y_bits(u32)`, `flags(u16)`, `meta_len(u16)`.
//!   - `meta_bytes: [u8; meta_len]` (`0..=256`).

mod codec;

use core::mem::{align_of, offset_of, size_of};

use nativeview_codec::{
    ByteReader, ByteSink, CANONICAL_F32_NAN_BITS, NvCodec, NvDecode, canonical_f32_bits,
};
use nativeview_crdt::PeerId;

pub use codec::{
    PresenceEntriesIter, PresenceFrame, PresenceFrameView, encode_presence_frame_into,
    encode_single_presence_into,
};

use crate::error::SyncError;
use crate::handles::RoomId;

/// Current `PresenceFrame` wire format version.
pub const PRESENCE_FRAME_VERSION: u8 = 1;

/// Fixed byte size of [`PresenceFrameHeader`].
pub const PRESENCE_HEADER_LEN: usize = 16;

/// Fixed byte size of [`PresenceEntryHeader`].
pub const PRESENCE_ENTRY_HEADER_LEN: usize = 24;

/// Hard maximum custom metadata payload per peer (`256` bytes).
pub const MAX_PRESENCE_PAYLOAD_BYTES: usize = 256;

/// Hard maximum `PresenceFrame` payload bytes (`1,180 B`, fitting 1 QUIC MTU datagram with header).
pub const MAX_PRESENCE_FRAME_BYTES: usize = 1_180;

/// Hard maximum presence entries per single `PresenceFrame`.
pub const MAX_PRESENCE_ENTRIES: usize = 64;

/// Exact stack buffer capacity needed to encode any single-peer update (`16 + 24 + 256 = 296 B`).
pub const PRESENCE_SINGLE_UPDATE_BUF_LEN: usize =
    PRESENCE_HEADER_LEN + PRESENCE_ENTRY_HEADER_LEN + MAX_PRESENCE_PAYLOAD_BYTES;

/// Presence entry flag bit 0: entry carries valid `(cursor_x, cursor_y)` coordinates.
pub const PRESENCE_FLAG_HAS_CURSOR: u16 = 1 << 0;

/// Presence entry flag bit 1: entry carries custom metadata bytes (`meta_len > 0` allowed).
pub const PRESENCE_FLAG_HAS_META: u16 = 1 << 1;

/// Presence entry flag bit 2: peer is leaving the room cleanly.
pub const PRESENCE_FLAG_LEAVING: u16 = 1 << 2;

/// Bitmask of all defined presence entry flags.
pub const PRESENCE_FLAGS_KNOWN_MASK: u16 =
    PRESENCE_FLAG_HAS_CURSOR | PRESENCE_FLAG_HAS_META | PRESENCE_FLAG_LEAVING;

/// Presence message operation discriminator.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvCodec)]
pub enum PresenceOp {
    /// Ephemeral peer update (RFC 9221 datagram friendly).
    Update = 1,
    /// Initial reliable batch snapshot sent to newly joined peers.
    BatchSnapshot = 2,
    /// Reliable peer-departure notification preventing ghost cursors on packet loss.
    PeerLeft = 3,
}

/// Fixed 16-byte little-endian header of a `PresenceFrame`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresenceFrameHeader {
    /// Protocol version byte (`PRESENCE_FRAME_VERSION`).
    pub version: u8,
    /// Presence operation discriminator (`Update`, `BatchSnapshot`, or `PeerLeft`).
    pub op: PresenceOp,
    /// Number of entries following this header (`1..=MAX_PRESENCE_ENTRIES`).
    pub entry_count: u16,
    /// Truncated 32-bit epoch millisecond timestamp of emission.
    pub epoch_ms: u32,
    /// Target [`RoomId`].
    pub room_id: RoomId,
}

impl PresenceFrameHeader {
    /// Creates a v1 [`PresenceFrameHeader`] for `entry_count` entries.
    #[inline]
    pub const fn new(op: PresenceOp, entry_count: u16, room_id: RoomId, epoch_ms: u32) -> Self {
        Self {
            version: PRESENCE_FRAME_VERSION,
            op,
            entry_count,
            epoch_ms,
            room_id,
        }
    }

    #[inline]
    pub(crate) fn write_to<S: ByteSink>(&self, w: &mut S) -> Result<(), SyncError> {
        w.put_u8(self.version)?;
        w.put_u8(self.op as u8)?;
        w.put_u16(self.entry_count)?;
        w.put_u32(self.epoch_ms)?;
        w.put_u64(self.room_id.raw())?;
        Ok(())
    }

    #[inline]
    pub(crate) fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, SyncError> {
        let version = r.read_u8()?;
        if version != PRESENCE_FRAME_VERSION {
            return Err(SyncError::UnsupportedVersion(version));
        }
        let raw_op = r.read_u8()?;
        let op = PresenceOp::from_repr(raw_op).ok_or(SyncError::InvalidOp(raw_op))?;
        let entry_count = r.read_u16()?;
        let count = usize::from(entry_count);
        if count == 0 || count > MAX_PRESENCE_ENTRIES {
            return Err(SyncError::InvalidEntryCount {
                count,
                min: 1,
                max: MAX_PRESENCE_ENTRIES,
            });
        }
        let epoch_ms = r.read_u32()?;
        let room_id = RoomId::decode(r)?;
        Ok(Self {
            version,
            op,
            entry_count,
            epoch_ms,
            room_id,
        })
    }
}

/// Fixed 24-byte header preceding each entry's bounded custom metadata slice (`0..=256 B`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresenceEntryHeader {
    /// Peer whose presence state this entry describes.
    pub peer_id: PeerId,
    /// Per-peer wrapping RFC 1982 sequence number.
    pub seq: u32,
    /// Canonical IEEE-754 `f32` bits for cursor X (or quiet NaN when absent).
    pub cursor_x_bits: u32,
    /// Canonical IEEE-754 `f32` bits for cursor Y (or quiet NaN when absent).
    pub cursor_y_bits: u32,
    /// Bitmask of `PRESENCE_FLAG_*` flags.
    pub flags: u16,
    /// Byte length of the custom metadata slice immediately following this header.
    pub meta_len: u16,
}

impl PresenceEntryHeader {
    /// Creates an entry header with canonical cursor bits (`None` encodes canonical quiet NaN).
    #[inline]
    pub const fn new(
        peer_id: PeerId,
        seq: u32,
        cursor: Option<(f32, f32)>,
        leaving: bool,
        meta_len: u16,
    ) -> Self {
        let (cursor_x_bits, cursor_y_bits, cursor_flag) = match cursor {
            Some((x, y)) => (
                canonical_f32_bits(x),
                canonical_f32_bits(y),
                PRESENCE_FLAG_HAS_CURSOR,
            ),
            None => (CANONICAL_F32_NAN_BITS, CANONICAL_F32_NAN_BITS, 0),
        };
        let meta_flag = if meta_len > 0 {
            PRESENCE_FLAG_HAS_META
        } else {
            0
        };
        let leave_flag = if leaving { PRESENCE_FLAG_LEAVING } else { 0 };
        Self {
            peer_id,
            seq,
            cursor_x_bits,
            cursor_y_bits,
            flags: cursor_flag | meta_flag | leave_flag,
            meta_len,
        }
    }

    /// Returns `true` if [`PRESENCE_FLAG_HAS_CURSOR`] is set.
    #[inline]
    pub const fn has_cursor(&self) -> bool {
        (self.flags & PRESENCE_FLAG_HAS_CURSOR) != 0
    }

    /// Returns `true` if [`PRESENCE_FLAG_HAS_META`] is set.
    #[inline]
    pub const fn has_meta(&self) -> bool {
        (self.flags & PRESENCE_FLAG_HAS_META) != 0
    }

    /// Returns `true` if [`PRESENCE_FLAG_LEAVING`] is set.
    #[inline]
    pub const fn is_leaving(&self) -> bool {
        (self.flags & PRESENCE_FLAG_LEAVING) != 0
    }

    /// Decodes `(x, y)` cursor coordinates when [`Self::has_cursor`] is `true`.
    #[inline]
    pub const fn cursor(&self) -> Option<(f32, f32)> {
        if self.has_cursor() {
            Some((
                f32::from_bits(self.cursor_x_bits),
                f32::from_bits(self.cursor_y_bits),
            ))
        } else {
            None
        }
    }

    #[inline]
    pub(crate) fn validate(&self) -> Result<(), SyncError> {
        if (self.flags & !PRESENCE_FLAGS_KNOWN_MASK) != 0 {
            return Err(SyncError::UnknownFlags(self.flags));
        }
        let mlen = usize::from(self.meta_len);
        if mlen > MAX_PRESENCE_PAYLOAD_BYTES {
            return Err(SyncError::PayloadTooLarge {
                kind: "presence_meta",
                len: mlen,
                max: MAX_PRESENCE_PAYLOAD_BYTES,
            });
        }
        if mlen > 0 && !self.has_meta() {
            return Err(SyncError::InvalidValue(
                "presence meta_len > 0 without HAS_META flag",
            ));
        }
        Ok(())
    }

    #[inline]
    pub(crate) fn write_to<S: ByteSink>(&self, w: &mut S) -> Result<(), SyncError> {
        self.validate()?;
        w.put_u64(self.peer_id.as_u64())?;
        w.put_u32(self.seq)?;
        w.put_u32(self.cursor_x_bits)?;
        w.put_u32(self.cursor_y_bits)?;
        w.put_u16(self.flags)?;
        w.put_u16(self.meta_len)?;
        Ok(())
    }

    #[inline]
    pub(crate) fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, SyncError> {
        let peer_id = PeerId::decode(r)?;
        let seq = r.read_u32()?;
        let cursor_x_bits = canonical_f32_bits(f32::from_bits(r.read_u32()?));
        let cursor_y_bits = canonical_f32_bits(f32::from_bits(r.read_u32()?));
        let flags = r.read_u16()?;
        let meta_len = r.read_u16()?;
        let hdr = Self {
            peer_id,
            seq,
            cursor_x_bits,
            cursor_y_bits,
            flags,
            meta_len,
        };
        hdr.validate()?;
        Ok(hdr)
    }
}

/// Zero-copy borrowed presence entry for stack/arena encoding and validated decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresenceEntryRef<'a> {
    /// Fixed 24-byte entry header.
    pub header: PresenceEntryHeader,
    /// Borrowed custom metadata bytes (`meta.len() == header.meta_len`).
    pub meta: &'a [u8],
}

impl<'a> PresenceEntryRef<'a> {
    /// Constructs a validated borrowed presence entry, rejecting `meta` above 256 bytes.
    #[inline]
    pub fn new(
        peer_id: PeerId,
        seq: u32,
        cursor: Option<(f32, f32)>,
        leaving: bool,
        meta: &'a [u8],
    ) -> Result<Self, SyncError> {
        if meta.len() > MAX_PRESENCE_PAYLOAD_BYTES {
            return Err(SyncError::PayloadTooLarge {
                kind: "presence_meta",
                len: meta.len(),
                max: MAX_PRESENCE_PAYLOAD_BYTES,
            });
        }
        Ok(Self {
            header: PresenceEntryHeader::new(peer_id, seq, cursor, leaving, meta.len() as u16),
            meta,
        })
    }

    /// Returns the total encoded wire byte length of this entry (header + metadata).
    #[inline]
    pub const fn encoded_len(&self) -> usize {
        PRESENCE_ENTRY_HEADER_LEN + self.meta.len()
    }
}

/// Owned presence entry for convenience outside zero-allocation hot loops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresenceEntry {
    /// Fixed 24-byte entry header.
    pub header: PresenceEntryHeader,
    /// Owned custom metadata payload (`<= MAX_PRESENCE_PAYLOAD_BYTES`).
    pub meta: Vec<u8>,
}

impl PresenceEntry {
    /// Borrows this owned entry as a zero-copy [`PresenceEntryRef`].
    #[inline]
    pub fn as_ref(&self) -> PresenceEntryRef<'_> {
        PresenceEntryRef {
            header: self.header,
            meta: &self.meta,
        }
    }
}

const _: () = {
    assert!(size_of::<PresenceFrameHeader>() == PRESENCE_HEADER_LEN);
    assert!(align_of::<PresenceFrameHeader>() == 8);
    assert!(offset_of!(PresenceFrameHeader, version) == 0);
    assert!(offset_of!(PresenceFrameHeader, op) == 1);
    assert!(offset_of!(PresenceFrameHeader, entry_count) == 2);
    assert!(offset_of!(PresenceFrameHeader, epoch_ms) == 4);
    assert!(offset_of!(PresenceFrameHeader, room_id) == 8);

    assert!(size_of::<PresenceEntryHeader>() == PRESENCE_ENTRY_HEADER_LEN);
    assert!(align_of::<PresenceEntryHeader>() == 8);
    assert!(offset_of!(PresenceEntryHeader, peer_id) == 0);
    assert!(offset_of!(PresenceEntryHeader, seq) == 8);
    assert!(offset_of!(PresenceEntryHeader, cursor_x_bits) == 12);
    assert!(offset_of!(PresenceEntryHeader, cursor_y_bits) == 16);
    assert!(offset_of!(PresenceEntryHeader, flags) == 20);
    assert!(offset_of!(PresenceEntryHeader, meta_len) == 22);
};
