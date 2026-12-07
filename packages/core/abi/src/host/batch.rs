//! Canonical binary `NvHostEventBatch` wire format delivered via `NvHostApi::dispatch_host_events`.
//!
//! Layout (little-endian, 8-byte aligned records):
//! - Batch header (8 bytes): `magic = "NVHB"`, `version = 1u16`, `count: u16`.
//! - `count` records, each starting at an 8-byte offset:
//!   - [`NvHostEventRecordHeader`] (32 bytes): `kind`, `flags`, `_pad`, `status`,
//!     `service_id`, `method_or_event_or_channel`, `request_id`, `len`, `_pad2`.
//!   - `len` payload bytes, followed by `(8 - (len % 8)) % 8` zero padding bytes.

use std::fmt;
use std::mem::{align_of, offset_of, size_of};

use nativeview_abi_macros::{NvAbi, ReprEnum};
use nativeview_codec::NvCodec;

use super::{HostRequestId, HostServiceId, NvHostStatus};

/// 4-byte ASCII magic prefix identifying a canonical `NvHostEventBatch` buffer.
pub const NV_HOST_BATCH_MAGIC: [u8; 4] = *b"NVHB";

/// Current canonical `NvHostEventBatch` wire format version.
pub const NV_HOST_BATCH_VERSION: u16 = 1;

/// Record alignment in bytes inside an `NvHostEventBatch`.
pub const NV_HOST_BATCH_ALIGN: usize = 8;

/// Exact byte length of [`NvHostEventBatchHeader`].
pub const NV_HOST_BATCH_HEADER_LEN: usize = 8;

/// Exact byte length of [`NvHostEventRecordHeader`].
pub const NV_HOST_RECORD_HEADER_LEN: usize = 32;

/// Record flag bit indicating retained semantics for [`NvHostEventKind::Channel`] records.
pub const NV_HOST_RECORD_FLAG_RETAIN: u8 = 1 << 0;

/// Defensive maximum single record payload size (64 MiB).
pub const NV_HOST_BATCH_MAX_PAYLOAD: usize = 64 * 1024 * 1024;

/// Maximum byte budget per drained `NvHostEventBatch` (4 MiB).
///
/// Prevents a single drain from allocating multi-gigabyte buffers (`u16::MAX` × 64 MiB) on
/// constrained targets such as `wasm32`; a single valid record exceeding this budget still drains
/// alone when the builder is empty so head-of-line stalling cannot occur.
pub const NV_HOST_BATCH_MAX_BYTES: usize = 4 * 1024 * 1024;

/// Exact encoded byte length of one record (32-byte header + 8-byte-aligned payload),
/// or `None` on arithmetic overflow.
#[inline]
pub const fn host_batch_padded_record_len(payload_len: usize) -> Option<usize> {
    let Some(padded) = align8_payload_len(payload_len) else {
        return None;
    };
    NV_HOST_RECORD_HEADER_LEN.checked_add(padded)
}

/// Discriminant for records inside an [`NvHostEventBatchRef`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvAbi, NvCodec, ReprEnum)]
#[nativeview_abi(c_prefix = "NV_HOST_EVENT_KIND_")]
pub enum NvHostEventKind {
    /// Completion of an asynchronous `NV_HOST_PENDING` request.
    Response = 1,
    /// Unsolicited host-to-app push event (e.g. theme change, incoming URL).
    Push = 2,
    /// Inbound `NvChannelBus` binary message.
    Channel = 3,
}

/// 8-byte header at offset 0 of every canonical `NvHostEventBatch` buffer.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvAbi)]
#[nativeview_abi(size = 8)]
pub struct NvHostEventBatchHeader {
    /// ASCII magic prefix (`b"NVHB"`).
    #[nativeview_abi(offset = 0, c_type = "uint8_t[4]")]
    pub magic: [u8; 4],
    /// Wire format version ([`NV_HOST_BATCH_VERSION`]).
    #[nativeview_abi(offset = 4)]
    pub version: u16,
    /// Number of 8-byte-aligned records following this header.
    #[nativeview_abi(offset = 6)]
    pub count: u16,
}

