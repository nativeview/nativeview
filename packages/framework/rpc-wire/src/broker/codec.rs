//! Zero-copy binary `NVIB` v1 horizontal pub/sub invalidation packet codec (`wasm32`-clean).
//!
//! Wire layout (24-byte header + `tag_count * 8` little-endian `Tag64` values):
//! ```text
//! [0..4]   magic          = b"NVIB"
//! [4]      version        = 1
//! [5]      flags          = bit 0: INVALIDATE_ALL (bits 1..7 reserved, must be 0)
//! [6..8]   tag_count      = u16 LE (0..=MAX_PUSH_INVALIDATE_TAGS; must be 0 if INVALIDATE_ALL)
//! [8..16]  origin_node_id = u64 LE (non-zero hub/node identity for self-echo suppression)
//! [16..24] origin_seq     = u64 LE (originating hub's monotonic invalidation sequence)
//! [24..]   tags           = [u64 LE; tag_count]
//! ```

use nativeview_codec::{ByteReader, CodecError};
use nativeview_rpc::Tag64;

use crate::codec::{TagIter, WireCodecError, MAX_PUSH_INVALIDATE_TAGS};

/// Four-byte magic header identifying an `NVIB` horizontal invalidation broker packet.
pub const NVIB_MAGIC: [u8; 4] = *b"NVIB";

/// Current `NVIB` wire protocol version.
pub const NVIB_VERSION: u8 = 1;

/// Fixed `NVIB` v1 header size in bytes.
pub const NVIB_HEADER_SIZE: usize = 24;

/// Flag indicating a wildcard (`*`) invalidation across all subscribed peers.
pub const NVIB_FLAG_INVALIDATE_ALL: u8 = 1 << 0;

/// Maximum encoded size of a single `NVIB` v1 packet (`24 + 1024 * 8 = 8,216` bytes).
pub const MAX_BROKER_FRAME_BYTES: usize = NVIB_HEADER_SIZE + MAX_PUSH_INVALIDATE_TAGS * 8;

/// Stack buffer capacity used by [`with_encoded_broker_event`] (covers up to 29 tags with 0 allocs).
const STACK_ENCODE_CAP: usize = 256;

/// Zero-allocation borrowed view of a validated `NVIB` v1 horizontal invalidation packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrokerEventView<'a> {
    /// Non-zero originating node/hub identity (`server_epoch`) for self-echo suppression.
    pub origin_node_id: u64,
    /// Monotonic invalidation sequence number on the originating node.
    pub origin_seq: u64,
    /// `true` when this packet invalidates all queries (`*`).
    pub invalidate_all: bool,
    tags_le: &'a [u8],
}

impl<'a> BrokerEventView<'a> {
    /// Decodes and strictly validates an `NVIB` v1 packet from `bytes` without allocating.
    pub fn decode(bytes: &'a [u8]) -> Result<Self, WireCodecError> {
        let mut r = ByteReader::new(bytes);
        r.expect_magic(&NVIB_MAGIC)?;
        let version = r.read_u8()?;
        if version != NVIB_VERSION {
            return Err(WireCodecError::Codec(CodecError::BadVersion(u32::from(
                version,
            ))));
        }
        let flags = r.read_u8()?;
        if (flags & !NVIB_FLAG_INVALIDATE_ALL) != 0 {
            return Err(WireCodecError::UnsupportedFlags(flags));
        }
        let invalidate_all = (flags & NVIB_FLAG_INVALIDATE_ALL) != 0;
        let tag_count = usize::from(r.read_u16()?);
        let origin_node_id = r.read_u64()?;
        let origin_seq = r.read_u64()?;

        if origin_node_id == 0 {
            return Err(WireCodecError::Codec(CodecError::BadEnum {
                ty: "origin_node_id",
                raw: 0,
            }));
        }
        if tag_count > MAX_PUSH_INVALIDATE_TAGS {
            return Err(WireCodecError::TooManyTags {
                count: tag_count,
                max: MAX_PUSH_INVALIDATE_TAGS,
            });
        }
        if invalidate_all && tag_count != 0 {
            return Err(WireCodecError::TagsWithInvalidateAll);
        }
        if !invalidate_all && tag_count == 0 {
            return Err(WireCodecError::Codec(CodecError::Truncated {
                needed: 8,
                remaining: 0,
            }));
        }

        let tags_le = r.read_exact(tag_count * 8)?;
        r.finish()?;

        Ok(Self {
            origin_node_id,
            origin_seq,
            invalidate_all,
            tags_le,
        })
    }

