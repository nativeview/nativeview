//! Sans-I/O little-endian binary sub-protocols for `NvWireChannel::Rpc` and
//! `NvWireChannel::Push`, with zero-allocation borrowed views (`RpcCallView`, `RpcReplyView`,
//! `PushInvalidateView`) and strict pre-allocation bounds.
//!
//! Compiles with `--no-default-features` on native, `wasm32-unknown-unknown`, and `wasm32-wasip2`.

mod calls;
mod push;

use core::fmt;

use nativeview_codec::{ByteReader, CodecError, NvCodec};
use nativeview_rpc::{Tag64, MAX_INVALIDATE_HEADER_TAGS};
use nativeview_wire_core::{
    NvWireChannel, NvWireError, NvWireFrame, NvWireHeader, NvWireKind, NV_WIRE_FLAG_XXH64,
    NV_WIRE_HEADER_SIZE, NV_WIRE_TRAILER_SIZE, NV_WIRE_XXH64_SEED,
};

pub use calls::{
    encode_rpc_call_into, encode_rpc_cancel, encode_rpc_cancel_into, encode_rpc_reply_into,
    HeaderIter, RpcCallView, RpcMessageView, RpcReplyView,
};
pub use push::{
    encode_push_invalidate_into, encode_push_subscribe_into, encode_push_sync_into,
    encode_push_unsubscribe_into, PushInvalidateView, PushMessageView, PushSyncView,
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

/// Opcode discriminator for `NvWireChannel::Rpc` payloads.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvCodec)]
pub enum RpcOp {
    /// Client-to-server procedure invocation.
    Call = 1,
    /// Server-to-client procedure response.
    Reply = 2,
    /// Client-to-server cancellation of an in-flight call.
    Cancel = 3,
}

/// Opcode discriminator for `NvWireChannel::Push` payloads.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvCodec)]
pub enum PushOp {
    /// Incremental client tag subscription delta.
    Subscribe = 1,
    /// Incremental client tag unsubscription delta.
    Unsubscribe = 2,
    /// Full client tag-set + watermark sync sent on connect/reconnect.
    Sync = 3,
    /// Server-to-client tag invalidation push or baseline watermark.
    Invalidate = 4,
}

/// Errors returned by `codec` encoding and decoding routines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireCodecError {
    /// Underlying binary reader/writer error.
    Codec(CodecError),
    /// Unrecognized `RpcOp` byte discriminant.
    UnknownRpcOp(u8),
    /// Unrecognized `PushOp` byte discriminant.
    UnknownPushOp(u8),
    /// Unrecognized `ReplyKind` byte discriminant.
    UnknownReplyKind(u8),
    /// Unknown or forbidden flags bits set in header.
    UnsupportedFlags(u8),
    /// Reserved v2 `HAS_MORE_CHUNKS` flag set in v1 reply.
    UnsupportedChunkedReply,
    /// Non-zero reserved header bytes.
    NonZeroReserved(u16),
    /// Call metadata header count exceeded [`MAX_RPC_CALL_HEADERS`].
    TooManyHeaders {
        /// Observed header count.
        count: usize,
        /// Configured ceiling.
        max: usize,
    },
    /// Call metadata header had an empty name.
    EmptyHeaderName,
    /// Call metadata header name exceeded [`MAX_RPC_HEADER_NAME_BYTES`].
    HeaderNameTooLong {
        /// Observed byte length.
        len: usize,
        /// Configured ceiling.
        max: usize,
    },
    /// Call metadata header value exceeded [`MAX_RPC_HEADER_VALUE_BYTES`].
    HeaderValueTooLong {
        /// Observed byte length.
        len: usize,
        /// Configured ceiling.
        max: usize,
    },
    /// Tag count exceeded the operation's wire ceiling.
    TooManyTags {
        /// Observed tag count.
        count: usize,
        /// Configured ceiling.
        max: usize,
    },
    /// Explicit tags were supplied alongside the `INVALIDATE_ALL` flag.
    TagsWithInvalidateAll,
    /// Payload body length exceeded the configured maximum.
    BodyTooLarge {
        /// Observed body length in bytes.
        len: usize,
        /// Configured ceiling in bytes.
        max: usize,
    },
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
    pub(super) raw: &'a [u8],
}

impl<'a> TagSliceView<'a> {
    /// Returns the number of 8-byte [`Tag64`] entries in this view.
    #[inline]
    pub const fn len(&self) -> usize {
        self.raw.len() / 8
    }

