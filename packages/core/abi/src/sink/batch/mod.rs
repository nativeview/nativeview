//! Shared `#[batchable]` command-buffer ABI constants, lossless [`BatchError`], zero-alloc
//! [`BatchReplyToken`] / [`replies::BatchReplyTable`] / [`replies::OwnedBatchReplies`] / [`replies::BatchReplyWriter`],
//! and header codecs.

use core::fmt;
use core::mem::size_of;
use core::sync::atomic::{AtomicU32, Ordering};

use nativeview_codec::{ByteReader, ByteSink, CodecError};

pub(super) mod builder;
pub(super) mod call;
pub(super) mod replies;

use super::direct::NvModStatus;

nativeview_abi_macros::abi_consts! {
    pub(crate) const BATCH_ABI_CONSTS;

    /// Command buffer wire format version for `#[batchable]` direct-FFI modules.
    pub const NV_DIRECT_BATCH_VERSION: u8 = 1;
    /// Fixed byte size of the `#[batchable]` command-buffer request header.
    pub const NV_DIRECT_BATCH_HEADER_SIZE: usize = 16;
    /// Hard DoS upper bound on operations in a single `#[batchable]` command buffer (`65_536`).
    pub const NV_DIRECT_BATCH_MAX_OPS: u32 = 65_536;
    /// Hard DoS upper bound on command-buffer and reply-buffer byte lengths (`16 MiB`).
    pub const NV_DIRECT_BATCH_MAX_BYTES: usize = 16_777_216;
    /// Sentinel `out_failed_op` value for header, trailing-byte, null-handle, or commit errors.
    #[nativeview_abi(hex)]
    pub const NV_DIRECT_BATCH_NO_OP_INDEX: u32 = 0xFFFF_FFFF;
    /// Reserved `ByteTransport` method ID for `#[batchable]` command-buffer RPC (`65_536`).
    #[nativeview_abi(hex)]
    pub const NV_DIRECT_METHOD_SUBMIT_BATCH: u32 = 0x0001_0000;
}

static NEXT_BATCH_GEN: AtomicU32 = AtomicU32::new(1);

/// Allocates a process-unique non-zero batch generation token (`0` is skipped on wrap).
#[must_use]
#[inline]
pub fn next_batch_gen() -> u32 {
    loop {
        let g = NEXT_BATCH_GEN.fetch_add(1, Ordering::Relaxed);
        if g != 0 {
            return g;
        }
    }
}

/// Error reading one typed reply from [`replies::BatchReplyTable`] / [`replies::OwnedBatchReplies`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchReadError {
    /// Token was issued by a different or already-reset batch (`tok.batch_gen != table.batch_gen`).
    WrongBatch,
    /// Reply slot was out of bounds, had an unexpected opcode, or failed `nativeview-codec` decoding.
    Codec,
}

impl fmt::Display for BatchReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongBatch => f.write_str("batch reply token does not match this batch"),
            Self::Codec => f.write_str("malformed batch reply payload"),
        }
    }
}

impl std::error::Error for BatchReadError {}

/// Lossless fail-fast error returned by `#[batchable]` command-buffer submissions and executors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchError<E> {
    /// Framing, header, schema mismatch, null handle, codec, panic, or sink protocol error.
    Protocol {
        /// Zero-based failing operation index when attributable to a specific op.
        op_index: Option<u32>,
        /// Protocol failure status code.
        status: NvModStatus,
    },
    /// Operation `index` failed with domain error `error`.
    Op {
        /// Zero-based index of the operation that failed.
        index: u32,
        /// Domain error returned by that operation.
        error: E,
    },
    /// A [`BatchReplyToken`] from another or reset batch was read against this reply table.
    WrongBatch,
}

impl<E> BatchError<E> {
    /// Constructs a batch-level [`BatchError::Protocol`] without an attributed op index.
    #[must_use]
    #[inline]
    pub const fn protocol(status: NvModStatus) -> Self {
        Self::Protocol {
            op_index: None,
            status,
        }
    }

