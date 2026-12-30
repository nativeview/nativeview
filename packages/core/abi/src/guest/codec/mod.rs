//! Compact, endian-independent binary codecs for `nv_guest` v1 linear-memory buffers:
//! - [`encode_pointer_captures`] / [`decode_pointer_captures_with`] (`nv_guest_drain_captures`)
//! - [`encode_publish_overrides`] / [`decode_publish_overrides_with`] (`nv_guest_collect_overrides`)

mod overrides;

use nativeview_codec::{ByteReader, ByteWriter, CodecError};

use crate::event::NV_POINTER_TYPE_TOUCH;
use crate::ffi::{NV_CAPTURE_CLAIM, NvPointerCaptureRequest};
use crate::id::NodeId;
use crate::runtime::MAX_ACTIVE_POINTERS;

pub use overrides::{
    decode_publish_overrides, decode_publish_overrides_with, encode_publish_overrides,
    GuestPublishOverridesBatch, GuestResourceOverride, ResourceOverrideSlice,
};

/// Exact byte length of one encoded [`NvPointerCaptureRequest`] record (`node: u32`, `id: u32`,
/// `kind: u8`, `capture: u8`).
pub const NV_GUEST_POINTER_CAPTURE_RECORD_BYTES: usize = 10;

/// Validates and encodes `records` into `out` (clearing `out` first).
///
/// Empty `records` leaves `out` empty (0 bytes) so `nv_guest_drain_captures` returns `0`.
pub fn encode_pointer_captures(
    records: &[NvPointerCaptureRequest],
    out: &mut Vec<u8>,
) -> Result<(), CodecError> {
    out.clear();
    if records.is_empty() {
        return Ok(());
    }
    if records.len() > MAX_ACTIVE_POINTERS {
        return Err(CodecError::LenOverflow {
            len: records.len(),
            max: MAX_ACTIVE_POINTERS,
        });
    }
    let total = 4 + records.len() * NV_GUEST_POINTER_CAPTURE_RECORD_BYTES;
    out.reserve(total);
    let mut w = ByteWriter::from_vec(core::mem::take(out));
    let res = (|| {
        w.write_u32(records.len() as u32);
        for rec in records {
            if rec.kind > NV_POINTER_TYPE_TOUCH {
                return Err(CodecError::BadEnum {
                    ty: "PointerType",
                    raw: i64::from(rec.kind),
                });
            }
            if rec.capture > NV_CAPTURE_CLAIM {
                return Err(CodecError::BadEnum { ty: "PointerCapture", raw: i64::from(rec.capture) });
            }
            if rec._pad != 0 {
                return Err(CodecError::NonZeroReserved(u64::from(rec._pad)));
            }
            w.write_u32(rec.node.raw());
            w.write_u32(rec.id);
            w.write_u8(rec.kind);
            w.write_u8(rec.capture);
        }
        Ok(())
    })();
    *out = w.into_bytes();
    if res.is_err() {
        out.clear();
    }
    res
}

/// Zero-allocation visitor decoding an `nv_guest_drain_captures` byte slice.
///
/// Empty slices succeed with 0 records. Rejects truncated buffers, trailing bytes, counts above
/// [`MAX_ACTIVE_POINTERS`], unknown pointer types, and unknown capture actions.
pub fn decode_pointer_captures_with(
    bytes: &[u8],
    mut on_record: impl FnMut(NvPointerCaptureRequest),
) -> Result<(), CodecError> {
    if bytes.is_empty() {
        return Ok(());
    }
    let mut r = ByteReader::new(bytes);
    let count = r.read_u32()? as usize;
    if count > MAX_ACTIVE_POINTERS {
        return Err(CodecError::LenOverflow {
            len: count,
            max: MAX_ACTIVE_POINTERS,
        });
    }
    let needed = count
        .checked_mul(NV_GUEST_POINTER_CAPTURE_RECORD_BYTES)
        .ok_or(CodecError::LenOverflow {
            len: count,
            max: MAX_ACTIVE_POINTERS,
        })?;
    if r.remaining() < needed {
        return Err(CodecError::Truncated {
            needed,
            remaining: r.remaining(),
        });
    }
    if r.remaining() > needed {
        return Err(CodecError::TrailingBytes(r.remaining() - needed));
    }
    // Validate every record before emitting so malformed frames never partially mutate host state.
    let start = r.pos();
    for _ in 0..count {
        let _node = r.read_u32()?;
        let _id = r.read_u32()?;
        let kind = r.read_u8()?;
        let capture = r.read_u8()?;
        if kind > NV_POINTER_TYPE_TOUCH {
            return Err(CodecError::BadEnum {
                ty: "PointerType",
                raw: i64::from(kind),
            });
        }
        if capture > NV_CAPTURE_CLAIM {
            return Err(CodecError::BadEnum { ty: "PointerCapture", raw: i64::from(capture) });
        }
    }
    let mut r2 = ByteReader::new(&bytes[start..]);
    for _ in 0..count {
        let node = NodeId::from_raw_or_null(r2.read_u32()?);
        let id = r2.read_u32()?;
        let kind = r2.read_u8()?;
        let capture = r2.read_u8()?;
        on_record(NvPointerCaptureRequest {
            node,
            id,
            kind,
            capture,
            _pad: 0,
        });
    }
    r2.finish()
}

/// Decodes an `nv_guest_drain_captures` byte slice into an owned `Vec`.
pub fn decode_pointer_captures(bytes: &[u8]) -> Result<Vec<NvPointerCaptureRequest>, CodecError> {
    let mut out = Vec::new();
    decode_pointer_captures_with(bytes, |rec| out.push(rec))?;
    Ok(out)
}
