//! Compact binary `NVQP` v1 envelope codec for offline query persistence.
//!
//! Wire format (all little-endian via [`nativeview_codec`]):
//! - `[0..4]`   magic `"NVQP"`
//! - `[4]`      version `1u8` ([`NVQP_VERSION`])
//! - `[5..13]`  `buster_hash: u64` (`xxh64(buster.as_bytes(), NVQP_BUSTER_SEED)`)
//! - `[13..21]` `saved_at_ms: i64`
//! - `[21..29]` `max_age_ms: u64`
//! - `[29..33]` `payload_len: u32` (bounded by `MAX_PERSIST_PAYLOAD_BYTES`)
//! - `[33..]`   raw `NV0Q` v2 snapshot payload bytes (zero trailing bytes)

use core::fmt;

use nativeview_codec::{ByteReader, ByteWriter, CodecError};
use nativeview_hash::xxh64;

use crate::hydrate::DehydrateError;

/// Fixed 4-byte magic prefix for offline query persistence envelopes.
pub const NVQP_MAGIC: [u8; 4] = *b"NVQP";
/// Current `NVQP` binary persistence envelope version (`1`).
pub const NVQP_VERSION: u8 = 1;
/// Hard maximum byte length of the inner `NV0Q` payload inside an `NVQP` envelope (8 MiB).
pub const MAX_PERSIST_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;
/// Fixed header byte size (`4 magic + 1 ver + 8 buster + 8 saved_at + 8 max_age + 4 len = 33`).
pub const NVQP_HEADER_BYTES: usize = 33;
/// Hard maximum total byte size of an `NVQP` v1 envelope file or buffer.
pub const MAX_PERSIST_ENVELOPE_BYTES: usize = NVQP_HEADER_BYTES + MAX_PERSIST_PAYLOAD_BYTES;

const NVQP_BUSTER_SEED: u64 = 0x4E56_5150_4255_5354; // "NVQPBUST"

/// Failure returned when encoding, decoding, validating, saving, or loading offline query cache
/// snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersistError {
    /// Envelope buffer did not begin with the `"NVQP"` magic header.
    InvalidMagic,
    /// Envelope header version byte did not match [`NVQP_VERSION`].
    UnsupportedVersion(u8),
    /// Envelope buffer ended before all header or payload fields could be read.
    Truncated,
    /// Envelope contained unexpected trailing bytes after the `NV0Q` payload.
    TrailingBytes(usize),
    /// Envelope payload exceeded [`MAX_PERSIST_PAYLOAD_BYTES`].
    TooLarge(usize),
    /// Snapshot buster hash did not match the caller's expected cache buster string.
    BusterMismatch,
    /// Snapshot timestamp is negative or lies in the future relative to the current clock.
    ClockSkew {
        /// Timestamp recorded when the snapshot was saved.
        saved_at_ms: i64,
        /// Current clock timestamp observed during restore.
        now_ms: u64,
    },
    /// Snapshot exceeded its allowed `max_age_ms`.
    Expired {
        /// Elapsed milliseconds since `saved_at_ms`.
        age_ms: u64,
        /// Effective maximum allowed age in milliseconds.
        max_age_ms: u64,
    },
    /// Inner `NV0Q` v2 dehydration or hydration failed.
    Dehydrate(DehydrateError),
    /// Underlying [`crate::persist::QueryPersister`] backend I/O or codec error.
    Storage(String),
}

impl fmt::Display for PersistError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic => f.write_str("invalid NVQP persistence envelope magic"),
            Self::UnsupportedVersion(v) => {
                write!(f, "unsupported NVQP persistence envelope version {v}")
            }
            Self::Truncated => f.write_str("truncated NVQP persistence envelope"),
            Self::TrailingBytes(n) => {
                write!(f, "NVQP persistence envelope has {n} trailing byte(s)")
            }
            Self::TooLarge(n) => {
                write!(f, "NVQP persistence payload exceeds limit ({n} bytes)")
            }
            Self::BusterMismatch => f.write_str("NVQP cache buster mismatch"),
            Self::ClockSkew {
                saved_at_ms,
                now_ms,
            } => write!(
                f,
                "NVQP snapshot timestamp ({saved_at_ms} ms) is skewed relative to clock ({now_ms} ms)"
            ),
            Self::Expired { age_ms, max_age_ms } => write!(
                f,
                "NVQP snapshot expired ({age_ms} ms > max_age {max_age_ms} ms)"
            ),
            Self::Dehydrate(err) => write!(f, "NV0Q payload error: {err}"),
            Self::Storage(msg) => write!(f, "query persistence storage error: {msg}"),
        }
    }
}

