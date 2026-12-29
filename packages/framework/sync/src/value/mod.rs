//! Value encoding for [`crate::SyncDoc`] slots: primitives map directly onto zero-overhead
//! [`CrdtValue`] variants, while schema-evolvable user structs/enums encode via bounded
//! RFC 8949 CBOR (`minicbor`) into [`CrdtValue::Bytes`].

mod cbor;

use minicbor::{Decode, Decoder, Encode, Encoder};
use nativeview_codec::{canonical_f32_bits, canonical_f64_bits};
use nativeview_crdt::CrdtValue;

pub use cbor::{
    MAX_SYNC_CBOR_BYTES, MAX_SYNC_CBOR_COLLECTION_LEN, MAX_SYNC_CBOR_DEPTH, MAX_SYNC_CBOR_ITEMS,
    validate_cbor_slice,
};

use crate::error::SyncError;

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
            _ => Err(SyncError::InvalidValue(
                "expected canonical f32 bits in CrdtValue::U32",
            )),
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
            _ => Err(SyncError::InvalidValue(
                "expected canonical f64 bits in CrdtValue::U64",
            )),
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
        return Err(SyncError::InvalidValue(
            "expected CBOR payload in CrdtValue::Bytes",
        ));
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
