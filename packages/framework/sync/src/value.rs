//! Value encoding for [`crate::SyncDoc`] slots: primitives map directly onto zero-overhead
//! [`CrdtValue`] variants, while schema-evolvable user structs/enums encode via bounded
//! RFC 8949 CBOR (`minicbor`) into [`CrdtValue::Bytes`].

use minicbor::{Decode, Decoder, Encode, Encoder};
use nativeview_codec::{canonical_f32_bits, canonical_f64_bits};
use nativeview_interop::crdt::CrdtValue;

use crate::error::SyncError;

/// Default maximum encoded CBOR payload size for structured sync values (`1 MiB`).
pub const MAX_SYNC_CBOR_BYTES: usize = 1024 * 1024;
/// Maximum CBOR nesting depth accepted at untrusted sync ingress.
pub const MAX_SYNC_CBOR_DEPTH: usize = 64;
/// Maximum definite or indefinite CBOR array/map element count accepted at ingress.
pub const MAX_SYNC_CBOR_COLLECTION_LEN: usize = 65_536;
/// Maximum total CBOR data items accepted per value payload.
pub const MAX_SYNC_CBOR_ITEMS: usize = 131_072;

const MAX_FRAME_COUNT: u64 = (1u64 << 61) - 1;
const KIND_DEFINITE: u64 = 0 << 61;
const KIND_INDEF_ARRAY: u64 = 1 << 61;
const KIND_INDEF_MAP_KEY: u64 = 2 << 61;
const KIND_INDEF_MAP_VAL: u64 = 3 << 61;
const KIND_MASK: u64 = 3 << 61;
const COUNT_MASK: u64 = MAX_FRAME_COUNT;

/// Conversion between typed Rust values and wire-portable [`CrdtValue`].
///
/// Primitives (`()`, `bool`, `u32`, `u64`, `i64`, `f32`, `f64`, `String`, `Vec<u8>`) map
/// directly to [`CrdtValue`] variants with zero wrapper overhead. User structs/enums deriving
/// `minicbor::Encode + minicbor::Decode` use [`CborSync<T>`] or [`crate::impl_sync_value_cbor!`].
pub trait SyncValue: Sized {
    /// Encodes `self` into a wire-portable [`CrdtValue`].
    fn to_crdt_value(&self) -> Result<CrdtValue, SyncError>;
    /// Decodes a value of type `Self` from a wire-portable [`CrdtValue`].
    fn from_crdt_value(val: &CrdtValue) -> Result<Self, SyncError>;
}

impl SyncValue for CrdtValue {
    #[inline]
    fn to_crdt_value(&self) -> Result<CrdtValue, SyncError> {
        Ok(self.clone())
    }

    #[inline]
    fn from_crdt_value(val: &CrdtValue) -> Result<Self, SyncError> {
        Ok(val.clone())
    }
}

impl SyncValue for () {
    #[inline]
    fn to_crdt_value(&self) -> Result<CrdtValue, SyncError> {
        Ok(CrdtValue::Unit)
    }

    #[inline]
    fn from_crdt_value(val: &CrdtValue) -> Result<Self, SyncError> {
        match val {
            CrdtValue::Unit => Ok(()),
            _ => Err(SyncError::InvalidValue("expected CrdtValue::Unit")),
        }
    }
}

impl SyncValue for bool {
    #[inline]
    fn to_crdt_value(&self) -> Result<CrdtValue, SyncError> {
        Ok(CrdtValue::Bool(*self))
    }

    #[inline]
    fn from_crdt_value(val: &CrdtValue) -> Result<Self, SyncError> {
        match val {
            CrdtValue::Bool(v) => Ok(*v),
            _ => Err(SyncError::InvalidValue("expected CrdtValue::Bool")),
        }
    }
}

impl SyncValue for u32 {
    #[inline]
    fn to_crdt_value(&self) -> Result<CrdtValue, SyncError> {
        Ok(CrdtValue::U32(*self))
    }

    #[inline]
    fn from_crdt_value(val: &CrdtValue) -> Result<Self, SyncError> {
        match val {
            CrdtValue::U32(v) => Ok(*v),
            _ => Err(SyncError::InvalidValue("expected CrdtValue::U32")),
        }
    }
}

impl SyncValue for u64 {
    #[inline]
    fn to_crdt_value(&self) -> Result<CrdtValue, SyncError> {
        Ok(CrdtValue::U64(*self))
    }

