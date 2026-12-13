//! Per-file `xxh64` 12-hex content hashing, `sha384-` SRI digests, and pure-Rust `.br` (q11) /
//! `.gz` (level 9) precompression sidecars.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use base64::Engine as _;
use brotli::CompressorWriter;
use flate2::Compression;
use flate2::write::GzEncoder;
use nativeview_hash::xxh64;
use sha2::{Digest, Sha384};

use crate::cache::{BuildCache, CacheStats, step_cache_key};

/// Fixed domain seed for per-file `xxh64` asset content hashes (`"NVWEBPAC"`).
pub const CONTENT_HASH_SEED: u64 = 0x4E56_5745_4250_4143;

/// Brotli quality used for precompressed `.br` sidecars (maximum quality 11).
pub const BROTLI_QUALITY: u32 = 11;

/// Brotli LZ77 window size (`lgwin = 22`, 4 MiB sliding window — standard for q11 web assets).
pub const BROTLI_LGWIN: u32 = 22;

/// Gzip compression level used for precompressed `.gz` sidecars (level 9).
pub const GZIP_LEVEL: u32 = 9;

/// Byte sizes of an emitted asset and its optional precompressed sidecars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrittenAssetSizes {
    pub raw_bytes: u64,
    pub gz_bytes: Option<u64>,
    pub br_bytes: Option<u64>,
}

/// Computes a deterministic 12-character lowercase hex `xxh64` content hash of `bytes`.
pub fn content_hash_12(bytes: &[u8]) -> String {
    let digest = xxh64(bytes, CONTENT_HASH_SEED);
    let full = format!("{digest:016x}");
    full[..12].to_owned()
}

/// Formats a content-hashed asset filename `<stem>.<12hex>.<ext>`.
pub fn hashed_filename(stem: &str, hash12: &str, ext: &str) -> String {
    let clean_ext = ext.trim_start_matches('.');
    if clean_ext.is_empty() {
        format!("{stem}.{hash12}")
    } else {
        format!("{stem}.{hash12}.{clean_ext}")
    }
}

/// Computes a Subresource Integrity (`sha384-<base64>`) digest for `bytes`.
pub fn sri_sha384(bytes: &[u8]) -> String {
    let digest = Sha384::digest(bytes);
    let b64 = base64::engine::general_purpose::STANDARD.encode(digest);
    format!("sha384-{b64}")
}

/// Compresses `bytes` with pure-Rust Brotli at the requested `quality` (`0..=11`, default [`BROTLI_QUALITY`]).
pub fn compress_brotli(bytes: &[u8], quality: u32) -> io::Result<Vec<u8>> {
    let q = quality.min(11);
    let mut writer = CompressorWriter::new(Vec::new(), 4096, q, BROTLI_LGWIN);
    writer.write_all(bytes)?;
    writer.flush()?;
    Ok(writer.into_inner())
}

/// Compresses `bytes` with pure-Rust Gzip at the requested `level` (`0..=9`, default [`GZIP_LEVEL`]).
pub fn compress_gzip(bytes: &[u8], level: u32) -> io::Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::new(level.min(9)));
    encoder.write_all(bytes)?;
    encoder.finish()
}

/// Writes `bytes` to `path` and, when `precompress` is `true`, emits `<path>.br` (quality 11)
/// and `<path>.gz` (level 9) sidecars next to it.
pub fn write_asset_with_sidecars(
    path: &Path,
    bytes: &[u8],
    precompress: bool,
) -> io::Result<WrittenAssetSizes> {
    let mut stats = CacheStats::default();
    write_asset_with_sidecars_cached(path, bytes, precompress, None, &mut stats)
}

/// Like [`write_asset_with_sidecars`], consulting an optional [`BuildCache`] keyed by `xxh64`
/// to avoid re-running quality-11 Brotli and level-9 Gzip on unchanged asset bytes.
pub fn write_asset_with_sidecars_cached(
    path: &Path,
    bytes: &[u8],
    precompress: bool,
    cache: Option<&BuildCache>,
    stats: &mut CacheStats,
) -> io::Result<WrittenAssetSizes> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, bytes)?;
    let raw_bytes = bytes.len() as u64;

    if !precompress {
        return Ok(WrittenAssetSizes {
            raw_bytes,
            gz_bytes: None,
            br_bytes: None,
        });
    }

    let br_bytes = match cache {
        Some(c) => {
            let key = step_cache_key("br", bytes, &format!("q{BROTLI_QUALITY}-w{BROTLI_LGWIN}"));
            if let Some(hit) = c.get("br", &key) {
                stats.brotli_hits += 1;
                hit
            } else {
                stats.brotli_misses += 1;
                let fresh = compress_brotli(bytes, BROTLI_QUALITY)?;
                let _ = c.put("br", &key, &fresh);
                fresh
            }
        }
        None => compress_brotli(bytes, BROTLI_QUALITY)?,
    };
    let br_path = append_extension(path, ".br");
    fs::write(&br_path, &br_bytes)?;

    let gz_bytes = match cache {
        Some(c) => {
            let key = step_cache_key("gz", bytes, &format!("l{GZIP_LEVEL}"));
            if let Some(hit) = c.get("gz", &key) {
                stats.gzip_hits += 1;
                hit
            } else {
                stats.gzip_misses += 1;
                let fresh = compress_gzip(bytes, GZIP_LEVEL)?;
                let _ = c.put("gz", &key, &fresh);
                fresh
            }
        }
        None => compress_gzip(bytes, GZIP_LEVEL)?,
    };
    let gz_path = append_extension(path, ".gz");
    fs::write(&gz_path, &gz_bytes)?;

    Ok(WrittenAssetSizes {
        raw_bytes,
        gz_bytes: Some(gz_bytes.len() as u64),
        br_bytes: Some(br_bytes.len() as u64),
    })
}

fn append_extension(path: &Path, suffix: &str) -> std::path::PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    std::path::PathBuf::from(os)
}
