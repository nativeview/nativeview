//! Wire-compatible `SyncValue` codec for bounded (`<= 256 B`) presence metadata using
//! `nativeview_codec::ByteReader` and `SliceWriter` (zero direct `from_le_bytes` calls).

use nativeview_codec::{ByteReader, ByteSink, SliceWriter};
use nativeview_interop::crdt::CrdtValue;

use crate::error::SyncError;
use crate::value::SyncValue;
use crate::wire::MAX_PRESENCE_PAYLOAD_BYTES;

/// Encodes a [`SyncValue`] into caller-owned `dst` (`<= MAX_PRESENCE_PAYLOAD_BYTES` = 256 B).
///
/// Structs/enums implementing `SyncValue` via `impl_sync_value_cbor!` or `CborSync<T>` write raw
/// bounded RFC 8949 CBOR directly with zero wrapper tag overhead.
pub fn encode_presence_meta_into<P: SyncValue>(
    value: &P,
    dst: &mut [u8; MAX_PRESENCE_PAYLOAD_BYTES],
) -> Result<usize, SyncError> {
    let raw = value.to_crdt_value()?;
    let len = match &raw {
        CrdtValue::Unit => 0,
        CrdtValue::Bool(b) => {
            dst[0] = u8::from(*b);
            1
        }
        CrdtValue::U32(v) => {
            let mut w = SliceWriter::new(&mut dst[..4]);
            w.put_u32(*v)?;
            w.finish()?;
            4
        }
        CrdtValue::U64(v) => {
            let mut w = SliceWriter::new(&mut dst[..8]);
            w.put_u64(*v)?;
            w.finish()?;
            8
        }
        CrdtValue::I64(v) => {
            let mut w = SliceWriter::new(&mut dst[..8]);
            w.put_i64(*v)?;
            w.finish()?;
            8
        }
        CrdtValue::Utf8(s) => {
            let b = s.as_bytes();
            if b.len() > MAX_PRESENCE_PAYLOAD_BYTES {
                return Err(SyncError::PayloadTooLarge {
                    kind: "presence_meta",
                    len: b.len(),
                    max: MAX_PRESENCE_PAYLOAD_BYTES,
                });
            }
            dst[..b.len()].copy_from_slice(b);
            b.len()
        }
        CrdtValue::Bytes(b) => {
            if b.len() > MAX_PRESENCE_PAYLOAD_BYTES {
                return Err(SyncError::PayloadTooLarge {
                    kind: "presence_meta",
                    len: b.len(),
                    max: MAX_PRESENCE_PAYLOAD_BYTES,
                });
            }
            dst[..b.len()].copy_from_slice(b);
            b.len()
        }
    };
    Ok(len)
}

/// Decodes a bounded presence metadata slice into `Option<P>`, matching CBOR structs directly and
/// falling back cleanly to primitive `SyncValue` representations via `nativeview_codec::ByteReader`.
pub fn decode_presence_meta<P: SyncValue>(bytes: &[u8]) -> Option<P> {
    if bytes.is_empty() {
        return P::from_crdt_value(&CrdtValue::Unit)
            .or_else(|_| P::from_crdt_value(&CrdtValue::Bytes(Vec::new())))
            .or_else(|_| P::from_crdt_value(&CrdtValue::Utf8(String::new())))
            .ok();
    }
    if let Ok(v) = P::from_crdt_value(&CrdtValue::Bytes(bytes.to_vec())) {
        return Some(v);
    }
    if let Ok(s) = core::str::from_utf8(bytes)
        && let Ok(v) = P::from_crdt_value(&CrdtValue::Utf8(s.to_owned()))
    {
        return Some(v);
    }
    let mut r = ByteReader::new(bytes);
    match bytes.len() {
        1 => P::from_crdt_value(&CrdtValue::Bool(r.read_u8().ok()? != 0)).ok(),
        4 => P::from_crdt_value(&CrdtValue::U32(r.read_u32().ok()?)).ok(),
        8 => {
            let raw_u64 = r.read_u64().ok()?;
            P::from_crdt_value(&CrdtValue::U64(raw_u64))
                .or_else(|_| P::from_crdt_value(&CrdtValue::I64(raw_u64 as i64)))
                .ok()
        }
        _ => None,
    }
}