/// 32-byte 8-byte-aligned header preceding each record payload in an `NvHostEventBatch`.
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvAbi)]
#[nativeview_abi(size = 32)]
pub struct NvHostEventRecordHeader {
    /// Raw [`NvHostEventKind`] discriminant.
    #[nativeview_abi(offset = 0)]
    pub kind: u8,
    /// Record bitflags (e.g. [`NV_HOST_RECORD_FLAG_RETAIN`]).
    #[nativeview_abi(offset = 1)]
    pub flags: u8,
    /// Explicit alignment padding (`0`).
    #[nativeview_abi(offset = 2)]
    pub _pad: u16,
    /// Signed [`NvHostStatus`] discriminant (meaningful for `Response` records).
    #[nativeview_abi(offset = 4)]
    pub status: i32,
    /// Originating host service identifier.
    #[nativeview_abi(offset = 8, c_type = "uint32_t")]
    pub service_id: HostServiceId,
    /// Method ID (`Response`), push event ID (`Push`), or channel ID (`Channel`).
    #[nativeview_abi(offset = 12)]
    pub method_or_event_or_channel: u32,
    /// Request correlation ID (`Response`), or `0` for push/channel records.
    #[nativeview_abi(offset = 16, c_type = "uint64_t")]
    pub request_id: HostRequestId,
    /// Unpadded byte length of the payload immediately following this header.
    #[nativeview_abi(offset = 24)]
    pub len: u32,
    /// Explicit alignment padding (`0`).
    #[nativeview_abi(offset = 28)]
    pub _pad2: u32,
}

const _: () = {
    assert!(size_of::<NvHostEventBatchHeader>() == NV_HOST_BATCH_HEADER_LEN);
    assert!(offset_of!(NvHostEventBatchHeader, magic) == 0);
    assert!(offset_of!(NvHostEventBatchHeader, version) == 4);
    assert!(offset_of!(NvHostEventBatchHeader, count) == 6);

    assert!(size_of::<NvHostEventRecordHeader>() == NV_HOST_RECORD_HEADER_LEN);
    assert!(align_of::<NvHostEventRecordHeader>() == NV_HOST_BATCH_ALIGN);
    assert!(offset_of!(NvHostEventRecordHeader, kind) == 0);
    assert!(offset_of!(NvHostEventRecordHeader, flags) == 1);
    assert!(offset_of!(NvHostEventRecordHeader, _pad) == 2);
    assert!(offset_of!(NvHostEventRecordHeader, status) == 4);
    assert!(offset_of!(NvHostEventRecordHeader, service_id) == 8);
    assert!(offset_of!(NvHostEventRecordHeader, method_or_event_or_channel) == 12);
    assert!(offset_of!(NvHostEventRecordHeader, request_id) == 16);
    assert!(offset_of!(NvHostEventRecordHeader, len) == 24);
    assert!(offset_of!(NvHostEventRecordHeader, _pad2) == 28);
};

/// Validation or encoding error for [`NvHostEventBatchRef`] / [`NvHostEventBatchBuilder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NvHostBatchError {
    /// Input buffer was shorter than [`NV_HOST_BATCH_HEADER_LEN`].
    TooShort,
    /// Leading 4 bytes did not match [`NV_HOST_BATCH_MAGIC`].
    BadMagic,
    /// Header `version` did not match [`NV_HOST_BATCH_VERSION`].
    UnsupportedVersion(u16),
    /// Record at `index` carried an unknown [`NvHostEventKind`] discriminant `raw`.
    InvalidKind {
        /// Zero-based record index.
        index: u16,
        /// Unrecognized raw kind byte.
        raw: u8,
    },
    /// Record header or aligned payload at `index` extended past the end of the buffer.
    TruncatedRecord {
        /// Zero-based record index.
        index: u16,
    },
    /// Buffer contained extra unread bytes after the declared record count.
    TrailingBytes(usize),
    /// Builder attempted to append more than `u16::MAX` records.
    CountOverflow,
    /// Record payload exceeded [`NV_HOST_BATCH_MAX_PAYLOAD`] or `u32::MAX`.
    PayloadTooLarge(usize),
    /// Caller-provided fixed output buffer was smaller than the encoded batch size.
    OutputBufferTooSmall {
        /// Exact byte count needed.
        required: usize,
        /// Byte length of the provided buffer.
        available: usize,
    },
}

