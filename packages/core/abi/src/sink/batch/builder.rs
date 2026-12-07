//! Generic stack-first `#[batchable]` command-buffer builder ([`DirectBatchBuf`]) and zero-copy
//! streaming decoder ([`BatchOpDecode`], [`DirectBatchIter`]) lifted out of generated batch code.

use core::marker::PhantomData;

use nativeview_codec::{try_write_fixed, ByteReader, ByteSink, CodecError, SliceWriter, StackWriter};

use super::{
    next_batch_gen, read_batch_header, write_batch_header, BatchError, BatchReplyToken,
    NV_DIRECT_BATCH_HEADER_SIZE, NV_DIRECT_BATCH_MAX_BYTES, NV_DIRECT_BATCH_MAX_OPS,
    NV_DIRECT_BATCH_NO_OP_INDEX,
};
use super::call::set_current_batch_op;
use super::replies::BatchReplyWriter;
use super::super::direct::NvModStatus;

/// Stack-first, reusable `#[batchable]` command-buffer builder parameterized by `SCHEMA_HASH`.
///
/// Generated `<Name>Batch<'a>` types wrap this as a thin newtype, keeping zero heap allocations on
/// the stack fast path (`new_in`) and on reused heap buffers (`reset`).
pub struct DirectBatchBuf<'a, const SCHEMA_HASH: u64> {
    writer: StackWriter<'a>,
    op_count: u32,
    reply_count: u32,
    batch_gen: u32,
    encode_err: Option<NvModStatus>,
}

impl<const SCHEMA_HASH: u64> Default for DirectBatchBuf<'static, SCHEMA_HASH> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<const SCHEMA_HASH: u64> DirectBatchBuf<'static, SCHEMA_HASH> {
    /// Creates a heap-backed command-buffer builder with default initial capacity.
    #[must_use]
    #[inline]
    pub fn new() -> Self {
        Self::with_capacity(256)
    }

    /// Creates a heap-backed command-buffer builder pre-allocated for at least `cap` bytes.
    #[must_use]
    #[inline]
    pub fn with_capacity(cap: usize) -> Self {
        let mut writer = StackWriter::with_capacity(cap.max(NV_DIRECT_BATCH_HEADER_SIZE));
        let encode_err = write_batch_header(&mut writer, 0, SCHEMA_HASH)
            .err()
            .map(|_| NvModStatus::Codec);
        Self {
            writer,
            op_count: 0,
            reply_count: 0,
            batch_gen: next_batch_gen(),
            encode_err,
        }
    }
}

impl<'a, const SCHEMA_HASH: u64> DirectBatchBuf<'a, SCHEMA_HASH> {
    /// Constructs a zero-allocation stack-backed batch inside `stack_buf` (spills automatically if exceeded).
    #[must_use]
    #[inline]
    pub fn new_in(stack_buf: &'a mut [u8]) -> Self {
        let mut writer = StackWriter::new(stack_buf);
        let encode_err = write_batch_header(&mut writer, 0, SCHEMA_HASH)
            .err()
            .map(|_| NvModStatus::Codec);
        Self {
            writer,
            op_count: 0,
            reply_count: 0,
            batch_gen: next_batch_gen(),
            encode_err,
        }
    }

    /// Resets recorded operations while retaining heap capacity and advancing `batch_gen`.
    #[inline]
    pub fn reset(&mut self) {
        self.writer.reset();
        self.op_count = 0;
        self.reply_count = 0;
        self.batch_gen = next_batch_gen();
        self.encode_err = write_batch_header(&mut self.writer, 0, SCHEMA_HASH)
            .err()
            .map(|_| NvModStatus::Codec);
    }

    /// Returns the number of operations appended to this batch.
    #[must_use]
    #[inline]
    pub const fn op_count(&self) -> u32 {
        self.op_count
    }

    /// Returns the number of reply-bearing operations appended to this batch.
    #[must_use]
    #[inline]
    pub const fn expected_replies(&self) -> u32 {
        self.reply_count
    }

