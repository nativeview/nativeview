//! `.nvdelta` (`NVDELTA1`) binary delta generator and reconstructor backed by `zstd`
//! `CCtx::ref_prefix` / `DCtx::ref_prefix` + `WindowLogMax`.
//!
//! Verifies both base and reconstructed target SHA-256 digests and provides automatic fallback
//! to full payload download if a delta fails verification or decompression.

use std::fs;
use std::path::Path;

use nativeview_hash::{hex_lower, sha256_bytes};
use zstd::zstd_safe::{self, CCtx, CParameter, DCtx, DParameter};

use crate::crypto::verify_sha256_bytes;
use crate::error::UpdaterError;

/// 8-byte magic header identifying a NativeView zstd binary delta file (`"NVDELTA1"`).
pub const NVDELTA_MAGIC: &[u8; 8] = b"NVDELTA1";
/// Current `.nvdelta` binary container format version (`1`).
pub const NVDELTA_VERSION: u32 = 1;
/// Fixed header size in bytes (`8 + 4 + 4 + 8 + 8 + 32 + 32 = 96`).
pub const NVDELTA_HEADER_LEN: usize = 96;
/// Minimum zstd windowLog (`10` = 1 KiB).
const MIN_WINDOW_LOG: u32 = 10;
/// Maximum zstd windowLog (`30` = 1 GiB).
const MAX_WINDOW_LOG: u32 = 30;
/// Maximum reconstructed target size shared by both encoder and decoder (`512 MiB`).
pub const MAX_DELTA_TARGET_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum base artifact size shared by both encoder and decoder (`512 MiB`).
pub const MAX_DELTA_BASE_BYTES: u64 = 512 * 1024 * 1024;

/// Validates `base_len` and `target_len` against the shared `NVDELTA1` safety caps.
pub fn validate_delta_sizes(base_len: u64, target_len: u64) -> Result<(), UpdaterError> {
    if base_len > MAX_DELTA_BASE_BYTES {
        return Err(UpdaterError::PayloadTooLarge {
            actual: base_len,
            max: MAX_DELTA_BASE_BYTES,
        });
    }
    if target_len > MAX_DELTA_TARGET_BYTES {
        return Err(UpdaterError::PayloadTooLarge {
            actual: target_len,
            max: MAX_DELTA_TARGET_BYTES,
        });
    }
    Ok(())
}

/// Typed 64-bit byte length stored in an `NVDELTA1` header (`#[repr(transparent)]` over `u64`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct DeltaByteLen(pub u64);

impl DeltaByteLen {
    /// Returns the underlying byte length.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns the underlying byte length.
    #[must_use]
    #[inline(always)]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl From<u64> for DeltaByteLen {
    #[inline(always)]
    fn from(len: u64) -> Self {
        Self(len)
    }
}