impl fmt::Display for NvHostBatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::TooShort => f.write_str("NvHostEventBatch shorter than 8-byte header"),
            Self::BadMagic => f.write_str("NvHostEventBatch invalid magic (expected NVHB)"),
            Self::UnsupportedVersion(v) => {
                write!(f, "NvHostEventBatch unsupported version {v}")
            }
            Self::InvalidKind { index, raw } => {
                write!(f, "NvHostEventBatch invalid record kind {raw} at index {index}")
            }
            Self::TruncatedRecord { index } => {
                write!(f, "NvHostEventBatch truncated record at index {index}")
            }
            Self::TrailingBytes(n) => {
                write!(f, "NvHostEventBatch has {n} trailing bytes after declared records")
            }
            Self::CountOverflow => f.write_str("NvHostEventBatch record count exceeds u16::MAX"),
            Self::PayloadTooLarge(n) => {
                write!(f, "NvHostEventBatch record payload {n} exceeds limit")
            }
            Self::OutputBufferTooSmall {
                required,
                available,
            } => write!(
                f,
                "NvHostEventBatch output buffer too small (required {required}, got {available})"
            ),
        }
    }
}

impl std::error::Error for NvHostBatchError {}

/// Zero-copy borrowed view of one validated record inside an [`NvHostEventBatchRef`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NvHostEventRecord<'a> {
    /// Validated record kind (`Response`, `Push`, or `Channel`).
    pub kind: NvHostEventKind,
    /// Raw record flags byte (see [`NV_HOST_RECORD_FLAG_RETAIN`]).
    pub flags: u8,
    /// Decoded [`NvHostStatus`] for `Response` records.
    pub status: NvHostStatus,
    /// Originating host service identifier.
    pub service_id: HostServiceId,
    /// Method ID (`Response`), event ID (`Push`), or channel ID (`Channel`).
    pub method_or_event_or_channel: u32,
    /// Request correlation ID (`Response`), or `0`.
    pub request_id: HostRequestId,
    /// Borrowed unpadded payload bytes.
    pub payload: &'a [u8],
}

impl<'a> NvHostEventRecord<'a> {
    /// Returns `true` when [`NV_HOST_RECORD_FLAG_RETAIN`] is set on this record.
    #[inline]
    pub const fn is_retained(&self) -> bool {
        (self.flags & NV_HOST_RECORD_FLAG_RETAIN) != 0
    }
}

/// Computes the 8-byte-aligned byte length for a payload of `len` bytes.
#[inline]
pub const fn align8_payload_len(len: usize) -> Option<usize> {
    match len.checked_add(NV_HOST_BATCH_ALIGN - 1) {
        Some(v) => Some(v & !(NV_HOST_BATCH_ALIGN - 1)),
        None => None,
    }
}

/// Exact encoded byte size of a single-record `NvHostEventBatch` with payload length `len`.
#[inline]
pub const fn single_record_batch_len(payload_len: usize) -> Option<usize> {
    let Some(padded) = align8_payload_len(payload_len) else {
        return None;
    };
    (NV_HOST_BATCH_HEADER_LEN + NV_HOST_RECORD_HEADER_LEN).checked_add(padded)
}

#[inline(always)]
fn read_le<const N: usize>(bytes: &[u8], off: usize) -> [u8; N] {
    core::array::from_fn(|i| bytes[off + i])
}

/// Validated zero-allocation view over a canonical `NvHostEventBatch` byte slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NvHostEventBatchRef<'a> {
    bytes: &'a [u8],
    count: u16,
}

