//! Pure-Rust Unix `ar` writer/reader (for cross-platform `.deb`) and `.nvdelta` zstd binary
//! delta encoder/decoder (`NVDELTA1`).

use std::fs;
use std::path::Path;

use nativeview_hash::sha256_bytes;
use zstd::zstd_safe::{self, CCtx, CParameter, DCtx, DParameter};

/// Magic header bytes for `.nvdelta` binary patches.
pub(crate) const NVDELTA_MAGIC: &[u8; 8] = b"NVDELTA1";
/// Current `.nvdelta` binary format version.
pub(crate) const NVDELTA_VERSION: u32 = 1;
/// Exact fixed byte length of the `.nvdelta` header preceding the zstd frame.
pub(crate) const NVDELTA_HEADER_LEN: usize = 88;
/// Safety upper bound on reconstructed `.nvdelta` target size (2 GiB).
const MAX_NVDELTA_TARGET_SIZE: u64 = 2 * 1024 * 1024 * 1024;

/// Entry for a pure-Rust Unix `ar` archive (used for cross-platform `.deb` packaging).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ArEntry<'a> {
    /// Entry identifier (1..=16 ASCII bytes, no `/` or whitespace, e.g. `"debian-binary"`).
    pub name: &'a str,
    /// Octal POSIX mode (e.g. `0o100644`).
    pub mode: u32,
    /// Raw entry payload bytes.
    pub data: &'a [u8],
}

