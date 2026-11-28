//! Sans-I/O little-endian binary sub-protocols for `NveWireChannel::Rpc` and
//! `NveWireChannel::Push`, with zero-allocation borrowed views (`RpcCallView`, `RpcReplyView`,
//! `PushInvalidateView`) and strict pre-allocation bounds.
//!
//! Compiles with `--no-default-features` on native, `wasm32-unknown-unknown`, and `wasm32-wasip2`.

use core::fmt;

use nve_codec::{ByteReader, ByteWriter, CodecError, NveCodec};
use nve_rpc::{Tag64, MAX_INVALIDATE_HEADER_TAGS};
use nve_wire_core::{
    NveWireChannel, NveWireError, NveWireFrame, NveWireHeader, NveWireKind, NVE_WIRE_FLAG_XXH64,
    NVE_WIRE_HEADER_SIZE, NVE_WIRE_TRAILER_SIZE, NVE_WIRE_XXH64_SEED,
};

pub use crate::wire_codec_rpc::{
    encode_rpc_call_into, encode_rpc_cancel, encode_rpc_cancel_into, encode_rpc_reply_into,
    HeaderIter, RpcCallView, RpcMessageView, RpcReplyView,
};

/// Fixed little-endian header size of `RpcOp::Call` (`20 B`).
pub const RPC_CALL_HEADER_SIZE: usize = 20;
/// Fixed little-endian header size of `RpcOp::Reply` (`12 B`).
pub const RPC_REPLY_HEADER_SIZE: usize = 12;
/// Fixed little-endian message size of `RpcOp::Cancel` (`8 B`).
pub const RPC_CANCEL_SIZE: usize = 8;

/// Fixed little-endian header size of `PushOp::Subscribe` / `PushOp::Unsubscribe` (`4 B`).
pub const PUSH_DELTA_HEADER_SIZE: usize = 4;
/// Fixed little-endian header size of `PushOp::Sync` (`20 B`).
pub const PUSH_SYNC_HEADER_SIZE: usize = 20;
/// Fixed little-endian header size of `PushOp::Invalidate` (`20 B`).
pub const PUSH_INVALIDATE_HEADER_SIZE: usize = 20;

/// Maximum per-call metadata headers accepted on `RpcOp::Call`.
pub const MAX_RPC_CALL_HEADERS: usize = 16;
/// Maximum byte length of a single RPC header name.
pub const MAX_RPC_HEADER_NAME_BYTES: usize = 64;
/// Maximum byte length of a single RPC header value.
pub const MAX_RPC_HEADER_VALUE_BYTES: usize = 2048;
/// Maximum raw `Tag64` entries carried in a single `RpcOp::Reply`.
pub const MAX_RPC_REPLY_TAGS: usize = MAX_INVALIDATE_HEADER_TAGS;
/// Maximum raw `Tag64` entries carried in a single `PushOp::Subscribe` / `Unsubscribe`.
pub const MAX_PUSH_DELTA_TAGS: usize = 256;
/// Maximum raw `Tag64` entries carried in a single `PushOp::Sync`.
pub const MAX_PUSH_SYNC_TAGS: usize = 4096;
/// Maximum raw `Tag64` entries carried in a single `PushOp::Invalidate`.
pub const MAX_PUSH_INVALIDATE_TAGS: usize = 256;

/// `RpcOp::Reply` flag: invalidate all client query entries (must carry `tag_count == 0`).
pub const RPC_REPLY_FLAG_INVALIDATE_ALL: u8 = 1 << 0;
/// Reserved v2 streaming flag on `RpcOp::Reply` — strictly rejected in v1.
pub const RPC_REPLY_FLAG_HAS_MORE_CHUNKS: u8 = 1 << 1;
pub(crate) const RPC_REPLY_KNOWN_FLAGS: u8 = RPC_REPLY_FLAG_INVALIDATE_ALL;

/// `PushOp::Sync` flag: client has at least one active query subscribed to all tags (`*`).
pub const PUSH_SYNC_FLAG_SUBSCRIBE_ALL: u8 = 1 << 0;
/// `PushOp::Invalidate` flag: fail-closed wildcard invalidation (clear/refetch all cached queries).
pub const PUSH_INVALIDATE_FLAG_ALL: u8 = 1 << 0;