    /// Constructs a [`BatchError::Protocol`] attributed to operation `op_index`.
    #[must_use]
    #[inline]
    pub const fn protocol_at(op_index: u32, status: NvModStatus) -> Self {
        Self::Protocol {
            op_index: Some(op_index),
            status,
        }
    }

    /// Constructs a domain [`BatchError::Op`] for operation `index`.
    #[must_use]
    #[inline]
    pub const fn op(index: u32, error: E) -> Self {
        Self::Op { index, error }
    }

    /// Returns the failing operation index, if known.
    #[must_use]
    #[inline]
    pub const fn op_index(&self) -> Option<u32> {
        match self {
            Self::Protocol { op_index, .. } => *op_index,
            Self::Op { index, .. } => Some(*index),
            Self::WrongBatch => None,
        }
    }

    /// Transforms the domain error type `E` into `E2`, preserving protocol and wrong-batch errors.
    #[inline]
    pub fn map_op_err<E2>(self, f: impl FnOnce(E) -> E2) -> BatchError<E2> {
        match self {
            Self::Protocol { op_index, status } => BatchError::Protocol { op_index, status },
            Self::Op { index, error } => BatchError::Op {
                index,
                error: f(error),
            },
            Self::WrongBatch => BatchError::WrongBatch,
        }
    }
}

impl<E> From<BatchReadError> for BatchError<E> {
    #[inline]
    fn from(err: BatchReadError) -> Self {
        match err {
            BatchReadError::WrongBatch => Self::WrongBatch,
            BatchReadError::Codec => Self::protocol(NvModStatus::Codec),
        }
    }
}

impl<E: fmt::Display> fmt::Display for BatchError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Protocol {
                op_index: Some(idx),
                status,
            } => write!(f, "batch protocol error at op {idx}: {status}"),
            Self::Protocol {
                op_index: None,
                status,
            } => write!(f, "batch protocol error: {status}"),
            Self::Op { index, error } => write!(f, "batch op {index} failed: {error}"),
            Self::WrongBatch => f.write_str("batch reply token does not match this batch"),
        }
    }
}

impl<E: fmt::Debug + fmt::Display + std::error::Error + 'static> std::error::Error
    for BatchError<E>
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Op { error, .. } => Some(error),
            _ => None,
        }
    }
}

/// Returns `true` for protocol-level [`NvModStatus`] codes that map to [`BatchError::Protocol`].
#[must_use]
#[inline]
pub const fn is_batch_protocol_status(status: NvModStatus) -> bool {
    matches!(
        status,
        NvModStatus::Codec
            | NvModStatus::SchemaMismatch
            | NvModStatus::NullHandle
            | NvModStatus::InternalError
    )
}

/// Returns `true` when `status` is a negative domain op error (neither `Ok`/`OkNone` nor one of
/// the protocol-level failure statuses classified by [`is_batch_protocol_status`]).
#[must_use]
#[inline]
pub const fn is_batch_op_status(status: NvModStatus) -> bool {
    status.is_err() && !is_batch_protocol_status(status)
}

/// Typed, `Copy`, zero-allocation handle indexing one non-void reply inside a [`replies::BatchReplyTable`].
#[must_use]
pub struct BatchReplyToken<T> {
    reply_idx: u32,
    batch_gen: u32,
    expected_opcode: u16,
    decode: fn(&mut ByteReader<'_>) -> Result<T, CodecError>,
}

const _: () = {
    assert!(size_of::<BatchReplyToken<u32>>() <= 24);
};

impl<T> Copy for BatchReplyToken<T> {}

impl<T> Clone for BatchReplyToken<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> fmt::Debug for BatchReplyToken<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BatchReplyToken")
            .field("reply_idx", &self.reply_idx)
            .field("batch_gen", &self.batch_gen)
            .field("expected_opcode", &self.expected_opcode)
            .finish()
    }
}

