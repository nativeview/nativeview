//! Zero-allocation trailer-indexed batch reply buffer writer (`BatchReplyWriter`) and
//! validated views (`BatchReplyTable`, `OwnedBatchReplies`).

use core::mem::MaybeUninit;

use nativeview_codec::{ByteReader, ByteSink, CodecError, StackWriter};

use super::{
    BatchReadError, BatchReplyToken, NV_DIRECT_BATCH_MAX_BYTES, NV_DIRECT_BATCH_MAX_OPS,
};
use super::super::direct::NvModStatus;

#[inline]
fn read_le_u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Zero-allocation validated view over a trailer-indexed batch reply buffer.
#[derive(Debug, Clone, Copy)]
pub struct BatchReplyTable<'a> {
    bytes: &'a [u8],
    trailer_start: usize,
    reply_count: u32,
    batch_gen: u32,
}

impl<'a> BatchReplyTable<'a> {
    /// Creates an empty reply table bound to `batch_gen`.
    #[must_use]
    #[inline]
    pub const fn empty(batch_gen: u32) -> Self {
        Self {
            bytes: &[],
            trailer_start: 0,
            reply_count: 0,
            batch_gen,
        }
    }

    /// Validates `bytes` in a single zero-allocation pass, verifying
    /// `actual_reply_count == expected_replies`, strict `<= NV_DIRECT_BATCH_MAX_BYTES`,
    /// overflow-proof trailer math, and monotonic offsets.
    pub fn parse(
        bytes: &'a [u8],
        batch_gen: u32,
        expected_replies: u32,
    ) -> Result<Self, NvModStatus> {
        if bytes.len() > NV_DIRECT_BATCH_MAX_BYTES {
            return Err(NvModStatus::Codec);
        }
        if bytes.is_empty() {
            return if expected_replies == 0 {
                Ok(Self::empty(batch_gen))
            } else {
                Err(NvModStatus::Codec)
            };
        }
        if expected_replies == 0 || bytes.len() < 12 {
            return Err(NvModStatus::Codec);
        }
        let Some(reply_count) = read_le_u32_at(bytes, bytes.len() - 4) else {
            return Err(NvModStatus::Codec);
        };
        if reply_count == 0
            || reply_count > NV_DIRECT_BATCH_MAX_OPS
            || reply_count != expected_replies
        {
            return Err(NvModStatus::Codec);
        }
        let Some(trailer_bytes) = (reply_count as usize)
            .checked_add(2)
            .and_then(|n| n.checked_mul(4))
        else {
            return Err(NvModStatus::Codec);
        };
        if trailer_bytes > bytes.len() {
            return Err(NvModStatus::Codec);
        }
        let trailer_start = bytes.len() - trailer_bytes;
        let Some(first_off) = read_le_u32_at(bytes, trailer_start) else {
            return Err(NvModStatus::Codec);
        };
        if first_off != 0 {
            return Err(NvModStatus::Codec);
        }
        let mut prev = 0u32;
        for i in 0..(reply_count as usize) {
            let Some(next) = read_le_u32_at(bytes, trailer_start + (i + 1) * 4) else {
                return Err(NvModStatus::Codec);
            };
            let Some(min_next) = prev.checked_add(2) else {
                return Err(NvModStatus::Codec);
            };
            if next < min_next || (next as usize) > trailer_start {
                return Err(NvModStatus::Codec);
            }
            prev = next;
        }
        if (prev as usize) != trailer_start {
            return Err(NvModStatus::Codec);
        }
        Ok(Self {
            bytes,
            trailer_start,
            reply_count,
            batch_gen,
        })
    }

    /// Returns the number of encoded replies in this table.
    #[must_use]
    #[inline]
    pub const fn len(&self) -> u32 {
        self.reply_count
    }

