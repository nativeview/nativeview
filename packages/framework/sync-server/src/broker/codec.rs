//! Binary `NVSB` v2 room broker wire codec (`packages/framework/sync-server`).
//!
//! Compact framing carrying existing `nativeview-sync` `SyncFrame` / `PresenceFrame` encoded
//! payloads across multi-node server clusters with zero duplicate CRDT/presence serialization:
//!
//! | Offset | Size | Field            | Notes |
//! |--------|------|------------------|-------|
//! | 0      | 4    | `magic`          | `*b"NVSB"` |
//! | 4      | 1    | `version`        | `2` |
//! | 5      | 1    | `kind`           | [`RoomBrokerKind`] (`1..=6`) |
//! | 6      | 1    | `flags`          | Reserved (`0`, non-zero rejected) |
//! | 7      | 8    | `origin_node_id` | Non-zero `u64` LE (self-echo suppression) |
//! | 15     | 8    | `room_id`        | [`RoomId`] (`u64` LE) |
//! | 23     | 4    | `payload_len`    | `u32` LE (`<= MAX_ROOM_BROKER_PAYLOAD_BYTES`) |
//! | 27     | N    | `payload`        | Borrowed `SyncFrame` / `PresenceFrame` bytes (`0` for `ResyncRequest`) |

use core::fmt;

use nativeview_codec::{ByteReader, CodecError, NvCodec, NvDecode, SliceWriter};
use nativeview_crdt::MAX_WIRE_BYTES;
use nativeview_sync::RoomId;

/// 4-byte ASCII magic header identifying an `NVSB` room broker packet.
pub const ROOM_BROKER_MAGIC: [u8; 4] = *b"NVSB";

/// Current `NVSB` room broker wire format version.
pub const ROOM_BROKER_VERSION: u8 = 2;

/// Fixed byte length of an `NVSB` v2 packet header (`4 + 1 + 1 + 1 + 8 + 8 + 4 = 27` bytes).
pub const ROOM_BROKER_HEADER_LEN: usize = 27;

/// Hard maximum payload length carried inside one `NVSB` v2 packet (`16 MiB`, matching `MAX_WIRE_BYTES`).
pub const MAX_ROOM_BROKER_PAYLOAD_BYTES: usize = MAX_WIRE_BYTES;

/// Hard maximum total byte length of one `NVSB` v2 packet (header + payload).
pub const MAX_ROOM_BROKER_FRAME_BYTES: usize =
    ROOM_BROKER_HEADER_LEN + MAX_ROOM_BROKER_PAYLOAD_BYTES;

/// Inline stack encoding buffer capacity (`512` B: guarantees 0 heap allocations for all
/// `<= 256` B presence/delta packets and max-sized 296 B single-peer presence frames, while
/// spilling cleanly to the heap for large `StateSnapshot` packets).
pub const ROOM_BROKER_STACK_BUF_LEN: usize = 512;

/// Discriminator identifying the payload carried by an `NVSB` v2 room broker packet.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvCodec)]
pub enum RoomBrokerKind {
    /// Incremental CRDT `SyncFrame` (`SyncBody::SyncDelta`) from a sibling server node.
    CrdtDelta = 1,
    /// Full authoritative CRDT `SyncFrame` snapshot (`SYNC_FLAG_FULL_SNAPSHOT`) for anti-entropy.
    StateSnapshot = 2,
    /// Ephemeral or `BatchSnapshot` `PresenceFrame` payload from a sibling server node.
    PresenceUpdate = 3,
    /// Reliable `PresenceOp::PeerLeft` departure payload from a sibling server node.
    PresenceLeave = 4,
    /// Anti-entropy resync request asking peer nodes to emit `StateSnapshot` + local presence.
    /// Must carry an empty (`0`-byte) payload.
    ResyncRequest = 5,
    /// Access may have changed: every node asks its room policy again. The payload is the id of the
    /// person this is about, empty for everybody; [`RoomId`] `0` means all rooms.
    RecheckAccess = 6,
}