impl<T> BatchReplyToken<T> {
    /// Constructs a typed reply token bound to `(reply_idx, batch_gen, expected_opcode)`.
    #[inline]
    pub const fn new(
        reply_idx: u32,
        batch_gen: u32,
        expected_opcode: u16,
        decode: fn(&mut ByteReader<'_>) -> Result<T, CodecError>,
    ) -> Self {
        Self {
            reply_idx,
            batch_gen,
            expected_opcode,
            decode,
        }
    }

    /// Returns the zero-based reply slot index within the batch reply table.
    #[must_use]
    #[inline]
    pub const fn reply_idx(self) -> u32 {
        self.reply_idx
    }

    /// Returns the batch generation tag verifying token/table correspondence.
    #[must_use]
    #[inline]
    pub const fn batch_gen(self) -> u32 {
        self.batch_gen
    }

    /// Returns the expected 16-bit reply opcode verified before decoding.
    #[must_use]
    #[inline]
    pub const fn expected_opcode(self) -> u16 {
        self.expected_opcode
    }

    #[inline]
    pub(crate) fn decode_payload(self, r: &mut ByteReader<'_>) -> Result<T, CodecError> {
        (self.decode)(r)
    }
}

/// Writes the 16-byte `#[batchable]` command-buffer header `[version=1, flags=0, reserved=0, op_count, schema_hash]`.
#[inline]
pub fn write_batch_header(
    w: &mut impl ByteSink,
    op_count: u32,
    schema_hash: u64,
) -> Result<(), CodecError> {
    let mut hdr = [0u8; NV_DIRECT_BATCH_HEADER_SIZE];
    hdr[0] = NV_DIRECT_BATCH_VERSION;
    hdr[4..8].copy_from_slice(&op_count.to_le_bytes());
    hdr[8..16].copy_from_slice(&schema_hash.to_le_bytes());
    w.put_raw(&hdr)
}

/// Validates and parses the 16-byte `#[batchable]` command-buffer header.
///
/// Empty slices (`cmds.is_empty()`) normalize to `(0, empty_reader)` with zero allocations.
#[inline]
pub fn read_batch_header<'a>(
    cmds: &'a [u8],
    expected_schema_hash: u64,
) -> Result<(u32, ByteReader<'a>), NvModStatus> {
    if cmds.len() > NV_DIRECT_BATCH_MAX_BYTES {
        return Err(NvModStatus::Codec);
    }
    if cmds.is_empty() {
        return Ok((0, ByteReader::new(&[])));
    }
    if cmds.len() < NV_DIRECT_BATCH_HEADER_SIZE {
        return Err(NvModStatus::Codec);
    }
    let mut r = ByteReader::new(cmds);
    let hdr = r.read_array::<16>().map_err(|_| NvModStatus::Codec)?;
    if hdr[0] != NV_DIRECT_BATCH_VERSION || hdr[1] != 0 || hdr[2] != 0 || hdr[3] != 0 {
        return Err(NvModStatus::Codec);
    }
    let op_count = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
    let schema_hash = u64::from_le_bytes([
        hdr[8], hdr[9], hdr[10], hdr[11], hdr[12], hdr[13], hdr[14], hdr[15],
    ]);
    if schema_hash != expected_schema_hash {
        return Err(NvModStatus::SchemaMismatch);
    }
    if op_count > NV_DIRECT_BATCH_MAX_OPS {
        return Err(NvModStatus::Codec);
    }
    let Some(min_bytes) = (op_count as usize).checked_mul(2) else {
        return Err(NvModStatus::Codec);
    };
    if min_bytes > r.remaining() {
        return Err(NvModStatus::Codec);
    }
    if op_count == 0 && r.remaining() != 0 {
        return Err(NvModStatus::Codec);
    }
    Ok((op_count, r))
}

#[cfg(test)]
mod tests;