    /// Returns `true` when this table contains zero replies.
    #[must_use]
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.reply_count == 0
    }

    /// Returns the batch generation tag bound to this reply table.
    #[must_use]
    #[inline]
    pub const fn batch_gen(&self) -> u32 {
        self.batch_gen
    }

    /// Returns the raw validated reply buffer slice including its offset trailer.
    #[must_use]
    #[inline]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Copies the validated reply buffer into an [`OwnedBatchReplies`] without re-validating.
    #[must_use]
    pub fn to_owned(&self) -> OwnedBatchReplies {
        OwnedBatchReplies {
            bytes: self.bytes.to_vec(),
            trailer_start: self.trailer_start,
            reply_count: self.reply_count,
            batch_gen: self.batch_gen,
        }
    }

    /// Decodes the typed reply addressed by `tok` in O(1), verifying `batch_gen`, bounds,
    /// `expected_opcode`, and exact consumption (`ByteReader::finish`).
    #[inline]
    pub fn read<T>(&self, tok: BatchReplyToken<T>) -> Result<T, BatchReadError> {
        if tok.batch_gen() != self.batch_gen {
            return Err(BatchReadError::WrongBatch);
        }
        if tok.reply_idx() >= self.reply_count {
            return Err(BatchReadError::Codec);
        }
        let idx = tok.reply_idx() as usize;
        let start = read_le_u32_at(self.bytes, self.trailer_start + idx * 4)
            .ok_or(BatchReadError::Codec)? as usize;
        let end = read_le_u32_at(self.bytes, self.trailer_start + (idx + 1) * 4)
            .ok_or(BatchReadError::Codec)? as usize;
        let slot = self.bytes.get(start..end).ok_or(BatchReadError::Codec)?;
        let mut r = ByteReader::new(slot);
        let opcode = r.read_u16().map_err(|_| BatchReadError::Codec)?;
        if opcode != tok.expected_opcode() {
            return Err(BatchReadError::Codec);
        }
        let val = tok.decode_payload(&mut r).map_err(|_| BatchReadError::Codec)?;
        r.finish().map_err(|_| BatchReadError::Codec)?;
        Ok(val)
    }
}

/// Owned, validated trailer-indexed batch reply buffer returned by `submit_batch`.
#[derive(Debug, Clone)]
pub struct OwnedBatchReplies {
    bytes: Vec<u8>,
    trailer_start: usize,
    reply_count: u32,
    batch_gen: u32,
}

impl OwnedBatchReplies {
    /// Creates an empty owned reply buffer bound to `batch_gen`.
    #[must_use]
    #[inline]
    pub const fn empty(batch_gen: u32) -> Self {
        Self {
            bytes: Vec::new(),
            trailer_start: 0,
            reply_count: 0,
            batch_gen,
        }
    }

    /// Validates `bytes` and wraps it as an [`OwnedBatchReplies`].
    pub fn from_bytes(
        bytes: Vec<u8>,
        batch_gen: u32,
        expected_replies: u32,
    ) -> Result<Self, NvModStatus> {
        let parsed = BatchReplyTable::parse(&bytes, batch_gen, expected_replies)?;
        let trailer_start = parsed.trailer_start;
        let reply_count = parsed.reply_count;
        Ok(Self {
            bytes,
            trailer_start,
            reply_count,
            batch_gen,
        })
    }

    /// Borrows this owned reply buffer as a zero-copy [`BatchReplyTable`].
    #[must_use]
    #[inline]
    pub fn as_table(&self) -> BatchReplyTable<'_> {
        BatchReplyTable {
            bytes: &self.bytes,
            trailer_start: self.trailer_start,
            reply_count: self.reply_count,
            batch_gen: self.batch_gen,
        }
    }

    /// Decodes the typed reply addressed by `tok` in O(1).
    #[inline]
    pub fn read<T>(&self, tok: BatchReplyToken<T>) -> Result<T, BatchReadError> {
        self.as_table().read(tok)
    }

    /// Returns the number of encoded replies.
    #[must_use]
    #[inline]
    pub const fn len(&self) -> u32 {
        self.reply_count
    }

    /// Returns `true` when zero replies are stored.
    #[must_use]
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.reply_count == 0
    }

    /// Returns the batch generation tag bound to this reply buffer.
    #[must_use]
    #[inline]
    pub const fn batch_gen(&self) -> u32 {
        self.batch_gen
    }
}

const INLINE_REPLY_OFFSET_CAP: usize = 64;

// Intentionally stack-first (`SmallVec`-style): keeps <= 64 reply offsets inline with 0 heap allocs.
#[allow(clippy::large_enum_variant)]
enum ReplyOffsetBuf {
    Inline {
        slots: [MaybeUninit<u32>; INLINE_REPLY_OFFSET_CAP],
        count: usize,
    },
    Heap(Vec<u32>),
}

impl ReplyOffsetBuf {
    #[inline]
    fn new() -> Self {
        Self::Inline {
            slots: [const { MaybeUninit::uninit() }; INLINE_REPLY_OFFSET_CAP],
            count: 0,
        }
    }

    #[inline]
    fn len(&self) -> usize {
        match self {
            Self::Inline { count, .. } => *count,
            Self::Heap(v) => v.len(),
        }
    }

    #[inline]
    fn push(&mut self, off: u32) {
        match self {
            Self::Inline { slots, count } if *count < INLINE_REPLY_OFFSET_CAP => {
                slots[*count].write(off);
                *count += 1;
            }
            Self::Heap(v) => v.push(off),
            _ => self.spill_and_push(off),
        }
    }

