//! Deterministic binary layout cache codec protected by a 64-bit `XXH64` checksum.
//!
//! Wire format:
//! - ASCII header line: `"nv-graph-layout/1 <sanitized-key>\n"`
//! - Node count: little-endian `u32`
//! - Node records (`count * 12` bytes): little-endian `f32` triples `(x, y, radius)`
//! - Integrity trailer: little-endian `u64` [`nativeview_hash::xxh64`] over all preceding bytes
//!
//! Equal layouts produce byte-for-byte equal encodings; [`decode`] rejects truncated, corrupted,
//! malformed, non-finite, or non-positive data.

use core::fmt;

use nativeview_hash::{Xxh64Hasher, xxh64};

use crate::geom::Pt;
use crate::overview::OverviewLayout;

/// Wire format version tag.
pub const FORMAT: &str = "nv-graph-layout/1";

/// Errors returned by [`decode`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodecError {
    Truncated,
    ChecksumMismatch,
    MissingHeaderLine,
    InvalidHeaderUtf8,
    InvalidFormatHeader,
    MissingNodeCount,
    NodeCountOverflow,
    PayloadLengthMismatch { expected: usize, found: usize },
    InvalidNodeGeometry { index: usize },
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => f.write_str("truncated layout cache payload"),
            Self::ChecksumMismatch => f.write_str("layout cache XXH64 checksum mismatch"),
            Self::MissingHeaderLine => f.write_str("missing layout cache header newline"),
            Self::InvalidHeaderUtf8 => f.write_str("layout cache header is not valid UTF-8"),
            Self::InvalidFormatHeader => write!(f, "layout cache header does not start with {FORMAT}"),
            Self::MissingNodeCount => f.write_str("missing layout cache node count"),
            Self::NodeCountOverflow => f.write_str("layout cache node count overflow"),
            Self::PayloadLengthMismatch { expected, found } => {
                write!(f, "layout cache body length mismatch: expected {expected} bytes, found {found}")
            }
            Self::InvalidNodeGeometry { index } => {
                write!(f, "layout cache node {index} has non-finite coordinates or non-positive radius")
            }
        }
    }
}

impl std::error::Error for CodecError {}

/// Computes a deterministic 64-bit `XXH64` digest of an [`OverviewLayout`].
pub fn layout_digest(layout: &OverviewLayout) -> u64 {
    let n = layout.pos.len().min(layout.radius.len());
    let mut hasher = Xxh64Hasher::new(0);
    hasher.update_u32(u32::try_from(n).unwrap_or(u32::MAX));
    for (p, &r) in layout.pos.iter().zip(&layout.radius).take(n) {
        hasher.update_f32(p.x);
        hasher.update_f32(p.y);
        hasher.update_f32(r);
    }
    hasher.digest()
}

/// Encodes `key` and `layout` into a deterministic self-checking byte buffer.
pub fn encode(key: &str, layout: &OverviewLayout) -> Vec<u8> {
    let clean_key = key.replace(['\n', '\r'], "_");
    let n = layout.pos.len().min(layout.radius.len());
    let header_len = FORMAT.len() + 1 + clean_key.len() + 1;
    let mut out = Vec::with_capacity(header_len + 4 + n * 12 + 8);
    out.extend_from_slice(FORMAT.as_bytes());
    out.push(b' ');
    out.extend_from_slice(clean_key.as_bytes());
    out.push(b'\n');
    out.extend_from_slice(&u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes());
    for (p, &r) in layout.pos.iter().zip(&layout.radius).take(n) {
        for x in [p.x, p.y, r] {
            out.extend_from_slice(&x.to_le_bytes());
        }
    }
    let tag = xxh64(&out, 0);
    out.extend_from_slice(&tag.to_le_bytes());
    out
}

/// Decodes and validates a layout cache buffer produced by [`encode`].
pub fn decode(bytes: &[u8]) -> Result<(String, OverviewLayout), CodecError> {
    if bytes.len() < 8 {
        return Err(CodecError::Truncated);
    }
    let (payload, tag_bytes) = bytes.split_at(bytes.len() - 8);
    let expected = u64::from_le_bytes([
        tag_bytes[0],
        tag_bytes[1],
        tag_bytes[2],
        tag_bytes[3],
        tag_bytes[4],
        tag_bytes[5],
        tag_bytes[6],
        tag_bytes[7],
    ]);
    if xxh64(payload, 0) != expected {
        return Err(CodecError::ChecksumMismatch);
    }
    let nl = payload
        .iter()
        .position(|&b| b == b'\n')
        .ok_or(CodecError::MissingHeaderLine)?;
    let head = core::str::from_utf8(&payload[..nl]).map_err(|_| CodecError::InvalidHeaderUtf8)?;
    let key = head
        .strip_prefix(FORMAT)
        .and_then(|k| k.strip_prefix(' '))
        .ok_or(CodecError::InvalidFormatHeader)?;
    let rest = &payload[nl + 1..];
    let n_bytes = rest.get(..4).ok_or(CodecError::MissingNodeCount)?;
    let n = u32::from_le_bytes([n_bytes[0], n_bytes[1], n_bytes[2], n_bytes[3]]) as usize;
    let body = &rest[4..];
    let need = n.checked_mul(12).ok_or(CodecError::NodeCountOverflow)?;
    if body.len() != need {
        return Err(CodecError::PayloadLengthMismatch {
            expected: need,
            found: body.len(),
        });
    }
    let read_f32 = |i: usize| f32::from_le_bytes([body[i], body[i + 1], body[i + 2], body[i + 3]]);
    let mut pos = Vec::with_capacity(n);
    let mut radius = Vec::with_capacity(n);
    for k in 0..n {
        let base = k * 12;
        let x = read_f32(base);
        let y = read_f32(base + 4);
        let r = read_f32(base + 8);
        if !(x.is_finite() && y.is_finite() && r.is_finite() && r > 0.0) {
            return Err(CodecError::InvalidNodeGeometry { index: k });
        }
        pos.push(Pt::new(x, y));
        radius.push(r);
    }
    Ok((key.to_owned(), OverviewLayout { pos, radius }))
}