impl<'a> NvHostEventBatchRef<'a> {
    /// Validates the batch header and every record boundary in a single zero-allocation pass.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, NvHostBatchError> {
        if bytes.len() < NV_HOST_BATCH_HEADER_LEN {
            return Err(NvHostBatchError::TooShort);
        }
        if bytes[0..4] != NV_HOST_BATCH_MAGIC {
            return Err(NvHostBatchError::BadMagic);
        }
        let version = u16::from_le_bytes(read_le(bytes, 4));
        if version != NV_HOST_BATCH_VERSION {
            return Err(NvHostBatchError::UnsupportedVersion(version));
        }
        let count = u16::from_le_bytes(read_le(bytes, 6));
        let mut cursor = NV_HOST_BATCH_HEADER_LEN;
        for index in 0..count {
            let Some(rec_end) = cursor.checked_add(NV_HOST_RECORD_HEADER_LEN) else {
                return Err(NvHostBatchError::TruncatedRecord { index });
            };
            if rec_end > bytes.len() {
                return Err(NvHostBatchError::TruncatedRecord { index });
            }
            let raw_kind = bytes[cursor];
            if NvHostEventKind::try_from_u8(raw_kind).is_none() {
                return Err(NvHostBatchError::InvalidKind {
                    index,
                    raw: raw_kind,
                });
            }
            let len = u32::from_le_bytes(read_le(bytes, cursor + 24)) as usize;
            if len > NV_HOST_BATCH_MAX_PAYLOAD {
                return Err(NvHostBatchError::PayloadTooLarge(len));
            }
            let Some(padded) = align8_payload_len(len) else {
                return Err(NvHostBatchError::TruncatedRecord { index });
            };
            let Some(next) = rec_end.checked_add(padded) else {
                return Err(NvHostBatchError::TruncatedRecord { index });
            };
            if next > bytes.len() {
                return Err(NvHostBatchError::TruncatedRecord { index });
            }
            cursor = next;
        }
        if cursor != bytes.len() {
            return Err(NvHostBatchError::TrailingBytes(bytes.len() - cursor));
        }
        Ok(Self { bytes, count })
    }

    /// Returns the number of validated records in this batch.
    #[inline]
    pub const fn count(&self) -> u16 {
        self.count
    }

    /// Returns `true` when the batch contains zero records.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the underlying raw batch byte slice.
    #[inline]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns a zero-allocation iterator over every record in the batch.
    #[inline]
    pub fn iter(&self) -> NvHostEventBatchIter<'a> {
        NvHostEventBatchIter {
            bytes: self.bytes,
            cursor: NV_HOST_BATCH_HEADER_LEN,
            remaining: self.count,
        }
    }
}

impl<'a> IntoIterator for NvHostEventBatchRef<'a> {
    type Item = NvHostEventRecord<'a>;
    type IntoIter = NvHostEventBatchIter<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Zero-allocation iterator over validated records in an [`NvHostEventBatchRef`].
#[derive(Debug, Clone)]
pub struct NvHostEventBatchIter<'a> {
    bytes: &'a [u8],
    cursor: usize,
    remaining: u16,
}

impl<'a> Iterator for NvHostEventBatchIter<'a> {
    type Item = NvHostEventRecord<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let base = self.cursor;
        let kind = NvHostEventKind::try_from_u8(self.bytes[base])?;
        let flags = self.bytes[base + 1];
        let status = NvHostStatus::from_i32(i32::from_le_bytes(read_le(self.bytes, base + 4)));
        let service_id = HostServiceId(u32::from_le_bytes(read_le(self.bytes, base + 8)));
        let method_or_event_or_channel = u32::from_le_bytes(read_le(self.bytes, base + 12));
        let request_id = HostRequestId(u64::from_le_bytes(read_le(self.bytes, base + 16)));
        let len = u32::from_le_bytes(read_le(self.bytes, base + 24)) as usize;
        let payload_start = base + NV_HOST_RECORD_HEADER_LEN;
        let payload_end = payload_start + len;
        let padded = align8_payload_len(len)?;
        self.cursor = payload_start + padded;
        self.remaining -= 1;
        Some(NvHostEventRecord {
            kind,
            flags,
            status,
            service_id,
            method_or_event_or_channel,
            request_id,
            payload: &self.bytes[payload_start..payload_end],
        })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = usize::from(self.remaining);
        (rem, Some(rem))
    }
}

