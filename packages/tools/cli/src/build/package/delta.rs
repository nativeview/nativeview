//! Pure-Rust Unix `ar` writer/reader (for cross-platform `.deb`) and delegation to the single
//! canonical 96-byte `NVDELTA1` zstd binary delta codec in [`crate::release::delta`].

use std::fs;
use std::path::Path;

pub(crate) use crate::release::delta::{
    apply_nvdelta as decode_nvdelta, apply_nvdelta_file as decode_nvdelta_file,
    compute_delta_window_log, create_nvdelta as encode_nvdelta, parse_nvdelta_header,
    NvDeltaHeader, NVDELTA_HEADER_LEN, NVDELTA_MAGIC, NVDELTA_VERSION,
};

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

/// Encodes a `.nvdelta` patch file on disk from `base_path` to `target_path` via the canonical
/// 96-byte `NVDELTA1` codec in [`crate::release::delta`].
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