    /// Returns `true` when zero operations have been appended and no encoding error occurred.
    #[must_use]
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.op_count == 0 && self.encode_err.is_none()
    }

    /// Returns the unique batch generation tag stamped into issued [`BatchReplyToken`]s.
    #[must_use]
    #[inline]
    pub const fn batch_gen(&self) -> u32 {
        self.batch_gen
    }

    /// Returns the framed command-buffer bytes (or `&[]` when empty), failing if any append overflowed.
    #[inline]
    pub fn as_bytes(&self) -> Result<&[u8], NvModStatus> {
        if let Some(err) = self.encode_err {
            return Err(err);
        }
        if self.op_count == 0 {
            return Ok(&[]);
        }
        Ok(self.writer.as_slice())
    }

    #[inline]
    fn record_op(
        &mut self,
        is_reply: bool,
        encode: impl FnOnce(&mut StackWriter<'_>) -> Result<(), CodecError>,
    ) {
        if self.encode_err.is_some() {
            return;
        }
        if self.op_count >= NV_DIRECT_BATCH_MAX_OPS {
            self.encode_err = Some(NvModStatus::Codec);
            return;
        }
        if encode(&mut self.writer).is_err() || self.writer.len() > NV_DIRECT_BATCH_MAX_BYTES {
            self.encode_err = Some(NvModStatus::Codec);
            return;
        }
        self.op_count += 1;
        if is_reply {
            self.reply_count += 1;
        }
        if self.writer.patch_u32(4, self.op_count).is_err() {
            self.encode_err = Some(NvModStatus::Codec);
        }
    }

    /// Appends one void operation encoded directly into the underlying [`StackWriter`].
    #[inline]
    pub fn push_void_op(&mut self, encode: impl FnOnce(&mut StackWriter<'_>) -> Result<(), CodecError>) {
        self.record_op(false, encode);
    }

    /// Appends one fixed-size (`<= 64 B`) void operation via a single stack copy into [`StackWriter`].
    #[inline]
    pub fn push_fixed_void_op<const N: usize>(
        &mut self,
        encode: impl FnOnce(&mut SliceWriter<'_>) -> Result<(), CodecError>,
    ) {
        self.record_op(false, |w| try_write_fixed::<N>(encode).and_then(|b| w.put_raw(&b)));
    }

    /// Appends one reply-bearing operation and returns its typed [`BatchReplyToken`].
    #[inline]
    pub fn push_reply_op<T>(
        &mut self,
        opcode: u16,
        decode: fn(&mut ByteReader<'_>) -> Result<T, CodecError>,
        encode: impl FnOnce(&mut StackWriter<'_>) -> Result<(), CodecError>,
    ) -> BatchReplyToken<T> {
        let ridx = self.reply_count;
        self.record_op(true, encode);
        BatchReplyToken::new(ridx, self.batch_gen, opcode, decode)
    }

    /// Appends one fixed-size (`<= 64 B`) reply-bearing operation and returns its typed [`BatchReplyToken`].
    #[inline]
    pub fn push_fixed_reply_op<const N: usize, T>(
        &mut self,
        opcode: u16,
        decode: fn(&mut ByteReader<'_>) -> Result<T, CodecError>,
        encode: impl FnOnce(&mut SliceWriter<'_>) -> Result<(), CodecError>,
    ) -> BatchReplyToken<T> {
        let ridx = self.reply_count;
        self.record_op(true, |w| try_write_fixed::<N>(encode).and_then(|b| w.put_raw(&b)));
        BatchReplyToken::new(ridx, self.batch_gen, opcode, decode)
    }
}

/// Streaming zero-copy decoder for one generated `<Name>BatchOpRef` enum.
pub trait BatchOpDecode<'a>: Sized {
    /// Decodes the next command opcode and payload from `r`.
    fn decode_op(r: &mut ByteReader<'a>) -> Result<Self, CodecError>;
}

/// Zero-copy streaming decoder over a `#[batchable]` command buffer.
pub struct DirectBatchIter<'a, Op, const SCHEMA_HASH: u64> {
    reader: ByteReader<'a>,
    remaining: u32,
    index: u32,
    _marker: PhantomData<fn() -> Op>,
}

impl<'a, Op, const SCHEMA_HASH: u64> DirectBatchIter<'a, Op, SCHEMA_HASH> {
    /// Parses and validates the 16-byte command-buffer header.
    #[inline]
    pub fn parse(cmds: &'a [u8]) -> Result<Self, NvModStatus> {
        let (remaining, reader) = read_batch_header(cmds, SCHEMA_HASH)?;
        Ok(Self {
            reader,
            remaining,
            index: 0,
            _marker: PhantomData,
        })
    }

    /// Returns the number of undecoded operations remaining in this batch.
    #[must_use]
    #[inline]
    pub const fn remaining_ops(&self) -> u32 {
        self.remaining
    }

    /// Returns the zero-based index of the next operation to decode.
    #[must_use]
    #[inline]
    pub const fn next_index(&self) -> u32 {
        self.index
    }

    /// Verifies that all declared operations were consumed and zero trailing bytes remain.
    #[inline]
    pub fn finish(self) -> Result<(), NvModStatus> {
        if self.remaining != 0 || self.reader.finish().is_err() {
            Err(NvModStatus::Codec)
        } else {
            Ok(())
        }
    }

    /// Consumes every op, updates panic attribution (`set_current_batch_op`), and asserts zero
    /// trailing bytes, passing caller-constructed `BatchError<E>` through directly.
    #[inline]
    pub fn try_for_each_batch_err<E, F>(mut self, mut f: F) -> Result<(), BatchError<E>>
    where
        Op: BatchOpDecode<'a>,
        F: FnMut(u32, Op) -> Result<(), BatchError<E>>,
    {
        while self.remaining > 0 {
            let idx = self.index;
            self.remaining -= 1;
            self.index += 1;
            set_current_batch_op(idx);
            let op = match Op::decode_op(&mut self.reader) {
                Ok(v) => v,
                Err(_) => {
                    set_current_batch_op(NV_DIRECT_BATCH_NO_OP_INDEX);
                    return Err(BatchError::protocol_at(idx, NvModStatus::Codec));
                }
            };
            if let Err(err) = f(idx, op) {
                set_current_batch_op(NV_DIRECT_BATCH_NO_OP_INDEX);
                return Err(err);
            }
        }
        set_current_batch_op(NV_DIRECT_BATCH_NO_OP_INDEX);
        self.finish().map_err(BatchError::protocol)
    }

    /// Consumes every op, updates panic attribution (`set_current_batch_op`), and asserts zero
    /// trailing bytes.
    #[inline]
    pub fn try_for_each_exact<E, F>(self, mut f: F) -> Result<(), BatchError<E>>
    where
        Op: BatchOpDecode<'a>,
        F: FnMut(u32, Op) -> Result<(), E>,
    {
        self.try_for_each_batch_err(|idx, op| f(idx, op).map_err(|e| BatchError::op(idx, e)))
    }

    /// Consumes every op with a stack-first [`BatchReplyWriter`] (`512 B` inline stack buffer),
    /// delivering the finished reply buffer to `on_replies` with zero allocations on the fast path.
    #[inline]
    pub fn execute_with_replies<E, F>(
        self,
        on_replies: &mut dyn FnMut(&[u8]),
        mut f: F,
    ) -> Result<(), BatchError<E>>
    where
        Op: BatchOpDecode<'a>,
        F: FnMut(u32, Op, &mut BatchReplyWriter<'_>) -> Result<(), BatchError<E>>,
    {
        if self.remaining == 0 {
            self.finish().map_err(BatchError::protocol)?;
            on_replies(&[]);
            return Ok(());
        }
        let mut rstack = [0u8; 512];
        let mut rw = BatchReplyWriter::new(&mut rstack);
        self.try_for_each_batch_err(|idx, op| f(idx, op, &mut rw))?;
        let reply_bytes = rw
            .finish()
            .map_err(|_| BatchError::protocol(NvModStatus::Codec))?;
        on_replies(reply_bytes);
        Ok(())
    }
}

impl<'a, Op: BatchOpDecode<'a>, const SCHEMA_HASH: u64> Iterator
    for DirectBatchIter<'a, Op, SCHEMA_HASH>
{
    type Item = Result<(u32, Op), (u32, NvModStatus)>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let idx = self.index;
        self.remaining -= 1;
        self.index += 1;
        match Op::decode_op(&mut self.reader) {
            Ok(v) => Some(Ok((idx, v))),
            Err(_) => {
                self.remaining = 0;
                Some(Err((idx, NvModStatus::Codec)))
            }
        }
    }
}