/// Allocation-free error returned by `NVSB` v2 room broker framing encoders and decoders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoomBrokerCodecError {
    /// Underlying `nativeview-codec` bounds, magic, version, enum, reserved, or trailing error.
    Codec(CodecError),
    /// `origin_node_id` was `0` (forbidden so self-echo suppression is always unambiguous).
    ZeroOriginNodeId,
    /// `RoomBrokerKind::ResyncRequest` carried a non-empty payload.
    InvalidResyncPayload,
    /// Total encoded frame exceeded [`MAX_ROOM_BROKER_FRAME_BYTES`].
    FrameTooLarge {
        /// Observed frame length in bytes.
        len: usize,
        /// Maximum allowed frame length in bytes.
        max: usize,
    },
    /// Payload slice exceeded [`MAX_ROOM_BROKER_PAYLOAD_BYTES`].
    PayloadTooLarge {
        /// Observed payload length in bytes.
        len: usize,
        /// Maximum allowed payload length in bytes.
        max: usize,
    },
}

impl From<CodecError> for RoomBrokerCodecError {
    #[inline]
    fn from(err: CodecError) -> Self {
        Self::Codec(err)
    }
}

impl fmt::Display for RoomBrokerCodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Codec(e) => write!(f, "NVSB broker codec error: {e}"),
            Self::ZeroOriginNodeId => {
                f.write_str("NVSB broker packet origin_node_id must be non-zero")
            }
            Self::InvalidResyncPayload => {
                f.write_str("NVSB ResyncRequest packet must carry an empty payload")
            }
            Self::FrameTooLarge { len, max } => {
                write!(f, "NVSB broker frame length {len}B exceeds max {max}B")
            }
            Self::PayloadTooLarge { len, max } => {
                write!(f, "NVSB broker payload length {len}B exceeds max {max}B")
            }
        }
    }
}

impl std::error::Error for RoomBrokerCodecError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Codec(e) => Some(e),
            _ => None,
        }
    }
}

/// Validated fixed 27-byte `NVSB` v2 header decoded directly from a stack array before allocating
/// any payload storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomBrokerHeader {
    /// Validated packet kind.
    pub kind: RoomBrokerKind,
    /// Validated flags byte (always `0`).
    pub flags: u8,
    /// Non-zero originating server node identifier used for self-echo suppression.
    pub origin_node_id: u64,
    /// Target [`RoomId`].
    pub room_id: RoomId,
    /// Validated payload byte length (`<= MAX_ROOM_BROKER_PAYLOAD_BYTES`; `0` for `ResyncRequest`).
    pub payload_len: u32,
}

impl RoomBrokerHeader {
    /// Validates and decodes the fixed 27-byte `NVSB` v2 header with zero heap allocations.
    #[inline]
    pub fn decode(bytes: &[u8; ROOM_BROKER_HEADER_LEN]) -> Result<Self, RoomBrokerCodecError> {
        let mut r = ByteReader::new(bytes);
        r.expect_magic(&ROOM_BROKER_MAGIC)?;
        let version = r.read_u8()?;
        if version != ROOM_BROKER_VERSION {
            return Err(CodecError::BadVersion(u32::from(version)).into());
        }
        let raw_kind = r.read_u8()?;
        let kind = RoomBrokerKind::from_repr(raw_kind).ok_or(CodecError::BadEnum {
            ty: "RoomBrokerKind",
            raw: i64::from(raw_kind),
        })?;
        let flags = r.read_u8()?;
        if flags != 0 {
            return Err(CodecError::NonZeroReserved(u64::from(flags)).into());
        }
        let origin_node_id = r.read_u64()?;
        if origin_node_id == 0 {
            return Err(RoomBrokerCodecError::ZeroOriginNodeId);
        }
        let room_id = RoomId::decode(&mut r)?;
        let payload_len = r.read_u32()?;
        let plen = payload_len as usize;
        if plen > MAX_ROOM_BROKER_PAYLOAD_BYTES {
            return Err(CodecError::LenOverflow {
                len: plen,
                max: MAX_ROOM_BROKER_PAYLOAD_BYTES,
            }
            .into());
        }
        if kind == RoomBrokerKind::ResyncRequest && plen != 0 {
            return Err(RoomBrokerCodecError::InvalidResyncPayload);
        }
        r.finish()?;
        Ok(Self {
            kind,
            flags,
            origin_node_id,
            room_id,
            payload_len,
        })
    }