    #[inline]
    fn from_crdt_value(val: &CrdtValue) -> Result<Self, SyncError> {
        match val {
            CrdtValue::U64(v) => Ok(*v),
            _ => Err(SyncError::InvalidValue("expected CrdtValue::U64")),
        }
    }
}

impl SyncValue for i64 {
    #[inline]
    fn to_crdt_value(&self) -> Result<CrdtValue, SyncError> {
        Ok(CrdtValue::I64(*self))
    }

    #[inline]
    fn from_crdt_value(val: &CrdtValue) -> Result<Self, SyncError> {
        match val {
            CrdtValue::I64(v) => Ok(*v),
            _ => Err(SyncError::InvalidValue("expected CrdtValue::I64")),
        }
    }
}

impl SyncValue for f32 {
    #[inline]
    fn to_crdt_value(&self) -> Result<CrdtValue, SyncError> {
        Ok(CrdtValue::U32(canonical_f32_bits(*self)))
    }

    #[inline]
    fn from_crdt_value(val: &CrdtValue) -> Result<Self, SyncError> {
        match val {
            CrdtValue::U32(bits) => Ok(f32::from_bits(canonical_f32_bits(f32::from_bits(*bits)))),
            _ => Err(SyncError::InvalidValue("expected canonical f32 bits in CrdtValue::U32")),
        }
    }
}

impl SyncValue for f64 {
    #[inline]
    fn to_crdt_value(&self) -> Result<CrdtValue, SyncError> {
        Ok(CrdtValue::U64(canonical_f64_bits(*self)))
    }

    #[inline]
    fn from_crdt_value(val: &CrdtValue) -> Result<Self, SyncError> {
        match val {
            CrdtValue::U64(bits) => Ok(f64::from_bits(canonical_f64_bits(f64::from_bits(*bits)))),
            _ => Err(SyncError::InvalidValue("expected canonical f64 bits in CrdtValue::U64")),
        }
    }
}

impl SyncValue for String {
    #[inline]
    fn to_crdt_value(&self) -> Result<CrdtValue, SyncError> {
        Ok(CrdtValue::Utf8(self.clone()))
    }

    #[inline]
    fn from_crdt_value(val: &CrdtValue) -> Result<Self, SyncError> {
        match val {
            CrdtValue::Utf8(s) => Ok(s.clone()),
            _ => Err(SyncError::InvalidValue("expected CrdtValue::Utf8")),
        }
    }
}

impl SyncValue for Vec<u8> {
    #[inline]
    fn to_crdt_value(&self) -> Result<CrdtValue, SyncError> {
        Ok(CrdtValue::Bytes(self.clone()))
    }

    #[inline]
    fn from_crdt_value(val: &CrdtValue) -> Result<Self, SyncError> {
        match val {
            CrdtValue::Bytes(b) => Ok(b.clone()),
            _ => Err(SyncError::InvalidValue("expected CrdtValue::Bytes")),
        }
    }
}

/// Transparent adapter allowing any `minicbor::Encode + Decode` type to implement [`SyncValue`]
/// via bounded RFC 8949 CBOR inside [`CrdtValue::Bytes`].
#[repr(transparent)]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CborSync<T>(
    /// Wrapped CBOR-serializable value.
    pub T,
);

impl<T> SyncValue for CborSync<T>
where
    T: Encode<()> + for<'b> Decode<'b, ()>,
{
    #[inline]
    fn to_crdt_value(&self) -> Result<CrdtValue, SyncError> {
        encode_cbor_crdt_value(&self.0)
    }

    #[inline]
    fn from_crdt_value(val: &CrdtValue) -> Result<Self, SyncError> {
        decode_cbor_crdt_value(val).map(Self)
    }
}

/// Encodes a `minicbor::Encode` struct/enum directly into [`CrdtValue::Bytes`].
pub fn encode_cbor_crdt_value<T: Encode<()>>(value: &T) -> Result<CrdtValue, SyncError> {
    let mut buf = Vec::new();
    let mut enc = Encoder::new(&mut buf);
    value
        .encode(&mut enc, &mut ())
        .map_err(|e| SyncError::CborEncode(e.to_string()))?;
    if buf.len() > MAX_SYNC_CBOR_BYTES {
        return Err(SyncError::PayloadTooLarge {
            kind: "cbor_value",
            len: buf.len(),
            max: MAX_SYNC_CBOR_BYTES,
        });
    }
    Ok(CrdtValue::Bytes(buf))
}