    /// Number of [`Tag64`] entries carried by this event (`0` for wildcard invalidations).
    #[inline]
    pub fn tag_count(&self) -> usize {
        self.tags_le.len() / 8
    }

    /// Zero-allocation iterator over the event's [`Tag64`] values.
    #[inline]
    pub fn tags(&self) -> TagIter<'a> {
        TagIter::new(self.tags_le)
    }

    /// Copies the event's [`Tag64`] values into `out` (clearing `out` first).
    #[inline]
    pub fn copy_tags_into(&self, out: &mut Vec<Tag64>) {
        out.clear();
        out.reserve(self.tag_count());
        out.extend(self.tags());
    }
}

fn write_header(
    dst: &mut [u8],
    origin_node_id: u64,
    origin_seq: u64,
    invalidate_all: bool,
    tag_count: u16,
) {
    dst[0..4].copy_from_slice(&NVIB_MAGIC);
    dst[4] = NVIB_VERSION;
    dst[5] = if invalidate_all {
        NVIB_FLAG_INVALIDATE_ALL
    } else {
        0
    };
    dst[6..8].copy_from_slice(&tag_count.to_le_bytes());
    dst[8..16].copy_from_slice(&origin_node_id.to_le_bytes());
    dst[16..24].copy_from_slice(&origin_seq.to_le_bytes());
}

fn validate_encode_inputs(
    origin_node_id: u64,
    invalidate_all: bool,
    tags: &[Tag64],
) -> Result<bool, WireCodecError> {
    if origin_node_id == 0 {
        return Err(WireCodecError::Codec(CodecError::BadEnum {
            ty: "origin_node_id",
            raw: 0,
        }));
    }
    let eff_all = invalidate_all || tags.len() > MAX_PUSH_INVALIDATE_TAGS;
    if !eff_all && tags.is_empty() {
        return Err(WireCodecError::Codec(CodecError::Truncated {
            needed: 8,
            remaining: 0,
        }));
    }
    Ok(eff_all)
}

/// Encodes an `NVIB` v1 packet into `out` (clearing `out` first).
///
/// Automatically degrades `tags.len() > MAX_PUSH_INVALIDATE_TAGS` to `INVALIDATE_ALL` so
/// horizontal brokers never drop large invalidation bursts silently.
pub fn encode_broker_event_into(
    origin_node_id: u64,
    origin_seq: u64,
    invalidate_all: bool,
    tags: &[Tag64],
    out: &mut Vec<u8>,
) -> Result<(), WireCodecError> {
    let eff_all = validate_encode_inputs(origin_node_id, invalidate_all, tags)?;
    let eff_tags: &[Tag64] = if eff_all { &[] } else { tags };
    let total = NVIB_HEADER_SIZE + eff_tags.len() * 8;
    out.clear();
    out.resize(total, 0);
    write_header(
        out,
        origin_node_id,
        origin_seq,
        eff_all,
        eff_tags.len() as u16,
    );
    for (idx, tag) in eff_tags.iter().enumerate() {
        let off = NVIB_HEADER_SIZE + idx * 8;
        out[off..off + 8].copy_from_slice(&tag.0.to_le_bytes());
    }
    Ok(())
}

/// Encodes an `NVIB` v1 packet into a 256-byte stack buffer (0 heap allocations for `<= 29` tags)
/// and passes the encoded slice to `f`, spilling to a `Vec<u8>` only for larger tag batches.
pub fn with_encoded_broker_event<R>(
    origin_node_id: u64,
    origin_seq: u64,
    invalidate_all: bool,
    tags: &[Tag64],
    f: impl FnOnce(&[u8]) -> R,
) -> Result<R, WireCodecError> {
    let eff_all = validate_encode_inputs(origin_node_id, invalidate_all, tags)?;
    let eff_tags: &[Tag64] = if eff_all { &[] } else { tags };
    let total = NVIB_HEADER_SIZE + eff_tags.len() * 8;
    if total <= STACK_ENCODE_CAP {
        let mut stack = [0u8; STACK_ENCODE_CAP];
        write_header(
            &mut stack,
            origin_node_id,
            origin_seq,
            eff_all,
            eff_tags.len() as u16,
        );
        for (idx, tag) in eff_tags.iter().enumerate() {
            let off = NVIB_HEADER_SIZE + idx * 8;
            stack[off..off + 8].copy_from_slice(&tag.0.to_le_bytes());
        }
        return Ok(f(&stack[..total]));
    }
    let mut heap = Vec::with_capacity(total);
    encode_broker_event_into(origin_node_id, origin_seq, eff_all, eff_tags, &mut heap)?;
    Ok(f(&heap))
}
