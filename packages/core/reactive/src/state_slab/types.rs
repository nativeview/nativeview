//! Snapshot error and hydration report types for [`super::StateSlab`].

use nativeview_abi::codec::CodecError;

/// Errors produced when validating or loading a [`super::StateSlab`] snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotError {
    /// Input buffer was shorter than the minimum header or declared payload size.
    TooShort,
    /// Snapshot header did not start with [`super::SNAPSHOT_MAGIC`].
    BadMagic,
    /// Snapshot format version is not supported by this build.
    UnsupportedVersion(u32),
    /// `XXH64` integrity checksum did not match the snapshot payload.
    ChecksumMismatch,
    /// A slot header's `(offset, len)` exceeded the snapshot's word or byte pool bounds.
    BoundsOutOfRange,
    /// A slot header record could not be decoded cleanly.
    CorruptSlotHeader,
}

impl SnapshotError {
    /// Returns a static diagnostic description of this snapshot error.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TooShort => "StateSlab snapshot truncated",
            Self::BadMagic => "StateSlab snapshot bad magic",
            Self::UnsupportedVersion(_) => "unsupported StateSlab snapshot version",
            Self::ChecksumMismatch => "StateSlab snapshot XXH64 checksum mismatch",
            Self::BoundsOutOfRange => "StateSlab snapshot slot offset/len out of range",
            Self::CorruptSlotHeader => "StateSlab snapshot corrupt slot header",
        }
    }
}

impl core::fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnsupportedVersion(v) => write!(f, "unsupported StateSlab snapshot version {v}"),
            _ => f.write_str(self.as_str()),
        }
    }
}

impl std::error::Error for SnapshotError {}

impl From<CodecError> for SnapshotError {
    #[inline]
    fn from(e: CodecError) -> Self {
        match e {
            CodecError::Truncated { .. } => Self::TooShort,
            CodecError::BadMagic => Self::BadMagic,
            _ => Self::CorruptSlotHeader,
        }
    }
}

/// Telemetry summarizing how a snapshot or hot-reload archive hydrated mounted signals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HydrationReport {
    /// Slots adopted verbatim from the staged snapshot or base archive.
    pub adopted: usize,
    /// Slots adopted from the incoming side of a 3-way merge.
    pub adopted_incoming: usize,
    /// 3-way merge conflicts resolved in favor of local state.
    pub conflicts_local: usize,
    /// 3-way merge conflicts resolved in favor of incoming state.
    pub conflicts_incoming: usize,
    /// Slots initialized with their Rust code default because no matching key existed.
    pub defaults_used: usize,
    /// Slots skipped because their persisted `TYPE_TAG` differed from the compiled type.
    pub type_mismatches: usize,
    /// Slots rejected because `FlatState::validate_slab_bytes` failed on persisted data.
    pub validation_failures: usize,
    /// Snapshot slots never claimed by any mounted signal during Frame-0 hydration.
    pub unclaimed_snapshot_slots: usize,
}