/// Validates CBOR resource limits (size, depth, collection length, total items, UTF-8, exact EOF)
/// with zero heap allocation before decoding `T` from [`CrdtValue::Bytes`].
pub fn decode_cbor_crdt_value<T: for<'b> Decode<'b, ()>>(
    val: &CrdtValue,
) -> Result<T, SyncError> {
    let CrdtValue::Bytes(bytes) = val else {
        return Err(SyncError::InvalidValue("expected CBOR payload in CrdtValue::Bytes"));
    };
    decode_cbor_bounded(bytes, MAX_SYNC_CBOR_BYTES)
}

/// Validates and decodes a bounded RFC 8949 CBOR byte slice (used for user structs and
/// bounded `PresenceEntry` metadata).
pub fn decode_cbor_bounded<T: for<'b> Decode<'b, ()>>(
    bytes: &[u8],
    max_bytes: usize,
) -> Result<T, SyncError> {
    validate_cbor_slice(bytes, max_bytes)?;
    let mut decoder = Decoder::new(bytes);
    let value = decoder
        .decode::<T>()
        .map_err(|e| SyncError::CborDecode(e.to_string()))?;
    if decoder.position() != bytes.len() {
        return Err(SyncError::CborDecode(format!(
            "trailing CBOR bytes: {}",
            bytes.len() - decoder.position()
        )));
    }
    Ok(value)
}

/// Implements [`SyncValue`] for one or more `minicbor::Encode + Decode` domain structs/enums.
#[macro_export]
macro_rules! impl_sync_value_cbor {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl $crate::SyncValue for $ty {
                #[inline]
                fn to_crdt_value(
                    &self,
                ) -> ::core::result::Result<$crate::CrdtValue, $crate::SyncError> {
                    $crate::encode_cbor_crdt_value(self)
                }

                #[inline]
                fn from_crdt_value(
                    val: &$crate::CrdtValue,
                ) -> ::core::result::Result<Self, $crate::SyncError> {
                    $crate::decode_cbor_crdt_value(val)
                }
            }
        )+
    };
}