/// Opcode discriminator for `NveWireChannel::Rpc` payloads.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NveCodec)]
pub enum RpcOp {
    Call = 1,
    Reply = 2,
    Cancel = 3,
}

/// Opcode discriminator for `NveWireChannel::Push` payloads.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NveCodec)]
pub enum PushOp {
    Subscribe = 1,
    Unsubscribe = 2,
    Sync = 3,
    Invalidate = 4,
}

/// Errors returned by `wire_codec` encoding and decoding routines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireCodecError {
    Codec(CodecError),
    UnknownRpcOp(u8),
    UnknownPushOp(u8),
    UnknownReplyKind(u8),
    UnsupportedFlags(u8),
    UnsupportedChunkedReply,
    NonZeroReserved(u16),
    TooManyHeaders { count: usize, max: usize },
    EmptyHeaderName,
    HeaderNameTooLong { len: usize, max: usize },
    HeaderValueTooLong { len: usize, max: usize },
    TooManyTags { count: usize, max: usize },
    TagsWithInvalidateAll,
    BodyTooLarge { len: usize, max: usize },
}

impl From<CodecError> for WireCodecError {
    #[inline]
    fn from(err: CodecError) -> Self {
        Self::Codec(err)
    }
}

impl fmt::Display for WireCodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Codec(err) => write!(f, "{err}"),
            Self::UnknownRpcOp(op) => write!(f, "unknown RpcOp discriminant: {op}"),
            Self::UnknownPushOp(op) => write!(f, "unknown PushOp discriminant: {op}"),
            Self::UnknownReplyKind(k) => write!(f, "unknown ReplyKind discriminant: {k}"),
            Self::UnsupportedFlags(fl) => write!(f, "unsupported wire flags: 0x{fl:02x}"),
            Self::UnsupportedChunkedReply => {
                f.write_str("RpcOp::Reply HAS_MORE_CHUNKS is not supported in v1")
            }
            Self::NonZeroReserved(r) => write!(f, "non-zero reserved field: {r}"),
            Self::TooManyHeaders { count, max } => {
                write!(f, "RPC call header count {count} exceeds max {max}")
            }
            Self::EmptyHeaderName => f.write_str("RPC call header name must not be empty"),
            Self::HeaderNameTooLong { len, max } => {
                write!(f, "RPC call header name length {len} exceeds max {max}")
            }
            Self::HeaderValueTooLong { len, max } => {
                write!(f, "RPC call header value length {len} exceeds max {max}")
            }
            Self::TooManyTags { count, max } => {
                write!(f, "wire tag count {count} exceeds max {max}")
            }
            Self::TagsWithInvalidateAll => {
                f.write_str("explicit tags must be empty when INVALIDATE_ALL flag is set")
            }
            Self::BodyTooLarge { len, max } => {
                write!(f, "RPC payload length {len} exceeds max {max}")
            }
        }
    }
}

impl std::error::Error for WireCodecError {}

/// Zero-allocation iterator decoding little-endian 8-byte [`Tag64`] values from a validated slice.
#[derive(Debug, Clone)]
pub struct TagIter<'a> {
    reader: ByteReader<'a>,
}

impl<'a> TagIter<'a> {
    #[inline]
    pub(crate) fn new(raw: &'a [u8]) -> Self {
        debug_assert_eq!(raw.len() % 8, 0);
        Self {
            reader: ByteReader::new(raw),
        }
    }
}

impl Iterator for TagIter<'_> {
    type Item = Tag64;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.reader.read_u64().ok().map(Tag64::from_raw)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.len();
        (len, Some(len))
    }
}

impl ExactSizeIterator for TagIter<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.reader.remaining() / 8
    }
}

/// Zero-copy validated slice of little-endian 8-byte [`Tag64`] values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TagSliceView<'a> {
    raw: &'a [u8],
}

impl<'a> TagSliceView<'a> {
    #[inline]
    pub const fn len(&self) -> usize {
        self.raw.len() / 8
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }

    #[inline]
    pub fn tags(&self) -> TagIter<'a> {
        TagIter::new(self.raw)
    }

    #[inline]
    pub fn copy_into(&self, out: &mut Vec<Tag64>) {
        out.clear();
        out.extend(self.tags());
    }
}

