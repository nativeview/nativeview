use crate::DecodeError;
use crate::value::{
    BinValueView, BinWriter, NvValueRef, NvValueTag, NvValueTree, encode_bin_value,
};

use super::codec::{HybridCodec, encode_to_vec};

/// Owned dynamic value (`NvValue` in a hybrid spec), held as one validated `NvBinValue`.
///
/// Every constructor validates (or produces) exactly one well-formed value, so encoders embed the
/// bytes verbatim and [`as_view`](Self::as_view) never re-validates. The default is `null`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NvHybridValue {
    bytes: Vec<u8>,
}

impl Default for NvHybridValue {
    #[inline]
    fn default() -> Self {
        Self::null()
    }
}

impl NvHybridValue {
    /// Creates an owned `null` dynamic value.
    #[inline]
    pub fn null() -> Self {
        Self {
            bytes: vec![NvValueTag::Null as u8],
        }
    }

    /// Validates `bytes` as exactly one `NvBinValue`.
    pub fn from_bin(bytes: Vec<u8>) -> Result<Self, DecodeError> {
        BinValueView::parse(&bytes)?;
        Ok(Self { bytes })
    }

    /// Clones a validated [`BinValueView`] into an owned [`NvHybridValue`].
    #[inline]
    pub fn from_view(view: BinValueView<'_>) -> Self {
        Self {
            bytes: view.as_raw_bytes().to_vec(),
        }
    }

    /// Encodes a C `NvValue` tree. `encode_bin_value` checks the tree as it walks it (tags,
    /// UTF-8, pointers, depth), so its output is one well-formed value without a re-parse.
    pub fn from_ffi_ref(value: NvValueRef<'_>) -> Result<Self, DecodeError> {
        let mut w = BinWriter::with_capacity(64);
        encode_bin_value(value, &mut w);
        Ok(Self { bytes: w.finish()? })
    }

    /// Encodes any hybrid type as a dynamic value.
    pub fn encode<T: HybridCodec>(value: &T) -> Result<Self, DecodeError> {
        Self::from_bin(encode_to_vec(value)?)
    }

    /// Borrows this value as a zero-copy [`BinValueView`] without re-validating.
    #[inline]
    pub fn as_view(&self) -> BinValueView<'_> {
        BinValueView::from_validated(&self.bytes)
    }

    /// Returns the validated `NvBinValue` wire bytes.
    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Consumes `self` and returns the underlying validated `NvBinValue` byte vector.
    #[inline]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// The value as a C `NvValue` tree borrowing `self`.
    #[inline]
    pub fn to_tree(&self) -> NvValueTree<'_> {
        NvValueTree::new(self.as_view())
    }
}

impl crate::codec::NvEncode for NvHybridValue {
    #[inline]
    fn encode<W: crate::codec::ByteSink + ?Sized>(
        &self,
        w: &mut W,
    ) -> Result<(), crate::codec::CodecError> {
        w.put_bytes_max(&self.bytes, crate::codec::DEFAULT_MAX_BYTES)
    }
}

impl crate::codec::NvDecode for NvHybridValue {
    const MIN_ENCODED_BYTES: usize = 5;

    #[inline]
    fn decode(r: &mut crate::codec::ByteReader<'_>) -> Result<Self, crate::codec::CodecError> {
        let raw = r.read_bytes(crate::codec::DEFAULT_MAX_BYTES)?;
        Self::from_bin(raw.to_vec()).map_err(|err| match err {
            DecodeError::Truncated => crate::codec::CodecError::Truncated {
                needed: 1,
                remaining: 0,
            },
            DecodeError::InvalidUtf8 => crate::codec::CodecError::InvalidUtf8,
            DecodeError::TrailingBytes(n) => crate::codec::CodecError::TrailingBytes(n),
            DecodeError::MaxDepthExceeded => crate::codec::CodecError::DepthExceeded { max: 64 },
            _ => crate::codec::CodecError::BadMagic,
        })
    }
}