    /// Pairs this already-validated header with its exact payload slice without re-parsing header bytes.
    #[inline]
    pub fn into_view<'a>(
        self,
        payload: &'a [u8],
    ) -> Result<RoomBrokerPacketView<'a>, RoomBrokerCodecError> {
        let expected = self.payload_len as usize;
        if payload.len() < expected {
            return Err(CodecError::Truncated {
                needed: expected,
                remaining: payload.len(),
            }
            .into());
        }
        if payload.len() > expected {
            return Err(CodecError::TrailingBytes(payload.len() - expected).into());
        }
        Ok(RoomBrokerPacketView {
            kind: self.kind,
            flags: self.flags,
            origin_node_id: self.origin_node_id,
            room_id: self.room_id,
            payload,
        })
    }
}

/// Zero-copy borrowed view over a validated `NVSB` v2 room broker packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomBrokerPacketView<'a> {
    /// Validated packet kind (`CrdtDelta`, `StateSnapshot`, `PresenceUpdate`, `PresenceLeave`, `ResyncRequest`).
    pub kind: RoomBrokerKind,
    /// Validated flags byte (always `0`).
    pub flags: u8,
    /// Non-zero originating server node identifier used for self-echo suppression.
    pub origin_node_id: u64,
    /// Target [`RoomId`].
    pub room_id: RoomId,
    /// Borrowed payload bytes (`SyncFrame` / `PresenceFrame` / empty for `ResyncRequest`).
    pub payload: &'a [u8],
}

impl<'a> RoomBrokerPacketView<'a> {
    /// Validates and decodes an `NVSB` v2 packet from `bytes` with zero heap allocations.
    ///
    /// Rejects oversized frames, bad magic, unsupported version, unknown `kind`, non-zero reserved
    /// `flags`, zero `origin_node_id`, non-empty `ResyncRequest` payloads, truncated headers or
    /// payloads, and any trailing bytes.
    #[inline]
    pub fn decode(bytes: &'a [u8]) -> Result<Self, RoomBrokerCodecError> {
        if bytes.len() > MAX_ROOM_BROKER_FRAME_BYTES {
            return Err(RoomBrokerCodecError::FrameTooLarge {
                len: bytes.len(),
                max: MAX_ROOM_BROKER_FRAME_BYTES,
            });
        }
        let Ok(hdr_bytes) =
            <[u8; ROOM_BROKER_HEADER_LEN]>::try_from(bytes.get(..ROOM_BROKER_HEADER_LEN).ok_or(
                CodecError::Truncated {
                    needed: ROOM_BROKER_HEADER_LEN,
                    remaining: bytes.len(),
                },
            )?)
        else {
            return Err(CodecError::Truncated {
                needed: ROOM_BROKER_HEADER_LEN,
                remaining: bytes.len(),
            }
            .into());
        };
        let header = RoomBrokerHeader::decode(&hdr_bytes)?;
        header.into_view(&bytes[ROOM_BROKER_HEADER_LEN..])
    }
}