impl ExactSizeIterator for NvHostEventBatchIter<'_> {}

/// Reusable encoder producing canonical 8-byte-aligned `NvHostEventBatch` buffers.
#[derive(Debug, Clone)]
pub struct NvHostEventBatchBuilder {
    buf: Vec<u8>,
    count: u16,
}

impl Default for NvHostEventBatchBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl NvHostEventBatchBuilder {
    /// Creates an empty batch builder with default initial capacity.
    pub fn new() -> Self {
        Self::with_capacity(64)
    }

    /// Creates an empty batch builder pre-allocated for at least `capacity` bytes.
    pub fn with_capacity(capacity: usize) -> Self {
        let mut buf = Vec::with_capacity(capacity.max(NV_HOST_BATCH_HEADER_LEN));
        Self::write_header(&mut buf);
        Self { buf, count: 0 }
    }

    #[inline]
    fn write_header(buf: &mut Vec<u8>) {
        buf.clear();
        buf.extend_from_slice(&NV_HOST_BATCH_MAGIC);
        buf.extend_from_slice(&NV_HOST_BATCH_VERSION.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
    }

    /// Resets the builder for reuse while retaining its heap allocation.
    #[inline]
    pub fn clear(&mut self) {
        Self::write_header(&mut self.buf);
        self.count = 0;
    }

    /// Returns the number of records currently appended to this batch.
    #[inline]
    pub const fn len(&self) -> u16 {
        self.count
    }

    /// Returns `true` when no records have been appended yet.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Appends one record of any [`NvHostEventKind`].
    #[allow(clippy::too_many_arguments)]
    pub fn push_record(
        &mut self,
        kind: NvHostEventKind,
        flags: u8,
        status: NvHostStatus,
        service_id: u32,
        method_or_event_or_channel: u32,
        request_id: u64,
        payload: &[u8],
    ) -> Result<(), NvHostBatchError> {
        let next_count = self
            .count
            .checked_add(1)
            .ok_or(NvHostBatchError::CountOverflow)?;
        if payload.len() > NV_HOST_BATCH_MAX_PAYLOAD {
            return Err(NvHostBatchError::PayloadTooLarge(payload.len()));
        }
        let len_u32 = u32::try_from(payload.len())
            .map_err(|_| NvHostBatchError::PayloadTooLarge(payload.len()))?;
        let padded = align8_payload_len(payload.len())
            .ok_or(NvHostBatchError::PayloadTooLarge(payload.len()))?;
        let pad_bytes = padded - payload.len();

        self.buf
            .reserve(NV_HOST_RECORD_HEADER_LEN.saturating_add(padded));
        self.buf.push(kind.as_u8());
        self.buf.push(flags);
        self.buf.extend_from_slice(&0u16.to_le_bytes());
        self.buf.extend_from_slice(&status.as_i32().to_le_bytes());
        self.buf.extend_from_slice(&service_id.to_le_bytes());
        self.buf
            .extend_from_slice(&method_or_event_or_channel.to_le_bytes());
        self.buf.extend_from_slice(&request_id.to_le_bytes());
        self.buf.extend_from_slice(&len_u32.to_le_bytes());
        self.buf.extend_from_slice(&0u32.to_le_bytes());
        self.buf.extend_from_slice(payload);
        if pad_bytes > 0 {
            const ZEROS: [u8; NV_HOST_BATCH_ALIGN] = [0u8; NV_HOST_BATCH_ALIGN];
            self.buf.extend_from_slice(&ZEROS[..pad_bytes]);
        }

        self.count = next_count;
        let count_le = self.count.to_le_bytes();
        self.buf[6] = count_le[0];
        self.buf[7] = count_le[1];
        Ok(())
    }

    /// Appends an async completion [`NvHostEventKind::Response`] record.
    pub fn push_response(
        &mut self,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        status: NvHostStatus,
        payload: &[u8],
    ) -> Result<(), NvHostBatchError> {
        self.push_record(
            NvHostEventKind::Response,
            0,
            status,
            service_id,
            method_id,
            request_id,
            payload,
        )
    }

    /// Appends an unsolicited [`NvHostEventKind::Push`] event record.
    pub fn push_push(
        &mut self,
        service_id: u32,
        event_id: u32,
        payload: &[u8],
    ) -> Result<(), NvHostBatchError> {
        self.push_record(
            NvHostEventKind::Push,
            0,
            NvHostStatus::Ok,
            service_id,
            event_id,
            0,
            payload,
        )
    }

    /// Appends an inbound [`NvHostEventKind::Channel`] pub/sub message record.
    pub fn push_channel(
        &mut self,
        channel_id: u32,
        retain: bool,
        payload: &[u8],
    ) -> Result<(), NvHostBatchError> {
        let flags = if retain {
            NV_HOST_RECORD_FLAG_RETAIN
        } else {
            0
        };
        self.push_record(
            NvHostEventKind::Channel,
            flags,
            NvHostStatus::Ok,
            super::SERVICE_CHANNEL,
            channel_id,
            0,
            payload,
        )
    }

    /// Returns the finalized canonical batch bytes without consuming the builder.
    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf
    }

