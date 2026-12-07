//! Deterministic binary layout cache codec built on [`nativeview_codec`] and protected by a
//! 64-bit `XXH64` checksum.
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

use nativeview_codec::{ByteReader, ByteWriter};
use nativeview_hash::{Xxh64Hasher, xxh64};

use crate::geom::Pt;
use crate::overview::OverviewLayout;

/// Wire format version tag.
pub const FORMAT: &str = "nv-graph-layout/1";

/// Errors returned by [`decode`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodecError {
    /// Input buffer ended before the minimum required bytes or record fields.
    Truncated,
    /// Trailing 64-bit `XXH64` checksum did not match the payload bytes.
    ChecksumMismatch,
    /// Header line was missing its terminating `\n` delimiter.
    MissingHeaderLine,
    /// Header line bytes were not valid UTF-8.
    InvalidHeaderUtf8,
    /// Header line did not start with [`FORMAT`] followed by a space.
    InvalidFormatHeader,
    /// Payload ended before the 4-byte node count.
    MissingNodeCount,
    /// Declared node count overflowed byte-length calculation.
    NodeCountOverflow,
    /// Remaining payload bytes did not equal `node_count * 12`.
    PayloadLengthMismatch {
        /// Expected payload byte count.
        expected: usize,
        /// Actual remaining byte count.
        found: usize,
    },
    /// A decoded node had non-finite coordinates or a non-positive radius.
    InvalidNodeGeometry {
        /// 0-based index of the invalid node record.
        index: usize,
    },
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => f.write_str("truncated layout cache payload"),
            Self::ChecksumMismatch => f.write_str("layout cache XXH64 checksum mismatch"),
            Self::MissingHeaderLine => f.write_str("missing layout cache header newline"),
            Self::InvalidHeaderUtf8 => f.write_str("layout cache header is not valid UTF-8"),
            Self::InvalidFormatHeader => {
                write!(f, "layout cache header does not start with {FORMAT}")
            }
            Self::MissingNodeCount => f.write_str("missing layout cache node count"),
            Self::NodeCountOverflow => f.write_str("layout cache node count overflow"),
            Self::PayloadLengthMismatch { expected, found } => {
                write!(
                    f,
                    "layout cache body length mismatch: expected {expected} bytes, found {found}"
                )
            }
            Self::InvalidNodeGeometry { index } => {
                write!(
                    f,
                    "layout cache node {index} has non-finite coordinates or non-positive radius"
                )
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
    let mut writer = ByteWriter::with_capacity(header_len + 4 + n * 12 + 8);
    writer.write_raw(FORMAT.as_bytes());
    writer.write_u8(b' ');
    writer.write_raw(clean_key.as_bytes());
    writer.write_u8(b'\n');
    writer.write_u32(u32::try_from(n).unwrap_or(u32::MAX));
    for (p, &r) in layout.pos.iter().zip(&layout.radius).take(n) {
        writer.write_f32_raw(p.x);
        writer.write_f32_raw(p.y);
        writer.write_f32_raw(r);
    }
    let tag = xxh64(writer.as_slice(), 0);
    writer.write_u64(tag);
    writer.into_bytes()
}

/// Decodes and validates a layout cache buffer produced by [`encode`].
pub fn decode(bytes: &[u8]) -> Result<(String, OverviewLayout), CodecError> {
    if bytes.len() < 8 {
        return Err(CodecError::Truncated);
    }
    let (payload, tag_bytes) = bytes.split_at(bytes.len() - 8);
    let mut tag_reader = ByteReader::new(tag_bytes);
    let expected = tag_reader.read_u64().map_err(|_| CodecError::Truncated)?;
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
    let mut reader = ByteReader::new(&payload[nl + 1..]);
    let n = reader
        .read_u32()
        .map_err(|_| CodecError::MissingNodeCount)? as usize;
    let need = n.checked_mul(12).ok_or(CodecError::NodeCountOverflow)?;
    if reader.remaining() != need {
        return Err(CodecError::PayloadLengthMismatch {
            expected: need,
            found: reader.remaining(),
        });
    }
    let mut pos = Vec::with_capacity(n);
    let mut radius = Vec::with_capacity(n);
    for k in 0..n {
        let x = reader.read_f32_raw().map_err(|_| CodecError::Truncated)?;
        let y = reader.read_f32_raw().map_err(|_| CodecError::Truncated)?;
        let r = reader.read_f32_raw().map_err(|_| CodecError::Truncated)?;
        if !(x.is_finite() && y.is_finite() && r.is_finite() && r > 0.0) {
            return Err(CodecError::InvalidNodeGeometry { index: k });
        }
        pos.push(Pt::new(x, y));
        radius.push(r);
    }
    Ok((key.to_owned(), OverviewLayout { pos, radius }))
}