impl core::fmt::Display for DeltaByteLen {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Parsed 96-byte `NVDELTA1` header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeltaHeader {
    /// Format version (`1`).
    pub version: u32,
    /// Zstd `WindowLog` / `WindowLogMax` parameter required to reconstruct the target.
    pub window_log: u32,
    /// Exact byte length of the base input file.
    pub base_len: DeltaByteLen,
    /// Exact byte length of the reconstructed target file.
    pub target_len: DeltaByteLen,
    /// Raw 32-byte SHA-256 digest of the base input.
    pub base_sha256: [u8; 32],
    /// Raw 32-byte SHA-256 digest of the target output.
    pub target_sha256: [u8; 32],
}

/// Parses and validates the 96-byte `NVDELTA1` header from `delta`.
pub fn parse_delta_header(delta: &[u8]) -> Result<DeltaHeader, UpdaterError> {
    if delta.len() < NVDELTA_HEADER_LEN {
        return Err(UpdaterError::DeltaApplyFailed(format!(
            "delta truncated: {} bytes < {} byte header",
            delta.len(),
            NVDELTA_HEADER_LEN
        )));
    }
    if &delta[0..8] != NVDELTA_MAGIC {
        return Err(UpdaterError::DeltaApplyFailed(
            "invalid NVDELTA1 magic bytes".into(),
        ));
    }
    let version = u32::from_le_bytes([delta[8], delta[9], delta[10], delta[11]]);
    if version != NVDELTA_VERSION {
        return Err(UpdaterError::DeltaApplyFailed(format!(
            "unsupported NVDELTA version {version}"
        )));
    }
    let window_log = u32::from_le_bytes([delta[12], delta[13], delta[14], delta[15]]);
    if !(MIN_WINDOW_LOG..=MAX_WINDOW_LOG).contains(&window_log) {
        return Err(UpdaterError::DeltaApplyFailed(format!(
            "invalid NVDELTA window_log {window_log}"
        )));
    }
    let base_len = u64::from_le_bytes([
        delta[16], delta[17], delta[18], delta[19], delta[20], delta[21], delta[22], delta[23],
    ]);
    let target_len = u64::from_le_bytes([
        delta[24], delta[25], delta[26], delta[27], delta[28], delta[29], delta[30], delta[31],
    ]);
    if base_len > MAX_DELTA_BASE_BYTES {
        return Err(UpdaterError::DeltaApplyFailed(format!(
            "delta base_len {base_len} exceeds safety cap {MAX_DELTA_BASE_BYTES}"
        )));
    }
    if target_len > MAX_DELTA_TARGET_BYTES {
        return Err(UpdaterError::DeltaApplyFailed(format!(
            "delta target_len {target_len} exceeds safety cap {MAX_DELTA_TARGET_BYTES}"
        )));
    }
    let mut base_sha256 = [0u8; 32];
    base_sha256.copy_from_slice(&delta[32..64]);
    let mut target_sha256 = [0u8; 32];
    target_sha256.copy_from_slice(&delta[64..96]);

    Ok(DeltaHeader {
        version,
        window_log,
        base_len: DeltaByteLen(base_len),
        target_len: DeltaByteLen(target_len),
        base_sha256,
        target_sha256,
    })
}

/// Computes the minimum zstd `windowLog` covering `base_len + target_len` within `20..=30`.
#[must_use]
pub fn compute_window_log(base_len: usize, target_len: usize) -> u32 {
    let combined = base_len.saturating_add(target_len).max(1) as u64;
    let bits = 64u32.saturating_sub(combined.saturating_sub(1).leading_zeros());
    bits.clamp(20, MAX_WINDOW_LOG)
}

/// Encodes a verifiable `NVDELTA1` binary patch transforming `base` into `target` using zstd
/// `CCtx::ref_prefix` + Long Distance Matching (`level` defaults cleanly to `9`).
///
/// Enforces [`MAX_DELTA_BASE_BYTES`] and [`MAX_DELTA_TARGET_BYTES`] identically to [`apply_delta`]
/// so the encoder can never emit a delta its decoder rejects.
pub fn encode_nvdelta(base: &[u8], target: &[u8], level: i32) -> Result<Vec<u8>, UpdaterError> {
    validate_delta_sizes(base.len() as u64, target.len() as u64)?;
    let window_log = compute_window_log(base.len(), target.len());
    let base_sha256 = sha256_bytes(base);
    let target_sha256 = sha256_bytes(target);

    let mut cctx = CCtx::create();
    cctx.set_parameter(CParameter::CompressionLevel(level))
        .map_err(|code| zstd_err("set CompressionLevel", code))?;
    cctx.set_parameter(CParameter::EnableLongDistanceMatching(zstd_safe::Strategy::ZSTD_fast as u32 != 0))
        .map_err(|code| zstd_err("set EnableLongDistanceMatching", code))?;
    cctx.set_parameter(CParameter::WindowLog(window_log))
        .map_err(|code| zstd_err("set WindowLog", code))?;
    cctx.ref_prefix(base)
        .map_err(|code| zstd_err("CCtx::ref_prefix", code))?;

    let bound = zstd_safe::compress_bound(target.len());
    let mut out = Vec::with_capacity(NVDELTA_HEADER_LEN + bound);
    out.extend_from_slice(NVDELTA_MAGIC);
    out.extend_from_slice(&NVDELTA_VERSION.to_le_bytes());
    out.extend_from_slice(&window_log.to_le_bytes());
    out.extend_from_slice(&(base.len() as u64).to_le_bytes());
    out.extend_from_slice(&(target.len() as u64).to_le_bytes());
    out.extend_from_slice(&base_sha256);
    out.extend_from_slice(&target_sha256);

    let mut compressed = vec![0u8; bound];
    let written = cctx
        .compress2(&mut compressed, target)
        .map_err(|code| zstd_err("CCtx::compress2", code))?;
    out.extend_from_slice(&compressed[..written]);
    Ok(out)
}

/// Alias for [`encode_nvdelta`].
pub fn create_delta(base: &[u8], target: &[u8], level: i32) -> Result<Vec<u8>, UpdaterError> {
    encode_nvdelta(base, target, level)
}

/// Alias for [`encode_nvdelta`].
pub fn generate_delta(base: &[u8], target: &[u8], level: i32) -> Result<Vec<u8>, UpdaterError> {
    encode_nvdelta(base, target, level)
}

/// Reconstructs the target bytes from `base` and an `NVDELTA1` `delta` buffer, verifying both
/// base and target SHA-256 digests.
pub fn apply_delta(base: &[u8], delta: &[u8]) -> Result<Vec<u8>, UpdaterError> {
    let header = parse_delta_header(delta)?;
    if base.len() as u64 != header.base_len.0 {
        return Err(UpdaterError::DeltaApplyFailed(format!(
            "base length mismatch: expected {}, got {}",
            header.base_len,
            base.len()
        )));
    }
    let actual_base_sha = sha256_bytes(base);
    if actual_base_sha != header.base_sha256 {
        return Err(UpdaterError::DeltaApplyFailed(format!(
            "base sha256 mismatch: expected {}, got {}",
            hex_lower(&header.base_sha256),
            hex_lower(&actual_base_sha)
        )));
    }

    let payload = &delta[NVDELTA_HEADER_LEN..];
    let target_len = usize::try_from(header.target_len.0).map_err(|_| {
        UpdaterError::DeltaApplyFailed("target_len exceeds platform usize".into())
    })?;

    let mut dctx = DCtx::create();
    dctx.set_parameter(DParameter::WindowLogMax(header.window_log.max(27)))
        .map_err(|code| zstd_err("set WindowLogMax", code))?;
    dctx.ref_prefix(base)
        .map_err(|code| zstd_err("DCtx::ref_prefix", code))?;

    let mut reconstructed = vec![0u8; target_len];
    let written = dctx
        .decompress(&mut reconstructed, payload)
        .map_err(|code| zstd_err("DCtx::decompress", code))?;
    if written != target_len {
        return Err(UpdaterError::DeltaApplyFailed(format!(
            "reconstructed length mismatch: expected {target_len}, got {written}"
        )));
    }

    let actual_target_sha = sha256_bytes(&reconstructed);
    if actual_target_sha != header.target_sha256 {
        return Err(UpdaterError::DeltaApplyFailed(format!(
            "target sha256 mismatch: expected {}, got {}",
            hex_lower(&header.target_sha256),
            hex_lower(&actual_target_sha)
        )));
    }

    Ok(reconstructed)
}

/// Applies `delta` against `base` and verifies `expected_target_sha256`; on any delta corruption
/// or mismatch, automatically invokes `fetch_full` and verifies the full download instead.
///
/// Returns `(target_bytes, used_delta)`.
pub fn apply_delta_with_fallback(
    base: &[u8],
    delta: &[u8],
    expected_target_sha256: &str,
    fetch_full: impl FnOnce() -> Result<Vec<u8>, UpdaterError>,
) -> Result<(Vec<u8>, bool), UpdaterError> {
    if let Ok(reconstructed) = apply_delta(base, delta)
        && verify_sha256_bytes(&reconstructed, expected_target_sha256).is_ok()
    {
        return Ok((reconstructed, true));
    }
    let full = fetch_full()?;
    verify_sha256_bytes(&full, expected_target_sha256)?;
    Ok((full, false))
}

/// Applies an on-disk `.nvdelta` file against `base_path` and writes the verified output
/// atomically to `dest_path`.
pub fn apply_delta_files(
    base_path: &Path,
    delta_path: &Path,
    dest_path: &Path,
) -> Result<(), UpdaterError> {
    let base = fs::read(base_path)?;
    let delta = fs::read(delta_path)?;
    let reconstructed = apply_delta(&base, &delta)?;
    let tmp = dest_path.with_extension("nvdelta.tmp");
    fs::write(&tmp, &reconstructed)?;
    fs::rename(&tmp, dest_path)?;
    Ok(())
}

fn zstd_err(op: &str, code: usize) -> UpdaterError {
    let name = zstd_safe::get_error_name(code);
    UpdaterError::DeltaApplyFailed(format!("{op} failed: {name}"))
}
