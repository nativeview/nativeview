//! Pluggable [`RpcCodec`] seam and default [`CborCodec`] (`minicbor`, `application/cbor`) backed
//! by [`nativeview_codec::cbor::validate_cbor`]'s zero-allocation iterative RFC 8949 validator.

use minicbor::{Decode, Decoder, Encode, Encoder};
use nativeview_codec::cbor::CborValidationError;

use crate::status::CodecError;
use crate::transport::{MaybeSend, MaybeSync};

pub use nativeview_codec::cbor::CborLimits;

/// Standard RFC 8949 media type for CBOR RPC payloads.
pub const CONTENT_TYPE_CBOR: &str = "application/cbor";

/// Media-type identity for an [`RpcCodec`] implementation (non-generic so `C::CONTENT_TYPE`
/// resolves without turbofish or dummy `RpcCodec<()>` bounds).
pub trait CodecFormat: Clone + MaybeSend + MaybeSync + 'static {
    /// MIME media type sent in the HTTP `Content-Type` header (e.g. `"application/cbor"`).
    const CONTENT_TYPE: &'static str;
}

/// Pluggable binary payload codec trait (`CborCodec` by default; `prost`/`buffa` plug in cleanly).
pub trait RpcCodec<T>: CodecFormat {
    /// Encodes `value` into `buf` without clearing existing capacity (caller clears `buf` to reuse).
    fn encode_into(&self, value: &T, buf: &mut Vec<u8>) -> Result<(), CodecError>;

    /// Validates ingress bounds and decodes `bytes` into `T`.
    fn decode_bounded(&self, bytes: &[u8]) -> Result<T, CodecError>;
}

/// Default schema-evolvable CBOR payload codec backed by `minicbor` (`application/cbor`).
///
/// # Examples
///
/// ```rust
/// use nativeview_rpc::{CborCodec, RpcCodec};
///
/// let codec = CborCodec::default();
/// let mut buf = Vec::new();
/// codec.encode_into(&42u32, &mut buf).unwrap();
/// let decoded: u32 = codec.decode_bounded(&buf).unwrap();
/// assert_eq!(decoded, 42);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CborCodec {
    /// Ingress size, depth, collection length, and total-item bounds checked before decoding.
    pub limits: CborLimits,
}

impl CborCodec {
    /// Creates a [`CborCodec`] enforcing the given [`CborLimits`].
    #[inline]
    pub const fn new(limits: CborLimits) -> Self {
        Self { limits }
    }
}

impl CodecFormat for CborCodec {
    const CONTENT_TYPE: &'static str = CONTENT_TYPE_CBOR;
}

impl<T> RpcCodec<T> for CborCodec
where
    T: Encode<()> + for<'b> Decode<'b, ()>,
{
    #[inline]
    fn encode_into(&self, value: &T, buf: &mut Vec<u8>) -> Result<(), CodecError> {
        let mut encoder = Encoder::new(buf);
        value
            .encode(&mut encoder, &mut ())
            .map_err(|err| CodecError::Encode(err.to_string()))
    }

    #[inline]
    fn decode_bounded(&self, bytes: &[u8]) -> Result<T, CodecError> {
        validate_cbor(bytes, self.limits)?;
        let mut decoder = Decoder::new(bytes);
        let value = decoder
            .decode::<T>()
            .map_err(|err| CodecError::Decode(err.to_string()))?;
        if decoder.position() != bytes.len() {
            return Err(CodecError::TrailingBytes(bytes.len() - decoder.position()));
        }
        Ok(value)
    }
}

#[inline]
fn map_cbor_err(err: CborValidationError) -> CodecError {
    match err {
        CborValidationError::MaxBytesExceeded { max, .. } => CodecError::MaxBytesExceeded(max),
        CborValidationError::MaxDepthExceeded(max) => CodecError::MaxDepthExceeded(max),
        CborValidationError::MaxCollectionLenExceeded(max) => {
            CodecError::MaxCollectionLenExceeded(max)
        }
        CborValidationError::MaxItemsExceeded(max) => CodecError::MaxItemsExceeded(max),
        CborValidationError::TrailingBytes(n) => CodecError::TrailingBytes(n),
        CborValidationError::UnexpectedBreak => CodecError::UnexpectedBreak,
        CborValidationError::UnclosedIndefinite => CodecError::UnclosedIndefinite,
        CborValidationError::Malformed(msg) => CodecError::Decode(msg.to_owned()),
    }
}

/// Iterative, zero-allocation RFC 8949 CBOR ingress validator enforcing payload size, nesting
/// depth (including empty containers and CBOR tags), definite & indefinite collection length,
/// total item count, indefinite-container break parity, UTF-8 validity, and exact EOF before
/// `minicbor::decode` executes.
#[inline]
pub fn validate_cbor(bytes: &[u8], limits: CborLimits) -> Result<(), CodecError> {
    nativeview_codec::cbor::validate_cbor(bytes, limits).map_err(map_cbor_err)
}
