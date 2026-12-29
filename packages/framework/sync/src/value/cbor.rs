//! Zero-allocation iterative RFC 8949 CBOR ingress validator for bounded sync values, delegating
//! to [`nativeview_codec::cbor::validate_cbor`].

use nativeview_codec::cbor::{CborLimits, CborValidationError};

use crate::error::SyncError;

/// Default maximum encoded CBOR payload size for structured sync values (`1 MiB`).
pub const MAX_SYNC_CBOR_BYTES: usize = 1024 * 1024;
/// Maximum CBOR nesting depth accepted at untrusted sync ingress.
pub const MAX_SYNC_CBOR_DEPTH: usize = 64;
/// Maximum definite or indefinite CBOR array/map element count accepted at ingress.
pub const MAX_SYNC_CBOR_COLLECTION_LEN: usize = 65_536;
/// Maximum total CBOR data items accepted per value payload.
pub const MAX_SYNC_CBOR_ITEMS: usize = 131_072;

/// Zero-allocation iterative RFC 8949 CBOR ingress validator guarding against OOM / stack
/// exhaustion attacks prior to calling `minicbor::Decoder`.
#[inline]
pub fn validate_cbor_slice(bytes: &[u8], max_bytes: usize) -> Result<(), SyncError> {
    let limits = CborLimits {
        max_bytes,
        max_depth: MAX_SYNC_CBOR_DEPTH,
        max_collection_len: MAX_SYNC_CBOR_COLLECTION_LEN,
        max_items: MAX_SYNC_CBOR_ITEMS,
    };
    nativeview_codec::cbor::validate_cbor(bytes, limits).map_err(|err| match err {
        CborValidationError::MaxBytesExceeded { len, max } => SyncError::PayloadTooLarge {
            kind: "cbor_value",
            len,
            max,
        },
        other => SyncError::CborDecode(other.to_string()),
    })
}