/// Zero-allocation iterative RFC 8949 CBOR ingress validator guarding against OOM / stack
/// exhaustion attacks prior to calling `minicbor::Decoder`.
pub fn validate_cbor_slice(bytes: &[u8], max_bytes: usize) -> Result<(), SyncError> {
    if bytes.len() > max_bytes {
        return Err(SyncError::PayloadTooLarge {
            kind: "cbor_value",
            len: bytes.len(),
            max: max_bytes,
        });
    }
    if bytes.is_empty() {
        return Err(SyncError::CborDecode("empty CBOR payload".to_owned()));
    }

    let mut stack = [0u64; MAX_SYNC_CBOR_DEPTH];
    let mut depth = 0usize;
    let mut total_items = 0usize;
    let mut root_complete = false;
    let mut pos = 0usize;
    let len = bytes.len();

    while !(depth == 0 && root_complete) {
        if pos >= len {
            return Err(SyncError::CborDecode("unexpected end of CBOR input".to_owned()));
        }
        let ib = bytes[pos];
        pos += 1;

        if ib == 0xff {
            if depth == 0 {
                return Err(SyncError::CborDecode("unexpected CBOR break byte".to_owned()));
            }
            match stack[depth - 1] & KIND_MASK {
                KIND_INDEF_ARRAY | KIND_INDEF_MAP_KEY => {
                    depth -= 1;
                    advance_cbor_parent(&mut stack, &mut depth, &mut root_complete);
                }
                _ => {
                    return Err(SyncError::CborDecode(
                        "invalid CBOR break byte in container".to_owned(),
                    ));
                }
            }
            continue;
        }

        if depth > 0 {
            let top = stack[depth - 1];
            let kind = top & KIND_MASK;
            if kind == KIND_INDEF_ARRAY || kind == KIND_INDEF_MAP_KEY {
                let count = (top & COUNT_MASK) + 1;
                if count > MAX_SYNC_CBOR_COLLECTION_LEN as u64 {
                    return Err(SyncError::CborDecode("CBOR collection length exceeded".to_owned()));
                }
                stack[depth - 1] = kind | count;
            }
        }

        total_items += 1;
        if total_items > MAX_SYNC_CBOR_ITEMS {
            return Err(SyncError::CborDecode("CBOR item budget exceeded".to_owned()));
        }

        let major = ib >> 5;
        let ai = ib & 0x1f;
        match major {
            0 | 1 => {
                skip_cbor_arg(len, &mut pos, ai)?;
                advance_cbor_parent(&mut stack, &mut depth, &mut root_complete);
            }
            2 | 3 => {
                if ai == 31 {
                    skip_indef_cbor_string(bytes, &mut pos, major, &mut total_items)?;
                } else {
                    let slen = read_cbor_len(bytes, &mut pos, ai)?;
                    if len - pos < slen {
                        return Err(SyncError::CborDecode("truncated CBOR string".to_owned()));
                    }
                    if major == 3 && core::str::from_utf8(&bytes[pos..pos + slen]).is_err() {
                        return Err(SyncError::CborDecode("invalid UTF-8 in CBOR text".to_owned()));
                    }
                    pos += slen;
                }
                advance_cbor_parent(&mut stack, &mut depth, &mut root_complete);
            }
            4 => {
                if depth >= MAX_SYNC_CBOR_DEPTH {
                    return Err(SyncError::CborDecode("CBOR max depth exceeded".to_owned()));
                }
                if ai == 31 {
                    stack[depth] = KIND_INDEF_ARRAY;
                    depth += 1;
                } else {
                    let count = read_cbor_u64(bytes, &mut pos, ai)?;
                    if count > MAX_SYNC_CBOR_COLLECTION_LEN as u64 {
                        return Err(SyncError::CborDecode("CBOR array too large".to_owned()));
                    }
                    if count == 0 {
                        advance_cbor_parent(&mut stack, &mut depth, &mut root_complete);
                    } else {
                        stack[depth] = KIND_DEFINITE | count;
                        depth += 1;
                    }
                }
            }
            5 => {
                if depth >= MAX_SYNC_CBOR_DEPTH {
                    return Err(SyncError::CborDecode("CBOR max depth exceeded".to_owned()));
                }
                if ai == 31 {
                    stack[depth] = KIND_INDEF_MAP_KEY;
                    depth += 1;
                } else {
                    let pairs = read_cbor_u64(bytes, &mut pos, ai)?;
                    if pairs > MAX_SYNC_CBOR_COLLECTION_LEN as u64 {
                        return Err(SyncError::CborDecode("CBOR map too large".to_owned()));
                    }
                    let rem = pairs.saturating_mul(2);
                    if rem == 0 {
                        advance_cbor_parent(&mut stack, &mut depth, &mut root_complete);
                    } else {
                        stack[depth] = KIND_DEFINITE | rem;
                        depth += 1;
                    }
                }
            }
            6 => {
                if depth >= MAX_SYNC_CBOR_DEPTH {
                    return Err(SyncError::CborDecode("CBOR max depth exceeded".to_owned()));
                }
                skip_cbor_arg(len, &mut pos, ai)?;
                stack[depth] = KIND_DEFINITE | 1;
                depth += 1;
            }
            7 => {
                if ai == 24 {
                    if pos >= len || bytes[pos] < 32 {
                        return Err(SyncError::CborDecode("invalid CBOR simple value".to_owned()));
                    }
                    pos += 1;
                } else {
                    skip_cbor_arg(len, &mut pos, ai)?;
                }
                advance_cbor_parent(&mut stack, &mut depth, &mut root_complete);
            }
            _ => return Err(SyncError::CborDecode("invalid CBOR major type".to_owned())),
        }
    }

    if pos != len {
        return Err(SyncError::CborDecode(format!(
            "trailing CBOR bytes: {}",
            len - pos
        )));
    }
    Ok(())
}