    #[cold]
    #[inline(never)]
    fn spill_and_push(&mut self, off: u32) {
        let mut vec = Vec::with_capacity(INLINE_REPLY_OFFSET_CAP * 2);
        if let Self::Inline { slots, count } = self {
            for slot in &slots[..*count] {
                // SAFETY: `slots[..*count]` were initialized sequentially by `push`.
                vec.push(unsafe { slot.assume_init() });
            }
        }
        vec.push(off);
        *self = Self::Heap(vec);
    }

    #[inline]
    fn as_slice(&self) -> &[u32] {
        match self {
            Self::Inline { slots, count } => {
                // SAFETY: `slots[..*count]` were initialized sequentially by `push`; `MaybeUninit<u32>` has identical layout to `u32`.
                unsafe { core::slice::from_raw_parts(slots.as_ptr().cast::<u32>(), *count) }
            }
            Self::Heap(v) => v.as_slice(),
        }
    }
}

/// Single-pass stack-first batch reply encoder storing up to 64 reply offsets inline in
/// `[MaybeUninit<u32>; 64]` (zero stack zero-init, zero heap allocs on fast path).
pub struct BatchReplyWriter<'a> {
    writer: StackWriter<'a>,
    offsets: ReplyOffsetBuf,
    finished: bool,
    failed: bool,
}

impl<'a> BatchReplyWriter<'a> {
    /// Creates a new reply writer backed initially by `stack_buf` (spills to heap if needed).
    #[must_use]
    #[inline]
    pub fn new(stack_buf: &'a mut [u8]) -> Self {
        Self {
            writer: StackWriter::new(stack_buf),
            offsets: ReplyOffsetBuf::new(),
            finished: false,
            failed: false,
        }
    }

    /// Returns the number of replies written so far.
    #[must_use]
    #[inline]
    pub fn reply_count(&self) -> usize {
        self.offsets.len()
    }

    #[inline]
    fn push_offset(&mut self, off: u32) -> Result<(), CodecError> {
        let count = self.offsets.len();
        if count >= NV_DIRECT_BATCH_MAX_OPS as usize {
            return Err(CodecError::LenOverflow {
                len: count + 1,
                max: NV_DIRECT_BATCH_MAX_OPS as usize,
            });
        }
        self.offsets.push(off);
        Ok(())
    }

    /// Appends one `[opcode: u16, ok_payload...]` reply and records its start offset.
    /// Latches `failed = true` on any error so subsequent calls never produce a corrupt slice.
    #[inline]
    pub fn write_reply(
        &mut self,
        opcode: u16,
        encode: impl FnOnce(&mut StackWriter<'a>) -> Result<(), CodecError>,
    ) -> Result<(), CodecError> {
        if self.finished || self.failed {
            return Err(CodecError::BadVersion(0));
        }
        let res = (|| -> Result<(), CodecError> {
            let start = self.writer.len();
            if start > NV_DIRECT_BATCH_MAX_BYTES {
                return Err(CodecError::LenOverflow {
                    len: start,
                    max: NV_DIRECT_BATCH_MAX_BYTES,
                });
            }
            self.push_offset(start as u32)?;
            self.writer.put_u16(opcode)?;
            encode(&mut self.writer)?;
            let end = self.writer.len();
            if end > NV_DIRECT_BATCH_MAX_BYTES {
                return Err(CodecError::LenOverflow {
                    len: end,
                    max: NV_DIRECT_BATCH_MAX_BYTES,
                });
            }
            Ok(())
        })();
        if res.is_err() {
            self.failed = true;
        }
        res
    }

    /// Appends the trailer (`[off_0..off_{R-1}, end_off, reply_count]`) if `reply_count > 0`
    /// and returns the finalized slice. Latches `failed = true` before `finished = true` on error.
    #[inline]
    pub fn finish(&mut self) -> Result<&[u8], CodecError> {
        if self.failed {
            return Err(CodecError::BadVersion(0));
        }
        if !self.finished {
            let count = self.reply_count();
            if count > 0 {
                let res = (|| -> Result<(), CodecError> {
                    let trailer_start = self.writer.len();
                    let trailer_bytes = (count + 2) * 4;
                    let total = trailer_start
                        .checked_add(trailer_bytes)
                        .ok_or(CodecError::LenOverflow {
                            len: usize::MAX,
                            max: NV_DIRECT_BATCH_MAX_BYTES,
                        })?;
                    if total > NV_DIRECT_BATCH_MAX_BYTES {
                        return Err(CodecError::LenOverflow {
                            len: total,
                            max: NV_DIRECT_BATCH_MAX_BYTES,
                        });
                    }
                    for &off in self.offsets.as_slice() {
                        self.writer.put_u32(off)?;
                    }
                    self.writer.put_u32(trailer_start as u32)?;
                    self.writer.put_u32(count as u32)?;
                    Ok(())
                })();
                if let Err(err) = res {
                    self.failed = true;
                    return Err(err);
                }
            }
            self.finished = true;
        }
        Ok(self.writer.as_slice())
    }
}