/// Zero-copy borrowed view of one decoded `PushOp::Sync` payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PushSyncView<'a> {
    pub subscribe_all: bool,
    pub server_epoch: u64,
    pub last_seq: u64,
    pub tags: TagSliceView<'a>,
}

/// Zero-copy borrowed view of one decoded `PushOp::Invalidate` payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PushInvalidateView<'a> {
    pub server_epoch: u64,
    pub seq: u64,
    pub invalidate_all: bool,
    pub tags: TagSliceView<'a>,
}

impl<'a> PushInvalidateView<'a> {
    #[inline]
    pub const fn tag_count(&self) -> usize {
        self.tags.len()
    }

    #[inline]
    pub fn tags(&self) -> TagIter<'a> {
        self.tags.tags()
    }

    #[inline]
    pub fn copy_tags_into(&self, out: &mut Vec<Tag64>) {
        self.tags.copy_into(out);
    }

    /// Decodes a standalone `PushOp::Invalidate` payload with zero heap allocations.
    pub fn decode(bytes: &'a [u8]) -> Result<Self, WireCodecError> {
        match PushMessageView::decode(bytes)? {
            PushMessageView::Invalidate(view) => Ok(view),
            _ => Err(WireCodecError::UnknownPushOp(
                bytes.first().copied().unwrap_or(0),
            )),
        }
    }
}