fn skip_indef_cbor_string(
    bytes: &[u8],
    pos: &mut usize,
    major: u8,
    total_items: &mut usize,
) -> Result<(), SyncError> {
    let len = bytes.len();
    loop {
        if *pos >= len {
            return Err(SyncError::CborDecode("unclosed indefinite CBOR string".to_owned()));
        }
        let cb = bytes[*pos];
        *pos += 1;
        if cb == 0xff {
            return Ok(());
        }
        let cm = cb >> 5;
        let cai = cb & 0x1f;
        if cm != major || cai == 31 {
            return Err(SyncError::CborDecode("invalid indefinite CBOR chunk".to_owned()));
        }
        let clen = read_cbor_len(bytes, pos, cai)?;
        if len - *pos < clen {
            return Err(SyncError::CborDecode("truncated indefinite CBOR chunk".to_owned()));
        }
        if major == 3 && core::str::from_utf8(&bytes[*pos..*pos + clen]).is_err() {
            return Err(SyncError::CborDecode("invalid UTF-8 in CBOR text".to_owned()));
        }
        *pos += clen;
        *total_items += 1;
        if *total_items > MAX_SYNC_CBOR_ITEMS {
            return Err(SyncError::CborDecode("CBOR item budget exceeded".to_owned()));
        }
    }
}

#[inline]
fn skip_cbor_arg(total_len: usize, pos: &mut usize, ai: u8) -> Result<(), SyncError> {
    let extra = match ai {
        0..=23 => 0usize,
        24 => 1,
        25 => 2,
        26 => 4,
        27 => 8,
        _ => return Err(SyncError::CborDecode("reserved CBOR additional info".to_owned())),
    };
    if total_len - *pos < extra {
        return Err(SyncError::CborDecode("unexpected end of CBOR input".to_owned()));
    }
    *pos += extra;
    Ok(())
}

#[inline]
fn read_cbor_u64(bytes: &[u8], pos: &mut usize, ai: u8) -> Result<u64, SyncError> {
    let rem = &bytes[*pos..];
    match ai {
        0..=23 => Ok(u64::from(ai)),
        24 => {
            let b = *rem
                .first()
                .ok_or_else(|| SyncError::CborDecode("truncated CBOR u8".to_owned()))?;
            *pos += 1;
            Ok(u64::from(b))
        }
        25 => {
            let chunk: [u8; 2] = rem
                .get(..2)
                .and_then(|s| s.try_into().ok())
                .ok_or_else(|| SyncError::CborDecode("truncated CBOR u16".to_owned()))?;
            *pos += 2;
            Ok(u64::from(u16::from_be_bytes(chunk)))
        }
        26 => {
            let chunk: [u8; 4] = rem
                .get(..4)
                .and_then(|s| s.try_into().ok())
                .ok_or_else(|| SyncError::CborDecode("truncated CBOR u32".to_owned()))?;
            *pos += 4;
            Ok(u64::from(u32::from_be_bytes(chunk)))
        }
        27 => {
            let chunk: [u8; 8] = rem
                .get(..8)
                .and_then(|s| s.try_into().ok())
                .ok_or_else(|| SyncError::CborDecode("truncated CBOR u64".to_owned()))?;
            *pos += 8;
            Ok(u64::from_be_bytes(chunk))
        }
        _ => Err(SyncError::CborDecode("reserved CBOR additional info".to_owned())),
    }
}

#[inline]
fn read_cbor_len(bytes: &[u8], pos: &mut usize, ai: u8) -> Result<usize, SyncError> {
    let raw = read_cbor_u64(bytes, pos, ai)?;
    usize::try_from(raw)
        .map_err(|_| SyncError::CborDecode("CBOR length exceeds addressable size".to_owned()))
}

#[inline]
fn advance_cbor_parent(
    stack: &mut [u64; MAX_SYNC_CBOR_DEPTH],
    depth: &mut usize,
    root_complete: &mut bool,
) {
    while *depth > 0 {
        let top = stack[*depth - 1];
        match top & KIND_MASK {
            KIND_DEFINITE => {
                let rem = (top & COUNT_MASK) - 1;
                if rem == 0 {
                    *depth -= 1;
                } else {
                    stack[*depth - 1] = KIND_DEFINITE | rem;
                    return;
                }
            }
            KIND_INDEF_ARRAY => return,
            KIND_INDEF_MAP_KEY => {
                stack[*depth - 1] = KIND_INDEF_MAP_VAL | (top & COUNT_MASK);
                return;
            }
            KIND_INDEF_MAP_VAL => {
                stack[*depth - 1] = KIND_INDEF_MAP_KEY | (top & COUNT_MASK);
                return;
            }
            _ => {
                *depth = 0;
                *root_complete = true;
                return;
            }
        }
    }
    *root_complete = true;
}