    /// Returns `true` when this tag slice contains zero tags.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }

    /// Returns a zero-allocation iterator yielding each decoded [`Tag64`].
    #[inline]
    pub fn tags(&self) -> TagIter<'a> {
        TagIter::new(self.raw)
    }

    /// Clears `out` and copies all decoded [`Tag64`] entries into it.
    #[inline]
    pub fn copy_into(&self, out: &mut Vec<Tag64>) {
        out.clear();
        out.extend(self.tags());
    }
}

fn frame_payload_limited_into(
    channel: NvWireChannel,
    kind: NvWireKind,
    sequence: u32,
    payload: &[u8],
    max_payload_bytes: usize,
    out: &mut Vec<u8>,
) -> Result<(), NvWireError> {
    let limit = max_payload_bytes.min(nativeview_wire_core::MAX_WIRE_FRAME_BYTES);
    let payload_len = u32::try_from(payload.len()).map_err(|_| NvWireError::FrameTooLarge {
        len: payload.len(),
        max: limit,
    })?;
    if payload.len() > limit {
        return Err(NvWireError::FrameTooLarge {
            len: payload.len(),
            max: limit,
        });
    }
    let header = NvWireHeader {
        channel,
        kind,
        flags: NV_WIRE_FLAG_XXH64,
        sequence,
        payload_len: nativeview_wire_core::ByteLen(payload_len),
    };
    let total = NV_WIRE_HEADER_SIZE + payload.len() + NV_WIRE_TRAILER_SIZE;
    out.clear();
    out.reserve(total);
    out.extend_from_slice(&header.to_bytes());
    out.extend_from_slice(payload);
    let digest = nativeview_hash::xxh64(out, NV_WIRE_XXH64_SEED);
    out.extend_from_slice(&digest.to_le_bytes());
    Ok(())
}

/// Wraps an already-encoded `RpcOp` payload into a complete `NvWireFrame` (`NvWireChannel::Rpc`,
/// `NvWireKind::Rpc`, `XXH64`) inside `out` with zero intermediate allocation.
pub fn frame_rpc_payload_into(
    sequence: u32,
    payload: &[u8],
    out: &mut Vec<u8>,
) -> Result<(), NvWireError> {
    frame_payload_limited_into(
        NvWireChannel::Rpc,
        NvWireKind::Rpc,
        sequence,
        payload,
        nativeview_wire_core::MAX_WIRE_FRAME_BYTES,
        out,
    )
}

/// Wraps an already-encoded `RpcOp` payload into an `NvWireFrame`, enforcing `max_payload_bytes`
/// (clamped to `MAX_WIRE_FRAME_BYTES`) before writing `out`.
pub fn frame_rpc_payload_limited_into(
    sequence: u32,
    payload: &[u8],
    max_payload_bytes: usize,
    out: &mut Vec<u8>,
) -> Result<(), NvWireError> {
    frame_payload_limited_into(
        NvWireChannel::Rpc,
        NvWireKind::Rpc,
        sequence,
        payload,
        max_payload_bytes,
        out,
    )
}

/// Wraps an already-encoded `PushOp` payload into a complete `NvWireFrame` (`NvWireChannel::Push`,
/// `NvWireKind::Push`, `XXH64`) inside `out` with zero intermediate allocation.
pub fn frame_push_payload_into(
    sequence: u32,
    payload: &[u8],
    out: &mut Vec<u8>,
) -> Result<(), NvWireError> {
    frame_payload_limited_into(
        NvWireChannel::Push,
        NvWireKind::Push,
        sequence,
        payload,
        nativeview_wire_core::MAX_WIRE_FRAME_BYTES,
        out,
    )
}

/// Convenience helper for wrapping an owned payload into an [`NvWireFrame`].
#[inline]
pub fn make_rpc_frame(sequence: u32, payload: Vec<u8>) -> NvWireFrame {
    NvWireFrame::new(NvWireKind::Rpc, sequence, payload).with_channel(NvWireChannel::Rpc)
}

/// Convenience helper for wrapping an owned push payload into an [`NvWireFrame`].
#[inline]
pub fn make_push_frame(sequence: u32, payload: Vec<u8>) -> NvWireFrame {
    NvWireFrame::new(NvWireKind::Push, sequence, payload).with_channel(NvWireChannel::Push)
}
