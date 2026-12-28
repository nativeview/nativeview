//! Typed error model and [`NvModStatus`] mapping for `nativeview-updater`.

use core::fmt;

use nativeview_abi::NvModStatus;

/// Errors produced by update discovery, verification, staging, OTA slot management, and apply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdaterError {
    /// Input argument, URL, version, or manifest structure is invalid.
    InvalidArg(String),
    /// Runtime updater configuration (`nv_updater_config.json`) is missing required fields or invalid.
    InvalidConfig(String),
    /// Manifest or payload exceeds configured `UPDATER_POLICY` byte limits.
    PayloadTooLarge {
        /// Actual byte length encountered.
        actual: u64,
        /// Hard policy maximum in bytes.
        max: u64,
    },
    /// Ed25519 signature verification failed or no trusted key matched `key_id`.
    InvalidSignature(String),
    /// Manifest timestamp has passed `expires_at`.
    ManifestExpired {
        /// Manifest expiration Unix timestamp (seconds).
        expires_at: u64,
        /// Current Unix timestamp (seconds).
        now: u64,
    },
    /// Candidate release sequence or version regresses behind the active build.
    DowngradeRejected {
        /// Candidate sequence or version description.
        candidate: String,
        /// Active sequence or version description.
        current: String,
    },
    /// Candidate OTA release requires a newer native host ABI or missing native module.
    AbiIncompatible(String),
    /// OTA payload violates App Store / Google Play compliance (native binary extension or magic).
    ComplianceViolation(String),
    /// Cryptographic SHA-256 digest mismatch.
    HashMismatch {
        /// Expected lowercase hex digest.
        expected: String,
        /// Computed lowercase hex digest.
        actual: String,
    },
    /// Release is currently present in the crash-rollback blacklist ring.
    Blacklisted(String),
    /// Requested update or slot could not be found.
    NotFound(String),
    /// Operation was cooperatively cancelled.
    Cancelled,
    /// Delta patch could not be applied cleanly; callers may fall back to full download.
    DeltaApplyFailed(String),
    /// Operation is unsupported for the current platform, install origin, or feature set.
    Unsupported(String),
    /// Filesystem or OS process error.
    Io(String),
    /// State transition or runtime invariant failure.
    StateError(String),
}

impl fmt::Display for UpdaterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArg(msg) => write!(f, "invalid argument: {msg}"),
            Self::InvalidConfig(msg) => write!(f, "invalid updater configuration: {msg}"),
            Self::PayloadTooLarge { actual, max } => {
                write!(f, "payload size {actual} exceeds policy limit {max}")
            }
            Self::InvalidSignature(msg) => write!(f, "signature verification failed: {msg}"),
            Self::ManifestExpired { expires_at, now } => {
                write!(f, "manifest expired at {expires_at} (now {now})")
            }
            Self::DowngradeRejected { candidate, current } => {
                write!(f, "downgrade rejected: candidate {candidate} < current {current}")
            }
            Self::AbiIncompatible(msg) => write!(f, "ABI incompatible: {msg}"),
            Self::ComplianceViolation(msg) => write!(f, "store compliance violation: {msg}"),
            Self::HashMismatch { expected, actual } => {
                write!(f, "sha256 mismatch: expected {expected}, got {actual}")
            }
            Self::Blacklisted(id) => write!(f, "release `{id}` is blacklisted after boot failures"),
            Self::NotFound(msg) => write!(f, "not found: {msg}"),
            Self::Cancelled => f.write_str("operation cancelled"),
            Self::DeltaApplyFailed(msg) => write!(f, "delta apply failed: {msg}"),
            Self::Unsupported(msg) => write!(f, "unsupported: {msg}"),
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
            Self::StateError(msg) => write!(f, "state error: {msg}"),
        }
    }
}

impl std::error::Error for UpdaterError {}

impl From<std::io::Error> for UpdaterError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

impl From<nativeview_codec::json::JsonError> for UpdaterError {
    fn from(err: nativeview_codec::json::JsonError) -> Self {
        Self::InvalidArg(format!("json parse error: {err}"))
    }
}

/// Maps an [`UpdaterError`] to the canonical Direct-FFI [`NvModStatus`].
#[must_use]
pub const fn updater_error_to_status(err: &UpdaterError) -> NvModStatus {
    match err {
        UpdaterError::InvalidArg(_)
        | UpdaterError::InvalidConfig(_)
        | UpdaterError::PayloadTooLarge { .. } => {
            NvModStatus::InvalidArg
        }
        UpdaterError::InvalidSignature(_)
        | UpdaterError::ManifestExpired { .. }
        | UpdaterError::DowngradeRejected { .. }
        | UpdaterError::ComplianceViolation(_)
        | UpdaterError::Blacklisted(_) => NvModStatus::PermissionDenied,
        UpdaterError::NotFound(_) => NvModStatus::NotFound,
        UpdaterError::Cancelled => NvModStatus::Cancelled,
        UpdaterError::Unsupported(_) | UpdaterError::AbiIncompatible(_) => NvModStatus::Unsupported,
        UpdaterError::HashMismatch { .. }
        | UpdaterError::DeltaApplyFailed(_)
        | UpdaterError::Io(_) => NvModStatus::IoError,
        UpdaterError::StateError(_) => NvModStatus::InternalError,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn parse_opt_json_str(
    s: &mut nativeview_codec::json::JsonScanner<'_>,
) -> Result<Option<String>, UpdaterError> {
    Ok(s.parse_opt_string()?)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn parse_opt_json_u64(
    s: &mut nativeview_codec::json::JsonScanner<'_>,
) -> Result<Option<u64>, UpdaterError> {
    Ok(s.parse_opt_u64()?)
}