impl std::error::Error for PersistError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Dehydrate(err) => Some(err),
            _ => None,
        }
    }
}

impl From<DehydrateError> for PersistError {
    #[inline]
    fn from(err: DehydrateError) -> Self {
        Self::Dehydrate(err)
    }
}

/// Computes the canonical 64-bit `xxh64` hash of an offline cache buster string.
#[inline]
pub fn buster_hash(buster: &str) -> u64 {
    xxh64(buster.as_bytes(), NVQP_BUSTER_SEED)
}

/// Zero-copy borrowed view of a decoded `NVQP` v1 persistence envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersistEnvelopeRef<'a> {
    /// Hashed cache buster string stored in the envelope.
    pub buster_hash: u64,
    /// Timestamp (milliseconds) recorded when the snapshot was persisted.
    pub saved_at_ms: i64,
    /// Maximum allowed age in milliseconds encoded in the envelope.
    pub max_age_ms: u64,
    /// Borrowed inner `NV0Q` v2 snapshot payload bytes.
    pub payload: &'a [u8],
}

/// Encodes an `NV0Q` payload and metadata into a single `NVQP` v1 binary envelope.
pub fn encode_persist_envelope(
    buster: &str,
    saved_at_ms: i64,
    max_age_ms: u64,
    nv0q_payload: &[u8],
) -> Result<Vec<u8>, PersistError> {
    if nv0q_payload.len() > MAX_PERSIST_PAYLOAD_BYTES {
        return Err(PersistError::TooLarge(nv0q_payload.len()));
    }
    let mut w = ByteWriter::with_capacity(NVQP_HEADER_BYTES + nv0q_payload.len());
    w.write_raw(&NVQP_MAGIC);
    w.write_u8(NVQP_VERSION);
    w.write_u64(buster_hash(buster));
    w.write_i64(saved_at_ms);
    w.write_u64(max_age_ms);
    w.write_bytes_max(nv0q_payload, MAX_PERSIST_PAYLOAD_BYTES)
        .map_err(|_| PersistError::TooLarge(nv0q_payload.len()))?;
    Ok(w.into_bytes())
}

/// Decodes and validates framing of an `NVQP` v1 binary envelope without copying the inner `NV0Q`
/// payload slice.
pub fn decode_persist_envelope(bytes: &[u8]) -> Result<PersistEnvelopeRef<'_>, PersistError> {
    if bytes.len() < NVQP_HEADER_BYTES {
        if bytes.len() >= NVQP_MAGIC.len() && bytes[..NVQP_MAGIC.len()] != NVQP_MAGIC {
            return Err(PersistError::InvalidMagic);
        }
        return Err(PersistError::Truncated);
    }
    let mut r = ByteReader::new(bytes);
    r.expect_magic(&NVQP_MAGIC)
        .map_err(|_| PersistError::InvalidMagic)?;
    let version = r.read_u8().map_err(|_| PersistError::Truncated)?;
    if version != NVQP_VERSION {
        return Err(PersistError::UnsupportedVersion(version));
    }
    let buster_hash = r.read_u64().map_err(|_| PersistError::Truncated)?;
    let saved_at_ms = r.read_i64().map_err(|_| PersistError::Truncated)?;
    let max_age_ms = r.read_u64().map_err(|_| PersistError::Truncated)?;
    let payload = r
        .read_bytes(MAX_PERSIST_PAYLOAD_BYTES)
        .map_err(|err| match err {
            CodecError::LenOverflow { len, .. } => PersistError::TooLarge(len),
            _ => PersistError::Truncated,
        })?;
    if r.remaining() != 0 {
        return Err(PersistError::TrailingBytes(r.remaining()));
    }
    Ok(PersistEnvelopeRef {
        buster_hash,
        saved_at_ms,
        max_age_ms,
        payload,
    })
}
