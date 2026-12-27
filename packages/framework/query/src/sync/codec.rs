//! Compact binary `NVQB` v1 wire codec for multi-tab query cache sync.
//!
//! Wire format (all little-endian via [`nativeview_codec`]):
//! - `[0..4]`   magic `"NVQB"`
//! - `[4]`      version `1u8` ([`NVQB_VERSION`])
//! - `[5..13]`  `sender_id: u64`
//! - `[13..21]` `sent_at_ms: i64`
//! - `[21]`     `kind: u8`:
//!   - `0` = `InvalidateTags`: `tag_count: u16` + `tag_count` little-endian `u64` tags
//!   - `1` = `InvalidateAll`: 0 payload bytes
//!   - `2` = `QuerySettled`: `nv0q_len: u32` + `NV0Q` v2 bytes
//!   - `3` = `RemoveSlot`: `proc_id: u64` + `args_len: u32` + `encoded_args` bytes
//!   - `4` = `ClearAll`: 0 payload bytes (evicts inactive slots & wipes active slots on peers)
//! - Zero trailing bytes permitted.

use core::fmt;

use nativeview_codec::{ByteReader, ByteSink, ByteWriter, CodecError, SliceWriter};
use nativeview_rpc::{ProcId, Tag64};

use crate::hydrate::{validate_nv0q_header, DehydrateError};
use crate::persist::MAX_PERSIST_PAYLOAD_BYTES;

/// Fixed 4-byte magic prefix for multi-tab query sync packets.
pub const NVQB_MAGIC: [u8; 4] = *b"NVQB";
/// Current `NVQB` multi-tab sync wire format version (`1`).
pub const NVQB_VERSION: u8 = 1;
/// Fixed header byte size (`4 magic + 1 ver + 8 sender_id + 8 sent_at_ms + 1 kind = 22`).
pub const NVQB_HEADER_BYTES: usize = 22;
/// Hard ceiling on tags carried in a single `InvalidateTags` packet.
pub const MAX_SYNC_TAGS: usize = 1024;
/// Hard ceiling on `encoded_args` length inside a `RemoveSlot` packet (1 MiB).
pub const MAX_SYNC_ARGS_BYTES: usize = 1024 * 1024;
/// Hard maximum total byte size of any valid `NVQB` v1 packet.
pub const MAX_SYNC_PACKET_BYTES: usize = NVQB_HEADER_BYTES + 4 + MAX_PERSIST_PAYLOAD_BYTES;
/// Stack buffer capacity used for zero-allocation encoding of small `NVQB` packets.
pub const SYNC_STACK_BUF_BYTES: usize = 256;

const KIND_INVALIDATE_TAGS: u8 = 0;
const KIND_INVALIDATE_ALL: u8 = 1;
const KIND_QUERY_SETTLED: u8 = 2;
const KIND_REMOVE_SLOT: u8 = 3;
const KIND_CLEAR_ALL: u8 = 4;

/// Failure returned when encoding, decoding, or transporting `NVQB` v1 multi-tab sync packets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncError {
    /// Packet did not begin with the `"NVQB"` magic header.
    InvalidMagic,
    /// Packet version byte did not match [`NVQB_VERSION`].
    UnsupportedVersion(u8),
    /// Packet ended before all declared fields could be read.
    Truncated,
    /// Packet contained unconsumed trailing bytes.
    TrailingBytes(usize),
    /// Packet message kind discriminant was unrecognized.
    UnknownKind(u8),
    /// `InvalidateTags` packet exceeded [`MAX_SYNC_TAGS`].
    TooManyTags(usize),
    /// Packet payload exceeded its wire size limit.
    TooLarge(usize),
    /// Remote packet timestamp was negative or beyond allowed future clock skew.
    ClockSkew {
        /// Timestamp carried in the incoming `NVQB` packet.
        sent_at_ms: i64,
        /// Current local clock timestamp observed on receive.
        now_ms: u64,
    },
    /// Inner `NV0Q` payload in `QuerySettled` failed validation or decoding.
    Dehydrate(DehydrateError),
    /// Platform sync transport failure (e.g., `BroadcastChannel` unavailable).
    Transport(String),
}

impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic => f.write_str("invalid NVQB sync packet magic"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported NVQB sync version {v}"),
            Self::Truncated => f.write_str("truncated NVQB sync packet"),
            Self::TrailingBytes(n) => write!(f, "NVQB sync packet has {n} trailing byte(s)"),
            Self::UnknownKind(k) => write!(f, "unknown NVQB sync message kind {k}"),
            Self::TooManyTags(n) => write!(f, "NVQB sync packet has too many tags ({n})"),
            Self::TooLarge(n) => write!(f, "NVQB sync payload exceeds limit ({n} bytes)"),
            Self::ClockSkew { sent_at_ms, now_ms } => write!(
                f,
                "NVQB sync timestamp ({sent_at_ms} ms) is skewed relative to clock ({now_ms} ms)"
            ),
            Self::Dehydrate(err) => write!(f, "NVQB inner NV0Q error: {err}"),
            Self::Transport(msg) => write!(f, "query sync transport error: {msg}"),
        }
    }
}

impl std::error::Error for SyncError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Dehydrate(err) => Some(err),
            _ => None,
        }
    }
}

impl From<DehydrateError> for SyncError {
    #[inline]
    fn from(err: DehydrateError) -> Self {
        Self::Dehydrate(err)
    }
}

/// Borrowed message payload for zero-clone `NVQB` encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncMessageRef<'a> {
    /// Invalidates every cached slot carrying any of the given tags.
    InvalidateTags(&'a [Tag64]),
    /// Wildcard invalidation (`wildcard_epoch += 1`).
    InvalidateAll,
    /// Propagates one or more settled entries encoded as an `NV0Q` v2 snapshot.
    QuerySettled(&'a [u8]),
    /// Removes or clears a specific cached `(proc_id, encoded_args)` slot.
    RemoveSlot {
        /// Procedure identifier of the slot to remove.
        proc_id: ProcId,
        /// Encoded procedure arguments identifying the slot.
        encoded_args: &'a [u8],
    },
    /// Drops every cached entry across the peer client (`QueryClient::clear`).
    ClearAll,
}

/// Owned decoded `NVQB` v1 message payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncMessage {
    /// Invalidates every cached slot carrying any of the listed tags.
    InvalidateTags(Vec<Tag64>),
    /// Wildcard invalidation (`wildcard_epoch += 1`).
    InvalidateAll,
    /// Propagates settled entries encoded in `NV0Q` v2 format.
    QuerySettled(Vec<u8>),
    /// Removes or clears a specific cached `(proc_id, encoded_args)` slot.
    RemoveSlot {
        /// Procedure identifier of the slot to remove.
        proc_id: ProcId,
        /// Encoded procedure arguments identifying the slot.
        encoded_args: Vec<u8>,
    },
    /// Drops every cached entry across the peer client (`QueryClient::clear`).
    ClearAll,
}

/// Owned decoded `NVQB` v1 wire packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncPacket {
    /// Unique identifier of the emitting [`crate::QueryClient`] sync bridge (for self-echo filter).
    pub sender_id: u64,
    /// Sender clock timestamp in milliseconds when this packet was emitted.
    pub sent_at_ms: i64,
    /// Decoded sync message payload.
    pub message: SyncMessage,
}

/// Zero-copy borrowed view of a decoded `NVQB` v1 wire packet.
pub(crate) struct SyncPacketView<'a> {
    pub sender_id: u64,
    pub sent_at_ms: i64,
    pub message: SyncMessageView<'a>,
}

pub(crate) enum SyncMessageView<'a> {
    InvalidateTags {
        count: usize,
        raw_le_tags: &'a [u8],
    },
    InvalidateAll,
    QuerySettled(&'a [u8]),
    RemoveSlot {
        proc_id: ProcId,
        encoded_args: &'a [u8],
    },
    ClearAll,
}