/// Zero-copy decoded message from `NveWireChannel::Push`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushMessageView<'a> {
    Subscribe(TagSliceView<'a>),
    Unsubscribe(TagSliceView<'a>),
    Sync(PushSyncView<'a>),
    Invalidate(PushInvalidateView<'a>),
}

impl<'a> PushMessageView<'a> {
    pub fn decode(bytes: &'a [u8]) -> Result<Self, WireCodecError> {
        let mut r = ByteReader::new(bytes);
        let raw_op = r.read_u8()?;
        let op = PushOp::from_repr(raw_op).ok_or(WireCodecError::UnknownPushOp(raw_op))?;
        let flags = r.read_u8()?;
        let tag_count = r.read_u16()? as usize;

        match op {
            PushOp::Subscribe | PushOp::Unsubscribe => {
                if flags != 0 {
                    return Err(WireCodecError::UnsupportedFlags(flags));
                }
                if tag_count > MAX_PUSH_DELTA_TAGS {
                    return Err(WireCodecError::TooManyTags {
                        count: tag_count,
                        max: MAX_PUSH_DELTA_TAGS,
                    });
                }
                debug_assert_eq!(r.pos(), PUSH_DELTA_HEADER_SIZE);
                let raw = r.read_exact(tag_count * 8)?;
                r.finish()?;
                let view = TagSliceView { raw };
                if op == PushOp::Subscribe {
                    Ok(Self::Subscribe(view))
                } else {
                    Ok(Self::Unsubscribe(view))
                }
            }
            PushOp::Sync => {
                if (flags & !PUSH_SYNC_FLAG_SUBSCRIBE_ALL) != 0 {
                    return Err(WireCodecError::UnsupportedFlags(flags));
                }
                if tag_count > MAX_PUSH_SYNC_TAGS {
                    return Err(WireCodecError::TooManyTags {
                        count: tag_count,
                        max: MAX_PUSH_SYNC_TAGS,
                    });
                }
                let server_epoch = r.read_u64()?;
                let last_seq = r.read_u64()?;
                debug_assert_eq!(r.pos(), PUSH_SYNC_HEADER_SIZE);
                let raw = r.read_exact(tag_count * 8)?;
                r.finish()?;
                Ok(Self::Sync(PushSyncView {
                    subscribe_all: (flags & PUSH_SYNC_FLAG_SUBSCRIBE_ALL) != 0,
                    server_epoch,
                    last_seq,
                    tags: TagSliceView { raw },
                }))
            }
            PushOp::Invalidate => {
                if (flags & !PUSH_INVALIDATE_FLAG_ALL) != 0 {
                    return Err(WireCodecError::UnsupportedFlags(flags));
                }
                let invalidate_all = (flags & PUSH_INVALIDATE_FLAG_ALL) != 0;
                if tag_count > MAX_PUSH_INVALIDATE_TAGS {
                    return Err(WireCodecError::TooManyTags {
                        count: tag_count,
                        max: MAX_PUSH_INVALIDATE_TAGS,
                    });
                }
                if invalidate_all && tag_count > 0 {
                    return Err(WireCodecError::TagsWithInvalidateAll);
                }
                let server_epoch = r.read_u64()?;
                let seq = r.read_u64()?;
                debug_assert_eq!(r.pos(), PUSH_INVALIDATE_HEADER_SIZE);
                let raw = r.read_exact(tag_count * 8)?;
                r.finish()?;
                Ok(Self::Invalidate(PushInvalidateView {
                    server_epoch,
                    seq,
                    invalidate_all,
                    tags: TagSliceView { raw },
                }))
            }
        }
    }
}

fn encode_push_delta_into(
    op: PushOp,
    tags: &[Tag64],
    out: &mut Vec<u8>,
) -> Result<(), WireCodecError> {
    if tags.len() > MAX_PUSH_DELTA_TAGS {
        return Err(WireCodecError::TooManyTags {
            count: tags.len(),
            max: MAX_PUSH_DELTA_TAGS,
        });
    }
    out.clear();
    ByteWriter::with_buf(out, |w| {
        w.reserve(PUSH_DELTA_HEADER_SIZE + tags.len() * 8);
        w.write_u8(op as u8);
        w.write_u8(0);
        w.write_u16(tags.len() as u16);
        for &tag in tags {
            w.write_u64(tag.raw());
        }
    });
    Ok(())
}

/// Encodes `PushOp::Subscribe` (`<= 256` raw 8B LE `Tag64`s) into `out`.
pub fn encode_push_subscribe_into(tags: &[Tag64], out: &mut Vec<u8>) -> Result<(), WireCodecError> {
    encode_push_delta_into(PushOp::Subscribe, tags, out)
}

/// Encodes `PushOp::Unsubscribe` (`<= 256` raw 8B LE `Tag64`s) into `out`.
pub fn encode_push_unsubscribe_into(
    tags: &[Tag64],
    out: &mut Vec<u8>,
) -> Result<(), WireCodecError> {
    encode_push_delta_into(PushOp::Unsubscribe, tags, out)
}

/// Encodes `PushOp::Sync` (`<= 4096` raw 8B LE `Tag64`s + `(server_epoch, last_seq)`) into `out`.
pub fn encode_push_sync_into(
    server_epoch: u64,
    last_seq: u64,
    subscribe_all: bool,
    tags: &[Tag64],
    out: &mut Vec<u8>,
) -> Result<(), WireCodecError> {
    if tags.len() > MAX_PUSH_SYNC_TAGS {
        return Err(WireCodecError::TooManyTags {
            count: tags.len(),
            max: MAX_PUSH_SYNC_TAGS,
        });
    }
    let flags = if subscribe_all {
        PUSH_SYNC_FLAG_SUBSCRIBE_ALL
    } else {
        0
    };
    out.clear();
    ByteWriter::with_buf(out, |w| {
        w.reserve(PUSH_SYNC_HEADER_SIZE + tags.len() * 8);
        w.write_u8(PushOp::Sync as u8);
        w.write_u8(flags);
        w.write_u16(tags.len() as u16);
        w.write_u64(server_epoch);
        w.write_u64(last_seq);
        for &tag in tags {
            w.write_u64(tag.raw());
        }
    });
    Ok(())
}

/// Encodes `PushOp::Invalidate` (`<= 256` raw 8B LE `Tag64`s + `(server_epoch, seq)` +
/// `INVALIDATE_ALL`) into `out`.
pub fn encode_push_invalidate_into(
    server_epoch: u64,
    seq: u64,
    invalidate_all: bool,
    tags: &[Tag64],
    out: &mut Vec<u8>,
) -> Result<(), WireCodecError> {
    let eff_all = invalidate_all || tags.len() > MAX_PUSH_INVALIDATE_TAGS;
    let eff_tags: &[Tag64] = if eff_all { &[] } else { tags };
    let flags = if eff_all { PUSH_INVALIDATE_FLAG_ALL } else { 0 };
    out.clear();
    ByteWriter::with_buf(out, |w| {
        w.reserve(PUSH_INVALIDATE_HEADER_SIZE + eff_tags.len() * 8);
        w.write_u8(PushOp::Invalidate as u8);
        w.write_u8(flags);
        w.write_u16(eff_tags.len() as u16);
        w.write_u64(server_epoch);
        w.write_u64(seq);
        for &tag in eff_tags {
            w.write_u64(tag.raw());
        }
    });
    Ok(())
}

fn frame_payload_limited_into(
    channel: NveWireChannel,
    kind: NveWireKind,
    sequence: u32,
    payload: &[u8],
    max_payload_bytes: usize,
    out: &mut Vec<u8>,
) -> Result<(), NveWireError> {
    let limit = max_payload_bytes.min(nve_wire_core::MAX_WIRE_FRAME_BYTES);
    let payload_len = u32::try_from(payload.len()).map_err(|_| NveWireError::FrameTooLarge {
        len: payload.len(),
        max: limit,
    })?;
    if payload.len() > limit {
        return Err(NveWireError::FrameTooLarge {
            len: payload.len(),
            max: limit,
        });
    }
    let header = NveWireHeader {
        channel,
        kind,
        flags: NVE_WIRE_FLAG_XXH64,
        sequence,
        payload_len,
    };
    let total = NVE_WIRE_HEADER_SIZE + payload.len() + NVE_WIRE_TRAILER_SIZE;
    out.clear();
    out.reserve(total);
    out.extend_from_slice(&header.to_bytes());
    out.extend_from_slice(payload);
    let digest = nve_hash::xxh64(out, NVE_WIRE_XXH64_SEED);
    out.extend_from_slice(&digest.to_le_bytes());
    Ok(())
}

/// Wraps an already-encoded `RpcOp` payload into a complete `NveWireFrame` (`NveWireChannel::Rpc`,
/// `NveWireKind::Rpc`, `XXH64`) inside `out` with zero intermediate allocation.
pub fn frame_rpc_payload_into(
    sequence: u32,
    payload: &[u8],
    out: &mut Vec<u8>,
) -> Result<(), NveWireError> {
    frame_payload_limited_into(
        NveWireChannel::Rpc,
        NveWireKind::Rpc,
        sequence,
        payload,
        nve_wire_core::MAX_WIRE_FRAME_BYTES,
        out,
    )
}

/// Wraps an already-encoded `RpcOp` payload into an `NveWireFrame`, enforcing `max_payload_bytes`
/// (clamped to `MAX_WIRE_FRAME_BYTES`) before writing `out`.
pub fn frame_rpc_payload_limited_into(
    sequence: u32,
    payload: &[u8],
    max_payload_bytes: usize,
    out: &mut Vec<u8>,
) -> Result<(), NveWireError> {
    frame_payload_limited_into(
        NveWireChannel::Rpc,
        NveWireKind::Rpc,
        sequence,
        payload,
        max_payload_bytes,
        out,
    )
}

/// Wraps an already-encoded `PushOp` payload into a complete `NveWireFrame` (`NveWireChannel::Push`,
/// `NveWireKind::Push`, `XXH64`) inside `out` with zero intermediate allocation.
pub fn frame_push_payload_into(
    sequence: u32,
    payload: &[u8],
    out: &mut Vec<u8>,
) -> Result<(), NveWireError> {
    frame_payload_limited_into(
        NveWireChannel::Push,
        NveWireKind::Push,
        sequence,
        payload,
        nve_wire_core::MAX_WIRE_FRAME_BYTES,
        out,
    )
}

/// Convenience helper for wrapping an owned payload into an [`NveWireFrame`].
#[inline]
pub fn make_rpc_frame(sequence: u32, payload: Vec<u8>) -> NveWireFrame {
    NveWireFrame::new(NveWireKind::Rpc, sequence, payload).with_channel(NveWireChannel::Rpc)
}

/// Convenience helper for wrapping an owned push payload into an [`NveWireFrame`].
#[inline]
pub fn make_push_frame(sequence: u32, payload: Vec<u8>) -> NveWireFrame {
    NveWireFrame::new(NveWireKind::Push, sequence, payload).with_channel(NveWireChannel::Push)
}
