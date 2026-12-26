//! Pure-Rust 96-byte `NVDELTA1` zstd binary delta codec wire-identical to
//! `nativeview_updater::native::delta`.

use std::fs;
use std::path::Path;

use nativeview_hash::{hex_lower, sha256_bytes};
use zstd::zstd_safe::{self, CCtx, CParameter, DCtx, DParameter};

/// 8-byte magic header identifying an NVE zstd binary delta patch (`"NVDELTA1"`).
pub const NVDELTA_MAGIC: &[u8; 8] = b"NVDELTA1";
/// Current `.nvdelta` container format version (`1`).
pub const NVDELTA_VERSION: u32 = 1;
/// Exact fixed byte length of the `NVDELTA1` header (`8 + 4 + 4 + 8 + 8 + 32 + 32 = 96`).
pub const NVDELTA_HEADER_LEN: usize = 96;
/// Default zstd compression level for `.nvdelta` patches.
pub const DEFAULT_DELTA_ZSTD_LEVEL: i32 = 9;

/// Maximum supported reconstructed target artifact size for `NVDELTA1` patches (512 MiB).
pub const MAX_DELTA_TARGET_BYTES: u64 = 512 * 1024 * 1024;

const MIN_WINDOW_LOG: u32 = 10;
const MAX_WINDOW_LOG: u32 = 30;

/// Validates that a delta target length fits within [`MAX_DELTA_TARGET_BYTES`].
pub fn validate_delta_target_len(target_len: u64) -> Result<(), String> {
    if target_len > MAX_DELTA_TARGET_BYTES {
        return Err(format!(
            "nvdelta target_len {target_len} exceeds safety cap {MAX_DELTA_TARGET_BYTES}"
        ));
    }
    Ok(())
}

/// Parsed 96-byte `NVDELTA1` binary delta header (wire-identical to `nativeview-updater`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NvDeltaHeader {
    /// Format version (`1`).
    pub version: u32,
    /// Zstd `WindowLog` / `WindowLogMax` parameter required to reconstruct the target.
    pub window_log: u32,
    /// Exact byte length of the base input artifact.
    pub base_len: u64,
    /// Exact byte length of the reconstructed target artifact.
    pub target_len: u64,
    /// Raw 32-byte SHA-256 digest of the base artifact.
    pub base_sha256: [u8; 32],
    /// Raw 32-byte SHA-256 digest of the target artifact.
    pub target_sha256: [u8; 32],
}

/// Computes the minimum zstd `windowLog` covering `base_len + target_len`, clamped to `20..=30`.
#[must_use]
pub fn compute_delta_window_log(base_len: usize, target_len: usize) -> u32 {
    let combined = base_len.saturating_add(target_len).max(1) as u64;
    let bits = 64u32.saturating_sub(combined.saturating_sub(1).leading_zeros());
    bits.clamp(20, MAX_WINDOW_LOG)
}

/// Parses and validates the 96-byte `NVDELTA1` header from `delta`.
pub fn parse_nvdelta_header(delta: &[u8]) -> Result<NvDeltaHeader, String> {
    if delta.len() < NVDELTA_HEADER_LEN {
        return Err(format!(
            "nvdelta truncated: {} bytes < {NVDELTA_HEADER_LEN}-byte header",
            delta.len()
        ));
    }
    if &delta[0..8] != NVDELTA_MAGIC {
        return Err("invalid NVDELTA1 magic bytes".to_owned());
    }
    let version = u32::from_le_bytes([delta[8], delta[9], delta[10], delta[11]]);
    if version != NVDELTA_VERSION {
        return Err(format!(
            "unsupported NVDELTA version {version} (expected {NVDELTA_VERSION})"
        ));
    }
    let window_log = u32::from_le_bytes([delta[12], delta[13], delta[14], delta[15]]);
    if !(MIN_WINDOW_LOG..=MAX_WINDOW_LOG).contains(&window_log) {
        return Err(format!(
            "invalid NVDELTA window_log {window_log} (expected {MIN_WINDOW_LOG}..={MAX_WINDOW_LOG})"
        ));
    }
    let base_len = u64::from_le_bytes([
        delta[16], delta[17], delta[18], delta[19], delta[20], delta[21], delta[22], delta[23],
    ]);
    let target_len = u64::from_le_bytes([
        delta[24], delta[25], delta[26], delta[27], delta[28], delta[29], delta[30], delta[31],
    ]);
    validate_delta_target_len(target_len)?;
    let mut base_sha256 = [0u8; 32];
    base_sha256.copy_from_slice(&delta[32..64]);
    let mut target_sha256 = [0u8; 32];
    target_sha256.copy_from_slice(&delta[64..96]);

    Ok(NvDeltaHeader {
        version,
        window_log,
        base_len,
        target_len,
        base_sha256,
        target_sha256,
    })
}