fn encoded_packet_len(message: SyncMessageRef<'_>) -> Result<usize, SyncError> {
    match message {
        SyncMessageRef::InvalidateTags(tags) => {
            if tags.len() > MAX_SYNC_TAGS {
                return Err(SyncError::TooManyTags(tags.len()));
            }
            Ok(NVQB_HEADER_BYTES + 2 + tags.len() * 8)
        }
        SyncMessageRef::InvalidateAll | SyncMessageRef::ClearAll => Ok(NVQB_HEADER_BYTES),
        SyncMessageRef::QuerySettled(nv0q) => {
            if nv0q.len() > MAX_PERSIST_PAYLOAD_BYTES {
                return Err(SyncError::TooLarge(nv0q.len()));
            }
            validate_nv0q_header(nv0q)?;
            Ok(NVQB_HEADER_BYTES + 4 + nv0q.len())
        }
        SyncMessageRef::RemoveSlot { encoded_args, .. } => {
            if encoded_args.len() > MAX_SYNC_ARGS_BYTES {
                return Err(SyncError::TooLarge(encoded_args.len()));
            }
            Ok(NVQB_HEADER_BYTES + 8 + 4 + encoded_args.len())
        }
    }
}

fn write_sync_packet_to_sink<S: ByteSink>(
    sink: &mut S,
    sender_id: u64,
    sent_at_ms: i64,
    message: SyncMessageRef<'_>,
) -> Result<(), CodecError> {
    sink.put_raw(&NVQB_MAGIC)?;
    sink.put_u8(NVQB_VERSION)?;
    sink.put_u64(sender_id)?;
    sink.put_i64(sent_at_ms)?;
    match message {
        SyncMessageRef::InvalidateTags(tags) => {
            sink.put_u8(KIND_INVALIDATE_TAGS)?;
            sink.put_u16(tags.len() as u16)?;
            for tag in tags {
                sink.put_u64(tag.raw())?;
            }
        }
        SyncMessageRef::InvalidateAll => {
            sink.put_u8(KIND_INVALIDATE_ALL)?;
        }
        SyncMessageRef::QuerySettled(nv0q) => {
            sink.put_u8(KIND_QUERY_SETTLED)?;
            sink.put_len_max(nv0q.len(), MAX_PERSIST_PAYLOAD_BYTES)?;
            sink.put_raw(nv0q)?;
        }
        SyncMessageRef::RemoveSlot {
            proc_id,
            encoded_args,
        } => {
            sink.put_u8(KIND_REMOVE_SLOT)?;
            sink.put_u64(proc_id.raw())?;
            sink.put_len_max(encoded_args.len(), MAX_SYNC_ARGS_BYTES)?;
            sink.put_raw(encoded_args)?;
        }
        SyncMessageRef::ClearAll => {
            sink.put_u8(KIND_CLEAR_ALL)?;
        }
    }
    Ok(())
}

/// Encodes one `NVQB` v1 packet into an owned `Vec<u8>` with exact single-allocation capacity.
pub fn encode_sync_packet(
    sender_id: u64,
    sent_at_ms: i64,
    message: SyncMessageRef<'_>,
) -> Result<Vec<u8>, SyncError> {
    let exact_len = encoded_packet_len(message)?;
    let mut w = ByteWriter::with_capacity(exact_len);
    write_sync_packet_to_sink(&mut w, sender_id, sent_at_ms, message)
        .map_err(|_| SyncError::TooLarge(exact_len))?;
    debug_assert_eq!(w.len(), exact_len);
    Ok(w.into_bytes())
}

/// Encodes one `NVQB` v1 packet into a stack buffer (zero heap allocations when `<= 256` bytes,
/// spilling cleanly to one exact-sized `Vec` otherwise) and passes the encoded slice to `f`.
pub fn with_encoded_sync_packet<R>(
    sender_id: u64,
    sent_at_ms: i64,
    message: SyncMessageRef<'_>,
    f: impl FnOnce(&[u8]) -> R,
) -> Result<R, SyncError> {
    let exact_len = encoded_packet_len(message)?;
    if exact_len <= SYNC_STACK_BUF_BYTES {
        let mut stack = [0u8; SYNC_STACK_BUF_BYTES];
        let mut w = SliceWriter::new(&mut stack[..exact_len]);
        write_sync_packet_to_sink(&mut w, sender_id, sent_at_ms, message)
            .map_err(|_| SyncError::TooLarge(exact_len))?;
        w.finish().map_err(|_| SyncError::Truncated)?;
        Ok(f(&stack[..exact_len]))
    } else {
        let heap = encode_sync_packet(sender_id, sent_at_ms, message)?;
        Ok(f(&heap))
    }
}

