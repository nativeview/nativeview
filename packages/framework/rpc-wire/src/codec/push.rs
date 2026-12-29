//! Zero-allocation `NvWireChannel::Push` subscription, sync, and invalidation codecs.

use nativeview_codec::{ByteReader, ByteWriter};
use nativeview_rpc::Tag64;

use super::{
    PushOp, TagIter, TagSliceView, WireCodecError, MAX_PUSH_DELTA_TAGS, MAX_PUSH_INVALIDATE_TAGS,
    MAX_PUSH_SYNC_TAGS, PUSH_DELTA_HEADER_SIZE, PUSH_INVALIDATE_FLAG_ALL,
    PUSH_INVALIDATE_HEADER_SIZE, PUSH_SYNC_FLAG_SUBSCRIBE_ALL, PUSH_SYNC_HEADER_SIZE,
};

/// Zero-copy borrowed view of one decoded `PushOp::Sync` payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PushSyncView<'a> {
    /// `true` when the peer requests wildcard subscription to all published invalidations.
    pub subscribe_all: bool,
    /// Last server epoch observed by the peer (`0` on initial connect).
    pub server_epoch: u64,
    /// Last monotonic invalidation sequence observed by the peer.
    pub last_seq: u64,
    /// Complete active tag set subscribed by the peer.
    pub tags: TagSliceView<'a>,
}

/// Zero-copy borrowed view of one decoded `PushOp::Invalidate` payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PushInvalidateView<'a> {
    /// Server hub epoch identifying the sequence space of `seq`.
    pub server_epoch: u64,
    /// Monotonic invalidation sequence number within `server_epoch`.
    pub seq: u64,
    /// `true` when clients must invalidate all cached queries (fail-closed wildcard).
    pub invalidate_all: bool,
    /// Explicit invalidated tags (empty when `invalidate_all` is `true`).
    pub tags: TagSliceView<'a>,
}

impl<'a> PushInvalidateView<'a> {
    /// Returns the number of explicit invalidated tags carried in this message.
    #[inline]
    pub const fn tag_count(&self) -> usize {
        self.tags.len()
    }

    /// Returns a zero-allocation iterator over the explicit invalidated [`Tag64`]s.
    #[inline]
    pub fn tags(&self) -> TagIter<'a> {
        self.tags.tags()
    }

    /// Clears `out` and copies all explicit invalidated tags into it.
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

/// Zero-copy decoded message from `NvWireChannel::Push`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushMessageView<'a> {
    /// Incremental tag subscriptions added by the peer.
    Subscribe(TagSliceView<'a>),
    /// Incremental tag subscriptions removed by the peer.
    Unsubscribe(TagSliceView<'a>),
    /// Full tag-set + catch-up watermark synchronization from the peer.
    Sync(PushSyncView<'a>),
    /// Server-to-client invalidation push or baseline watermark.
    Invalidate(PushInvalidateView<'a>),
}

impl<'a> PushMessageView<'a> {
    /// Decodes a validated `NvWireChannel::Push` payload with zero heap allocations.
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