/// Creates a verifiable `NVDELTA1` binary patch transforming `base` into `target`.
pub fn create_nvdelta(base: &[u8], target: &[u8], level: i32) -> Result<Vec<u8>, String> {
    validate_delta_target_len(target.len() as u64)?;
    let window_log = compute_delta_window_log(base.len(), target.len());
    let base_sha256 = sha256_bytes(base);
    let target_sha256 = sha256_bytes(target);

    let mut cctx = CCtx::create();
    cctx.set_parameter(CParameter::CompressionLevel(level))
        .map_err(|c| format!("zstd CompressionLevel failed: {}", zstd_safe::get_error_name(c)))?;
    cctx.set_parameter(CParameter::EnableLongDistanceMatching(true))
        .map_err(|c| format!("zstd LDM enable failed: {}", zstd_safe::get_error_name(c)))?;
    cctx.set_parameter(CParameter::WindowLog(window_log))
        .map_err(|c| {
            format!("zstd WindowLog({window_log}) failed: {}", zstd_safe::get_error_name(c))
        })?;
    cctx.set_parameter(CParameter::ContentSizeFlag(true))
        .map_err(|c| format!("zstd ContentSizeFlag failed: {}", zstd_safe::get_error_name(c)))?;
    cctx.ref_prefix(base)
        .map_err(|c| format!("zstd CCtx::ref_prefix failed: {}", zstd_safe::get_error_name(c)))?;

    let bound = zstd_safe::compress_bound(target.len());
    let mut compressed = vec![0u8; bound];
    let written = cctx
        .compress2(&mut compressed, target)
        .map_err(|c| format!("zstd compress2 failed: {}", zstd_safe::get_error_name(c)))?;

    let mut out = Vec::with_capacity(NVDELTA_HEADER_LEN + written);
    out.extend_from_slice(NVDELTA_MAGIC);
    out.extend_from_slice(&NVDELTA_VERSION.to_le_bytes());
    out.extend_from_slice(&window_log.to_le_bytes());
    out.extend_from_slice(&(base.len() as u64).to_le_bytes());
    out.extend_from_slice(&(target.len() as u64).to_le_bytes());
    out.extend_from_slice(&base_sha256);
    out.extend_from_slice(&target_sha256);
    out.extend_from_slice(&compressed[..written]);
    Ok(out)
}

/// Applies an `NVDELTA1` binary patch to `base` and verifies both base and reconstructed target
/// SHA-256 digests and lengths.
pub fn apply_nvdelta(base: &[u8], delta: &[u8]) -> Result<Vec<u8>, String> {
    let header = parse_nvdelta_header(delta)?;
    if base.len() as u64 != header.base_len {
        return Err(format!(
            "nvdelta base length mismatch: expected {}, got {}",
            header.base_len,
            base.len()
        ));
    }
    let actual_base_sha = sha256_bytes(base);
    if actual_base_sha != header.base_sha256 {
        return Err(format!(
            "nvdelta base SHA-256 mismatch: expected {}, got {}",
            hex_lower(&header.base_sha256),
            hex_lower(&actual_base_sha)
        ));
    }

    let payload = &delta[NVDELTA_HEADER_LEN..];
    let target_len = usize::try_from(header.target_len)
        .map_err(|_| "nvdelta target_len exceeds platform usize".to_owned())?;

    let mut dctx = DCtx::create();
    dctx.set_parameter(DParameter::WindowLogMax(header.window_log.max(27)))
        .map_err(|c| {
            format!(
                "zstd WindowLogMax({}) failed: {}",
                header.window_log,
                zstd_safe::get_error_name(c)
            )
        })?;
    dctx.ref_prefix(base)
        .map_err(|c| format!("zstd DCtx::ref_prefix failed: {}", zstd_safe::get_error_name(c)))?;

    let mut reconstructed = vec![0u8; target_len];
    let written = dctx
        .decompress(&mut reconstructed, payload)
        .map_err(|c| format!("zstd delta decompress failed: {}", zstd_safe::get_error_name(c)))?;
    if written != target_len {
        return Err(format!(
            "nvdelta reconstructed length mismatch: expected {target_len}, got {written}"
        ));
    }
    let actual_target_sha = sha256_bytes(&reconstructed);
    if actual_target_sha != header.target_sha256 {
        return Err(format!(
            "nvdelta target SHA-256 mismatch: expected {}, got {}",
            hex_lower(&header.target_sha256),
            hex_lower(&actual_target_sha)
        ));
    }
    Ok(reconstructed)
}

/// Applies an on-disk `.nvdelta` patch against `base_path` and writes verified bytes to `out_path`.
pub fn apply_nvdelta_file(
    base_path: &Path,
    delta_path: &Path,
    out_path: &Path,
) -> Result<NvDeltaHeader, String> {
    let base = fs::read(base_path)
        .map_err(|e| format!("failed to read base '{}': {e}", base_path.display()))?;
    let delta = fs::read(delta_path)
        .map_err(|e| format!("failed to read delta '{}': {e}", delta_path.display()))?;
    let header = parse_nvdelta_header(&delta)?;
    let reconstructed = apply_nvdelta(&base, &delta)?;
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::write(out_path, &reconstructed)
        .map_err(|e| format!("failed to write '{}': {e}", out_path.display()))?;
    Ok(header)
}