#[inline]
fn validate_encode_inputs(
    kind: RoomBrokerKind,
    origin_node_id: u64,
    payload_len: usize,
) -> Result<(usize, u32), RoomBrokerCodecError> {
    if origin_node_id == 0 {
        return Err(RoomBrokerCodecError::ZeroOriginNodeId);
    }
    if payload_len > MAX_ROOM_BROKER_PAYLOAD_BYTES {
        return Err(RoomBrokerCodecError::PayloadTooLarge {
            len: payload_len,
            max: MAX_ROOM_BROKER_PAYLOAD_BYTES,
        });
    }
    if kind == RoomBrokerKind::ResyncRequest && payload_len != 0 {
        return Err(RoomBrokerCodecError::InvalidResyncPayload);
    }
    let payload_len_u32 =
        u32::try_from(payload_len).map_err(|_| RoomBrokerCodecError::PayloadTooLarge {
            len: payload_len,
            max: MAX_ROOM_BROKER_PAYLOAD_BYTES,
        })?;
    Ok((ROOM_BROKER_HEADER_LEN + payload_len, payload_len_u32))
}

/// Validates inputs and writes one `NVSB` v2 packet into `dst` with zero heap allocations.
///
/// Returns the exact total byte length written (`ROOM_BROKER_HEADER_LEN + payload.len()`).
pub fn encode_room_packet_into(
    kind: RoomBrokerKind,
    origin_node_id: u64,
    room_id: RoomId,
    payload: &[u8],
    dst: &mut [u8],
) -> Result<usize, RoomBrokerCodecError> {
    let (total, payload_len) = validate_encode_inputs(kind, origin_node_id, payload.len())?;
    if dst.len() < total {
        return Err(CodecError::Truncated {
            needed: total,
            remaining: dst.len(),
        }
        .into());
    }
    let mut w = SliceWriter::new(&mut dst[..total]);
    w.write_raw(&ROOM_BROKER_MAGIC)?;
    w.write_u8(ROOM_BROKER_VERSION)?;
    w.write_u8(kind as u8)?;
    w.write_u8(0)?;
    w.write_u64(origin_node_id)?;
    w.write_u64(room_id.raw())?;
    w.write_u32(payload_len)?;
    w.write_raw(payload)?;
    w.finish()?;
    Ok(total)
}

/// Encodes one `NVSB` v2 packet onto a stack buffer (0 heap allocations whenever
/// `ROOM_BROKER_HEADER_LEN + payload.len() <= ROOM_BROKER_STACK_BUF_LEN`) or spills to a heap
/// buffer for large snapshots, then invokes `f` with the encoded byte slice.
pub fn with_encoded_room_packet<R>(
    kind: RoomBrokerKind,
    origin_node_id: u64,
    room_id: RoomId,
    payload: &[u8],
    f: impl FnOnce(&[u8]) -> R,
) -> Result<R, RoomBrokerCodecError> {
    let (total, _) = validate_encode_inputs(kind, origin_node_id, payload.len())?;
    if total <= ROOM_BROKER_STACK_BUF_LEN {
        let mut stack = [0u8; ROOM_BROKER_STACK_BUF_LEN];
        let written =
            encode_room_packet_into(kind, origin_node_id, room_id, payload, &mut stack[..total])?;
        Ok(f(&stack[..written]))
    } else {
        let mut heap = vec![0u8; total];
        let written = encode_room_packet_into(kind, origin_node_id, room_id, payload, &mut heap)?;
        Ok(f(&heap[..written]))
    }
}

/// Encodes one `NVSB` v2 packet into an owned `Vec<u8>`.
pub fn encode_room_packet(
    kind: RoomBrokerKind,
    origin_node_id: u64,
    room_id: RoomId,
    payload: &[u8],
) -> Result<Vec<u8>, RoomBrokerCodecError> {
    let (total, _) = validate_encode_inputs(kind, origin_node_id, payload.len())?;
    let mut out = vec![0u8; total];
    let written = encode_room_packet_into(kind, origin_node_id, room_id, payload, &mut out)?;
    out.truncate(written);
    Ok(out)
}