    /// Consumes the builder and returns the finalized canonical batch buffer.
    #[inline]
    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }
}

/// Zero-allocation stack encoder for a single `Push` record into a caller-supplied buffer.
pub fn encode_single_push_into<'a>(
    out: &'a mut [u8],
    service_id: u32,
    event_id: u32,
    payload: &[u8],
) -> Result<&'a [u8], NvHostBatchError> {
    if payload.len() > NV_HOST_BATCH_MAX_PAYLOAD {
        return Err(NvHostBatchError::PayloadTooLarge(payload.len()));
    }
    let required = single_record_batch_len(payload.len())
        .ok_or(NvHostBatchError::PayloadTooLarge(payload.len()))?;
    if out.len() < required {
        return Err(NvHostBatchError::OutputBufferTooSmall {
            required,
            available: out.len(),
        });
    }
    let len_u32 = u32::try_from(payload.len())
        .map_err(|_| NvHostBatchError::PayloadTooLarge(payload.len()))?;

    out[0..4].copy_from_slice(&NV_HOST_BATCH_MAGIC);
    out[4..6].copy_from_slice(&NV_HOST_BATCH_VERSION.to_le_bytes());
    out[6..8].copy_from_slice(&1u16.to_le_bytes());

    let r = NV_HOST_BATCH_HEADER_LEN;
    out[r] = NvHostEventKind::Push.as_u8();
    out[r + 1] = 0;
    out[r + 2..r + 4].copy_from_slice(&0u16.to_le_bytes());
    out[r + 4..r + 8].copy_from_slice(&NvHostStatus::Ok.as_i32().to_le_bytes());
    out[r + 8..r + 12].copy_from_slice(&service_id.to_le_bytes());
    out[r + 12..r + 16].copy_from_slice(&event_id.to_le_bytes());
    out[r + 16..r + 24].copy_from_slice(&0u64.to_le_bytes());
    out[r + 24..r + 28].copy_from_slice(&len_u32.to_le_bytes());
    out[r + 28..r + 32].copy_from_slice(&0u32.to_le_bytes());

    let p_start = r + NV_HOST_RECORD_HEADER_LEN;
    let p_end = p_start + payload.len();
    out[p_start..p_end].copy_from_slice(payload);
    out[p_end..required].fill(0);
    Ok(&out[..required])
}
