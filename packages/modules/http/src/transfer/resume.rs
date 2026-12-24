//! CBOR-encoded opaque `resume_token` for resumable disk downloads (`Range` + `If-Range`).

use minicbor::{Decode, Encode};

use crate::error::HttpError;

/// Serialized state captured by `pause_transfer` and consumed by `resume_transfer`.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct ResumeToken {
    /// Original target URL.
    #[n(0)]
    pub url: String,
    /// Optional `ETag` validator from the origin response.
    #[n(1)]
    pub etag: Option<String>,
    /// Optional `Last-Modified` validator from the origin response.
    #[n(2)]
    pub last_modified: Option<String>,
    /// Number of verified bytes already flushed to `temp_path`.
    #[n(3)]
    pub bytes_written: u64,
    /// Partial temporary file path on disk.
    #[n(4)]
    pub temp_path: String,
    /// Intended final destination path.
    #[n(5)]
    pub dest_path: String,
    /// Expected total bytes when known from `Content-Length` / `Content-Range`.
    #[n(6)]
    pub total_bytes: Option<u64>,
    /// Paused task of the system's transfer service that holds the bytes received so far.
    #[n(7)]
    pub service_task: Option<String>,
}

impl ResumeToken {
    /// Encodes this resume token to canonical CBOR bytes.
    pub fn encode_cbor(&self) -> Result<Vec<u8>, HttpError> {
        minicbor::to_vec(self)
            .map_err(|e| HttpError::Io(format!("failed to encode resume token: {e}")))
    }

    /// Decodes a [`ResumeToken`] from CBOR bytes produced by `pause_transfer`.
    pub fn decode_cbor(bytes: &[u8]) -> Result<Self, HttpError> {
        let token: Self = minicbor::decode(bytes)
            .map_err(|e| HttpError::MalformedResponse(format!("invalid resume token: {e}")))?;
        if token.url.is_empty() || token.temp_path.is_empty() || token.dest_path.is_empty() {
            return Err(HttpError::MalformedResponse(
                "resume token missing required url, temp_path, or dest_path".into(),
            ));
        }
        Ok(token)
    }

    /// Returns the RFC 9110 `If-Range` validator: a strong `ETag`, otherwise `Last-Modified`.
    ///
    /// Weak entity tags are skipped because `If-Range` never matches them.
    #[must_use]
    pub fn if_range_validator(&self) -> Option<&str> {
        self.etag
            .as_deref()
            .filter(|etag| !etag.starts_with("W/"))
            .or(self.last_modified.as_deref())
    }
}