/// Decodes and validates framing of an `NVQB` v1 packet without heap allocations.
pub(crate) fn decode_sync_packet_view(bytes: &[u8]) -> Result<SyncPacketView<'_>, SyncError> {
    if bytes.len() < NVQB_HEADER_BYTES {
        if bytes.len() >= NVQB_MAGIC.len() && bytes[..NVQB_MAGIC.len()] != NVQB_MAGIC {
            return Err(SyncError::InvalidMagic);
        }
        return Err(SyncError::Truncated);
    }
    let mut r = ByteReader::new(bytes);
    r.expect_magic(&NVQB_MAGIC)
        .map_err(|_| SyncError::InvalidMagic)?;
    let version = r.read_u8().map_err(|_| SyncError::Truncated)?;
    if version != NVQB_VERSION {
        return Err(SyncError::UnsupportedVersion(version));
    }
    let sender_id = r.read_u64().map_err(|_| SyncError::Truncated)?;
    let sent_at_ms = r.read_i64().map_err(|_| SyncError::Truncated)?;
    let kind = r.read_u8().map_err(|_| SyncError::Truncated)?;

    let message = match kind {
        KIND_INVALIDATE_TAGS => {
            let count = r.read_u16().map_err(|_| SyncError::Truncated)? as usize;
            if count > MAX_SYNC_TAGS {
                return Err(SyncError::TooManyTags(count));
            }
            let raw_le_tags = r
                .read_exact(count * 8)
                .map_err(|_| SyncError::Truncated)?;
            SyncMessageView::InvalidateTags { count, raw_le_tags }
        }
        KIND_INVALIDATE_ALL => SyncMessageView::InvalidateAll,
        KIND_QUERY_SETTLED => {
            let nv0q = r
                .read_bytes(MAX_PERSIST_PAYLOAD_BYTES)
                .map_err(|err| match err {
                    CodecError::LenOverflow { len, .. } => SyncError::TooLarge(len),
                    _ => SyncError::Truncated,
                })?;
            validate_nv0q_header(nv0q)?;
            SyncMessageView::QuerySettled(nv0q)
        }
        KIND_REMOVE_SLOT => {
            let proc_id = ProcId::from_raw(r.read_u64().map_err(|_| SyncError::Truncated)?);
            let encoded_args = r
                .read_bytes(MAX_SYNC_ARGS_BYTES)
                .map_err(|err| match err {
                    CodecError::LenOverflow { len, .. } => SyncError::TooLarge(len),
                    _ => SyncError::Truncated,
                })?;
            SyncMessageView::RemoveSlot {
                proc_id,
                encoded_args,
            }
        }
        KIND_CLEAR_ALL => SyncMessageView::ClearAll,
        other => return Err(SyncError::UnknownKind(other)),
    };

    if r.remaining() != 0 {
        return Err(SyncError::TrailingBytes(r.remaining()));
    }

    Ok(SyncPacketView {
        sender_id,
        sent_at_ms,
        message,
    })
}

/// Decodes an `NVQB` v1 binary wire packet into an owned [`SyncPacket`].
pub fn decode_sync_packet(bytes: &[u8]) -> Result<SyncPacket, SyncError> {
    let view = decode_sync_packet_view(bytes)?;
    let message = match view.message {
        SyncMessageView::InvalidateTags { count, raw_le_tags } => {
            let mut tags = Vec::with_capacity(count);
            for &chunk in raw_le_tags.as_chunks::<8>().0 {
                tags.push(Tag64::from_raw(u64::from_le_bytes(chunk)));
            }
            SyncMessage::InvalidateTags(tags)
        }
        SyncMessageView::InvalidateAll => SyncMessage::InvalidateAll,
        SyncMessageView::QuerySettled(nv0q) => SyncMessage::QuerySettled(nv0q.to_vec()),
        SyncMessageView::RemoveSlot {
            proc_id,
            encoded_args,
        } => SyncMessage::RemoveSlot {
            proc_id,
            encoded_args: encoded_args.to_vec(),
        },
        SyncMessageView::ClearAll => SyncMessage::ClearAll,
    };
    Ok(SyncPacket {
        sender_id: view.sender_id,
        sent_at_ms: view.sent_at_ms,
        message,
    })
}
