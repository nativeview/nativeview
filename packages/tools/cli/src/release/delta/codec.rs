//! Single-sourced 96-byte `NVDELTA1` zstd binary delta codec delegating directly to
//! `nativeview_updater::native::delta`.

use std::fs;
use std::path::Path;

use nativeview_updater::native::delta as canonical;

/// 8-byte magic header identifying an NVE zstd binary delta patch (`"NVDELTA1"`).
pub const NVDELTA_MAGIC: &[u8; 8] = canonical::NVDELTA_MAGIC;
/// Current `.nvdelta` container format version (`1`).
pub const NVDELTA_VERSION: u32 = canonical::NVDELTA_VERSION;
/// Exact fixed byte length of the `NVDELTA1` header (`8 + 4 + 4 + 8 + 8 + 32 + 32 = 96`).
pub const NVDELTA_HEADER_LEN: usize = canonical::NVDELTA_HEADER_LEN;
/// Default zstd compression level for `.nvdelta` patches.
pub const DEFAULT_DELTA_ZSTD_LEVEL: i32 = 9;
/// Maximum supported reconstructed target artifact size for `NVDELTA1` patches (512 MiB).
pub const MAX_DELTA_TARGET_BYTES: u64 = canonical::MAX_DELTA_TARGET_BYTES;

/// Parsed 96-byte `NVDELTA1` binary delta header (re-exported from `nativeview-updater`).
pub type NvDeltaHeader = canonical::DeltaHeader;

/// Validates that a delta target length fits within [`MAX_DELTA_TARGET_BYTES`].
pub fn validate_delta_target_len(target_len: u64) -> Result<(), String> {
    canonical::validate_delta_sizes(0, target_len).map_err(|e| {
        format!("nvdelta target_len {target_len} exceeds safety cap {MAX_DELTA_TARGET_BYTES}: {e}")
    })
}

/// Computes the minimum zstd `windowLog` covering `base_len + target_len`, clamped to `20..=30`.
#[must_use]
pub fn compute_delta_window_log(base_len: usize, target_len: usize) -> u32 {
    canonical::compute_window_log(base_len, target_len)
}

/// Parses and validates the 96-byte `NVDELTA1` header from `delta`.
pub fn parse_nvdelta_header(delta: &[u8]) -> Result<NvDeltaHeader, String> {
    canonical::parse_delta_header(delta).map_err(|e| e.to_string())
}

/// Creates a verifiable `NVDELTA1` binary patch transforming `base` into `target`.
pub fn create_nvdelta(base: &[u8], target: &[u8], level: i32) -> Result<Vec<u8>, String> {
    canonical::encode_nvdelta(base, target, level).map_err(|e| e.to_string())
}

/// Applies an `NVDELTA1` binary patch to `base` and verifies both base and reconstructed target
/// SHA-256 digests and lengths.
pub fn apply_nvdelta(base: &[u8], delta: &[u8]) -> Result<Vec<u8>, String> {
    canonical::apply_delta(base, delta).map_err(|e| e.to_string())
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