/// Serializes entries into a deterministic Unix `ar` byte buffer (`!<arch>\n`, 60-byte ASCII
/// headers, and even-byte `\n` padding).
pub(crate) fn write_unix_ar_to_vec(entries: &[ArEntry<'_>]) -> Result<Vec<u8>, String> {
    let mut out = Vec::from(&b"!<arch>\n"[..]);
    for entry in entries {
        if entry.name.is_empty()
            || entry.name.len() > 16
            || !entry.name.is_ascii()
            || entry.name.bytes().any(|b| b.is_ascii_whitespace() || b == b'/')
        {
            return Err(format!(
                "invalid Unix ar entry name '{}' (must be 1..=16 ASCII non-whitespace chars without '/')",
                entry.name
            ));
        }
        let size = entry.data.len();
        if size > 9_999_999_999 {
            return Err(format!("ar entry '{}' exceeds 10-digit decimal size limit", entry.name));
        }
        let hdr = format!(
            "{:<16}{:<12}{:<6}{:<6}{:<8o}{:<10}`\n",
            entry.name, 0, 0, 0, entry.mode, size
        );
        if hdr.len() != 60 {
            return Err(format!("internal error: ar header length {} != 60", hdr.len()));
        }
        out.extend_from_slice(hdr.as_bytes());
        out.extend_from_slice(entry.data);
        if size % 2 == 1 {
            out.push(b'\n');
        }
    }
    Ok(out)
}

/// Writes a deterministic Unix `ar` archive directly to `dest`.
pub(crate) fn write_unix_ar(entries: &[ArEntry<'_>], dest: &Path) -> Result<(), String> {
    let bytes = write_unix_ar_to_vec(entries)?;
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::write(dest, &bytes).map_err(|e| format!("failed to write '{}': {e}", dest.display()))
}

/// Parses a Unix `ar` archive into `(name, mode, data)` entries for verification and tests.
pub(crate) fn read_unix_ar(bytes: &[u8]) -> Result<Vec<(String, u32, Vec<u8>)>, String> {
    if bytes.get(..8) != Some(b"!<arch>\n") {
        return Err("missing Unix ar magic '!<arch>\\n'".to_owned());
    }
    let mut pos = 8usize;
    let mut out = Vec::new();
    while pos < bytes.len() {
        let hdr = bytes
            .get(pos..pos + 60)
            .ok_or_else(|| format!("truncated ar header at offset {pos}"))?;
        if &hdr[58..60] != b"`\n" {
            return Err(format!("invalid ar header terminator at offset {pos}"));
        }
        let name = std::str::from_utf8(&hdr[0..16])
            .map_err(|_| "non-UTF-8 ar member name".to_owned())?
            .trim_end()
            .trim_end_matches('/')
            .to_owned();
        let mode_str = std::str::from_utf8(&hdr[40..48])
            .map_err(|_| "non-UTF-8 ar mode".to_owned())?
            .trim();
        let mode = u32::from_str_radix(mode_str, 8)
            .map_err(|e| format!("invalid octal ar mode '{mode_str}': {e}"))?;
        let size_str = std::str::from_utf8(&hdr[48..58])
            .map_err(|_| "non-UTF-8 ar size".to_owned())?
            .trim();
        let size: usize = size_str
            .parse()
            .map_err(|e| format!("invalid decimal ar size '{size_str}': {e}"))?;

        pos += 60;
        let data = bytes
            .get(pos..pos + size)
            .ok_or_else(|| format!("truncated ar payload for '{name}'"))?
            .to_vec();
        pos += size;
        if size % 2 == 1 {
            if bytes.get(pos) != Some(&b'\n') {
                return Err(format!("missing even-byte padding after odd ar member '{name}'"));
            }
            pos += 1;
        }
        out.push((name, mode, data));
    }
    Ok(out)
}

/// Parsed 88-byte `NVDELTA1` binary delta header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NvDeltaHeader {
    /// Format version (`1`).
    pub version: u32,
    /// Zstd `WindowLog` covering `base.len() + target.len()`.
    pub window_log: u32,
    /// Expected SHA-256 of the base input bytes.
    pub base_sha256: [u8; 32],
    /// Expected SHA-256 of the reconstructed target bytes.
    pub target_sha256: [u8; 32],
    /// Exact byte length of the reconstructed target.
    pub target_size: u64,
}

/// Computes the minimum zstd `WindowLog` (clamped to `20..=31`) covering `base_len + target_len`.
#[must_use]
pub(crate) fn compute_delta_window_log(base_len: usize, target_len: usize) -> u32 {
    let combined = (base_len as u64).saturating_add(target_len as u64).max(1);
    let mut w = 20u32;
    let max_w: u32 = if usize::BITS >= 64 { 31 } else { 30 };
    while w < max_w && (1u64 << w) < combined {
        w += 1;
    }
    w
}

/// Parses and validates an 88-byte `NVDELTA1` header from `delta`.
pub(crate) fn parse_nvdelta_header(delta: &[u8]) -> Result<NvDeltaHeader, String> {
    if delta.len() < NVDELTA_HEADER_LEN {
        return Err(format!(
            "nvdelta truncated: {} bytes < {NVDELTA_HEADER_LEN}-byte header",
            delta.len()
        ));
    }
    if &delta[0..8] != NVDELTA_MAGIC {
        return Err("invalid nvdelta magic (expected 'NVDELTA1')".to_owned());
    }
    let version = u32::from_le_bytes([delta[8], delta[9], delta[10], delta[11]]);
    if version != NVDELTA_VERSION {
        return Err(format!("unsupported nvdelta version {version} (expected {NVDELTA_VERSION})"));
    }
    let window_log = u32::from_le_bytes([delta[12], delta[13], delta[14], delta[15]]);
    let max_w: u32 = if usize::BITS >= 64 { 31 } else { 30 };
    if !(10..=max_w).contains(&window_log) {
        return Err(format!("invalid nvdelta window_log {window_log} (expected 10..={max_w})"));
    }
    let mut base_sha256 = [0u8; 32];
    base_sha256.copy_from_slice(&delta[16..48]);
    let mut target_sha256 = [0u8; 32];
    target_sha256.copy_from_slice(&delta[48..80]);
    let target_size = u64::from_le_bytes([
        delta[80], delta[81], delta[82], delta[83], delta[84], delta[85], delta[86], delta[87],
    ]);
    if target_size > MAX_NVDELTA_TARGET_SIZE {
        return Err(format!(
            "nvdelta target_size {target_size} exceeds safety cap {MAX_NVDELTA_TARGET_SIZE}"
        ));
    }
    Ok(NvDeltaHeader { version, window_log, base_sha256, target_sha256, target_size })
}

/// Encodes a `.nvdelta` binary delta patch transforming `base` into `target` using zstd
/// `CCtx::ref_prefix` + `EnableLongDistanceMatching(true)` + `WindowLog`.
pub(crate) fn encode_nvdelta(base: &[u8], target: &[u8], level: i32) -> Result<Vec<u8>, String> {
    let base_sha = sha256_bytes(base);
    let target_sha = sha256_bytes(target);
    let window_log = compute_delta_window_log(base.len(), target.len());

    let mut cctx = CCtx::create();
    cctx.set_parameter(CParameter::CompressionLevel(level))
        .map_err(|c| format!("zstd CompressionLevel failed: {}", zstd_safe::get_error_name(c)))?;
    cctx.set_parameter(CParameter::EnableLongDistanceMatching(true))
        .map_err(|c| format!("zstd LDM enable failed: {}", zstd_safe::get_error_name(c)))?;
    cctx.set_parameter(CParameter::WindowLog(window_log))
        .map_err(|c| format!("zstd WindowLog({window_log}) failed: {}", zstd_safe::get_error_name(c)))?;
    cctx.set_parameter(CParameter::ContentSizeFlag(true))
        .map_err(|c| format!("zstd ContentSizeFlag failed: {}", zstd_safe::get_error_name(c)))?;
    cctx.ref_prefix(base)
        .map_err(|c| format!("zstd CCtx::ref_prefix failed: {}", zstd_safe::get_error_name(c)))?;

    let bound = zstd_safe::compress_bound(target.len());
    let mut payload = vec![0u8; bound];
    let written = cctx
        .compress2(&mut payload, target)
        .map_err(|c| format!("zstd delta compress2 failed: {}", zstd_safe::get_error_name(c)))?;
    payload.truncate(written);

    let mut out = Vec::with_capacity(NVDELTA_HEADER_LEN + payload.len());
    out.extend_from_slice(NVDELTA_MAGIC);
    out.extend_from_slice(&NVDELTA_VERSION.to_le_bytes());
    out.extend_from_slice(&window_log.to_le_bytes());
    out.extend_from_slice(&base_sha);
    out.extend_from_slice(&target_sha);
    out.extend_from_slice(&(target.len() as u64).to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// Decodes and cryptographically verifies a `.nvdelta` binary delta patch against `base`,
/// checking both base SHA-256 and reconstructed target SHA-256.
pub(crate) fn decode_nvdelta(base: &[u8], delta: &[u8]) -> Result<Vec<u8>, String> {
    let header = parse_nvdelta_header(delta)?;
    let actual_base_sha = sha256_bytes(base);
    if actual_base_sha != header.base_sha256 {
        return Err("nvdelta base SHA-256 mismatch (patch does not match installed base)".to_owned());
    }

    let payload = &delta[NVDELTA_HEADER_LEN..];
    let mut dctx = DCtx::create();
    dctx.set_parameter(DParameter::WindowLogMax(header.window_log)).map_err(|c| {
        format!(
            "zstd WindowLogMax({}) failed: {}",
            header.window_log,
            zstd_safe::get_error_name(c)
        )
    })?;
    dctx.ref_prefix(base)
        .map_err(|c| format!("zstd DCtx::ref_prefix failed: {}", zstd_safe::get_error_name(c)))?;

    let target_len = usize::try_from(header.target_size)
        .map_err(|_| "nvdelta target_size exceeds platform addressable memory".to_owned())?;
    let mut reconstructed = vec![0u8; target_len];
    let written = dctx
        .decompress(&mut reconstructed, payload)
        .map_err(|c| format!("zstd delta decompress failed: {}", zstd_safe::get_error_name(c)))?;
    if written != target_len {
        return Err(format!(
            "nvdelta reconstructed size mismatch (expected {target_len}, got {written})"
        ));
    }

    let actual_target_sha = sha256_bytes(&reconstructed);
    if actual_target_sha != header.target_sha256 {
        return Err(
            "nvdelta reconstructed target SHA-256 mismatch (corrupted or tampered patch)".to_owned(),
        );
    }
    Ok(reconstructed)
}

/// Encodes a `.nvdelta` patch file on disk from `base_path` to `target_path`.
pub(crate) fn encode_nvdelta_file(
    base_path: &Path,
    target_path: &Path,
    out_path: &Path,
    level: i32,
) -> Result<NvDeltaHeader, String> {
    let base = fs::read(base_path)
        .map_err(|e| format!("failed to read base '{}': {e}", base_path.display()))?;
    let target = fs::read(target_path)
        .map_err(|e| format!("failed to read target '{}': {e}", target_path.display()))?;
    let patch = encode_nvdelta(&base, &target, level)?;
    let hdr = parse_nvdelta_header(&patch)?;
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::write(out_path, &patch)
        .map_err(|e| format!("failed to write '{}': {e}", out_path.display()))?;
    Ok(hdr)
}

/// Applies a `.nvdelta` patch file on disk to `base_path` and writes verified output to `out_path`.
pub(crate) fn decode_nvdelta_file(
    base_path: &Path,
    delta_path: &Path,
    out_path: &Path,
) -> Result<NvDeltaHeader, String> {
    let base = fs::read(base_path)
        .map_err(|e| format!("failed to read base '{}': {e}", base_path.display()))?;
    let delta = fs::read(delta_path)
        .map_err(|e| format!("failed to read delta '{}': {e}", delta_path.display()))?;
    let hdr = parse_nvdelta_header(&delta)?;
    let reconstructed = decode_nvdelta(&base, &delta)?;
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::write(out_path, &reconstructed)
        .map_err(|e| format!("failed to write '{}': {e}", out_path.display()))?;
    Ok(hdr)
}
