//! Binary `assets.nvmanifest` (`NVAM0001`) encoder, parser, and O(log N) lookup table.
//!
//! Shared between `nv build` asset staging, Rust [`crate::RemoteAssetSource`] /
//! [`crate::HybridAssetSource`], and zero-copy C/ObjC/Java/Skia/Web/Flutter host readers.
//! Zero `serde_json`, deterministic little-endian wire encoding, and `const fn xxh64` path hashing.
//!
//! ## Frozen `NVAM0001` Binary Layout (Little-Endian, 8-Byte Aligned)
//!
//! All multi-byte integers are little-endian. Both the entry table and the trailing UTF-8 string
//! pool are 8-byte aligned so native C/ObjC/Java/Dart hosts can binary-search the raw buffer in
//! place with zero per-entry heap allocations.
//!
//! ### Header (32 bytes, offset `0..32`)
//!
//! | Offset | Size | Type      | Field                | Notes                                                      |
//! | :----- | :--- | :-------- | :------------------- | :--------------------------------------------------------- |
//! | `0`    | `8`  | `[u8; 8]` | `magic`              | ASCII `b"NVAM0001"` (format magic + version `0001`).       |
//! | `8`    | `4`  | `u32`     | `entry_count`        | Number of fixed-stride 64-byte entry records.              |
//! | `12`   | `4`  | `u32`     | `base_url_len`       | UTF-8 byte length of `base_url` (no trailing `/`).         |
//! | `16`   | `4`  | `u32`     | `entries_offset`     | `align_up_8(32 + base_url_len)`, always 8-byte aligned.    |
//! | `20`   | `4`  | `u32`     | `string_pool_offset` | `entries_offset + entry_count * 64`, 8-byte aligned.       |
//! | `24`   | `4`  | `u32`     | `string_pool_len`    | Total byte length of trailing UTF-8 path string pool.      |
//! | `28`   | `4`  | `u32`     | `reserved`           | Must be `0`.                                               |
//!
//! ### `base_url` Section (`32..entries_offset`)
//!
//! - `[32 .. 32 + base_url_len)`: UTF-8 `base_url` bytes (without trailing `/`).
//! - `[32 + base_url_len .. entries_offset)`: `0..7` zero padding bytes to the 8-byte boundary.
//!
//! ### Entry Table (`entries_offset..string_pool_offset`, 64 bytes per entry)
//!
//! Entries are sorted strictly ascending by `(path_hash, path_bytes)`. Binary search finds the
//! first entry with `entry.path_hash >= xxh64(rel_path, 0)` and linearly scans all entries sharing
//! that `path_hash` comparing `string_pool[path_offset .. path_offset + path_len] == rel_path`,
//! handling hypothetical 64-bit hash collisions cleanly.
//!
//! | Offset | Size | Type       | Field         | Notes                                               |
//! | :----- | :--- | :--------- | :------------ | :-------------------------------------------------- |
//! | `0`    | `8`  | `u64`      | `path_hash`   | `xxh64(path.as_bytes(), 0)`.                        |
//! | `8`    | `32` | `[u8; 32]` | `sha256`      | SHA-256 digest of uncompressed asset bytes.         |
//! | `40`   | `8`  | `u64`      | `size`        | Uncompressed asset size in bytes.                   |
//! | `48`   | `4`  | `u32`      | `flags`       | Bitmask of `ASSET_FLAG_BUNDLED` / `ASSET_FLAG_REMOTE`. |
//! | `52`   | `4`  | `u32`      | `path_offset` | Byte offset into the trailing string pool.          |
//! | `56`   | `4`  | `u32`      | `path_len`    | UTF-8 byte length of the path in the string pool.   |
//! | `60`   | `4`  | `u32`      | `pad`         | Must be `0` (pads record to 64 bytes, power-of-2).  |
//!
//! ### Trailing UTF-8 String Pool (`string_pool_offset .. string_pool_offset + string_pool_len`)
//!
//! Concatenated UTF-8 normalized relative paths without NUL terminators. Total file length is
//! `string_pool_offset + string_pool_len`.

use std::fmt::{self, Write as _};
use std::net::Ipv6Addr;

use nativeview_resources::{validate_relative_asset_path, AssetError};
use sha2::{Digest, Sha256};

/// 8-byte magic header identifying an `assets.nvmanifest` binary table (`NVAM0001`).
pub const ASSET_MANIFEST_MAGIC: &[u8; 8] = b"NVAM0001";

/// Current binary format version of `assets.nvmanifest`.
pub const ASSET_MANIFEST_VERSION: u32 = 1;

/// Fixed 8-byte-aligned header size in bytes (`32`).
pub const ASSET_MANIFEST_HEADER_LEN: usize = 32;

/// Fixed power-of-2, 8-byte-aligned entry record stride in bytes (`64`).
pub const ASSET_MANIFEST_ENTRY_STRIDE: usize = 64;

/// Canonical filename emitted into app bundles alongside `assets/`.
pub const ASSET_MANIFEST_FILENAME: &str = "assets.nvmanifest";

/// Entry flag indicating the asset is packaged locally inside the app bundle.
pub const ASSET_FLAG_BUNDLED: u32 = 1 << 0;

/// Entry flag indicating the asset is available from the configured remote `base_url`.
pub const ASSET_FLAG_REMOTE: u32 = 1 << 1;

const KNOWN_ASSET_FLAGS: u32 = ASSET_FLAG_BUNDLED | ASSET_FLAG_REMOTE;
const MAX_BASE_URL_BYTES: usize = 4096;
const MAX_PATH_BYTES: usize = 4096;
const MAX_MANIFEST_ENTRIES: usize = 1_000_000;

/// Errors produced when building, encoding, decoding, or querying an [`AssetManifest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetManifestError {
    /// Header magic bytes do not match [`ASSET_MANIFEST_MAGIC`].
    InvalidMagic,
    /// Invalid header layout, alignment, padding, or string pool bounds.
    InvalidLayout(&'static str),
    /// Invalid or missing `base_url`.
    InvalidBaseUrl(String),
    /// Buffer ended before the expected field or entry completed.
    Truncated,
    /// Unexpected trailing bytes after the string pool.
    TrailingBytes(usize),
    /// Invalid UTF-8 in `base_url` or an entry path.
    InvalidUtf8,
    /// Invalid or unsafe relative asset path (leading `/`, `..`, `\`, control chars, etc.).
    InvalidPath(String),
    /// Entry flags contained unknown bits or neither `BUNDLED` nor `REMOTE`.
    InvalidFlags(u32),
    /// Two entries declared the same normalized relative path.
    DuplicatePath(String),
    /// Encoded table was not sorted by `(path_hash, path)`.
    UnsortedEntries,
    /// Encoded `path_hash` did not match `xxh64(path)`.
    HashMismatch {
        /// Normalized relative path of the offending entry.
        path: String,
        /// Hash stored in the manifest.
        stored: u64,
        /// Expected `xxh64(path)`.
        expected: u64,
    },
    /// `base_url` or field length exceeded format bounds.
    LimitExceeded(&'static str),
}

impl fmt::Display for AssetManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic => write!(f, "invalid assets.nvmanifest magic (expected NVAM0001)"),
            Self::InvalidLayout(msg) => write!(f, "invalid assets.nvmanifest layout: {msg}"),
            Self::InvalidBaseUrl(msg) => write!(f, "invalid assets.nvmanifest base_url: {msg}"),
            Self::Truncated => write!(f, "truncated assets.nvmanifest buffer"),
            Self::TrailingBytes(n) => write!(f, "unexpected {n} trailing bytes in assets.nvmanifest"),
            Self::InvalidUtf8 => write!(f, "invalid UTF-8 in assets.nvmanifest"),
            Self::InvalidPath(p) => write!(f, "invalid asset manifest path '{p}'"),
            Self::InvalidFlags(flags) => write!(f, "invalid asset manifest entry flags 0x{flags:08x}"),
            Self::DuplicatePath(p) => write!(f, "duplicate asset manifest path '{p}'"),
            Self::UnsortedEntries => write!(f, "assets.nvmanifest entries are not sorted"),
            Self::HashMismatch { path, stored, expected } => write!(
                f,
                "assets.nvmanifest hash mismatch for '{path}': stored 0x{stored:016x}, expected 0x{expected:016x}"
            ),
            Self::LimitExceeded(what) => write!(f, "assets.nvmanifest limit exceeded: {what}"),
        }
    }
}

impl std::error::Error for AssetManifestError {}

/// Computes the canonical 64-bit `xxh64` hash of a normalized relative asset path.
#[must_use]
#[inline]
pub const fn asset_path_hash(rel_path: &str) -> u64 {
    nativeview_hash::xxh64(rel_path.as_bytes(), 0)
}

/// Computes the SHA-256 digest of raw asset bytes.
#[must_use]
pub fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Formats a 32-byte SHA-256 digest as 64 lowercase hexadecimal ASCII characters.
#[must_use]
pub fn format_sha256_hex(digest: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Validates a normalized relative asset path (no leading `/`, no `..`, no `\`, no empty segments).
pub fn validate_manifest_rel_path(rel_path: &str) -> Result<(), AssetManifestError> {
    if rel_path.is_empty() || rel_path.len() > MAX_PATH_BYTES || rel_path.starts_with('/') {
        return Err(AssetManifestError::InvalidPath(rel_path.to_owned()));
    }
    validate_relative_asset_path(rel_path)
        .map(|_| ())
        .map_err(|_| AssetManifestError::InvalidPath(rel_path.to_owned()))
}

fn validate_base_url(
    base_url: &str,
    has_remote: bool,
    reject_trailing_slash: bool,
) -> Result<(), AssetManifestError> {
    if base_url.len() > MAX_BASE_URL_BYTES {
        return Err(AssetManifestError::LimitExceeded("base_url"));
    }
    if base_url.is_empty() {
        return if has_remote {
            Err(AssetManifestError::InvalidBaseUrl(
                "non-empty base_url is required when manifest contains remote entries".into(),
            ))
        } else {
            Ok(())
        };
    }
    if base_url.bytes().any(|b| {
        b <= 0x1F || b == 0x7F || b.is_ascii_whitespace() || matches!(b, b'?' | b'#' | b'@')
    }) || base_url.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(AssetManifestError::InvalidBaseUrl(
            "base_url must not contain whitespace, control characters, '?', '#', or '@'".into(),
        ));
    }
    if reject_trailing_slash && base_url.ends_with('/') {
        return Err(AssetManifestError::InvalidBaseUrl("base_url must not end with '/'".into()));
    }
    let rest = strip_scheme_ci(base_url, "https://")
        .or_else(|| strip_scheme_ci(base_url, "http://"))
        .ok_or_else(|| AssetManifestError::InvalidBaseUrl("base_url must start with 'http://' or 'https://'".into()))?;
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('\\') {
        return Err(AssetManifestError::InvalidBaseUrl("base_url is missing a valid host".into()));
    }
    if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open
            .find(']')
            .ok_or_else(|| AssetManifestError::InvalidBaseUrl("unterminated IPv6 host literal in base_url".into()))?;
        let host = &after_open[..close];
        if host.parse::<Ipv6Addr>().is_err() {
            return Err(AssetManifestError::InvalidBaseUrl(format!("invalid IPv6 host literal '[{host}]' in base_url")));
        }
        let tail = &after_open[close + 1..];
        if let Some(port_str) = tail.strip_prefix(':') {
            validate_port(port_str)?;
        } else if !tail.is_empty() {
            return Err(AssetManifestError::InvalidBaseUrl("unexpected characters after IPv6 host in base_url".into()));
        }
    } else {
        let (host, port_opt) = authority.rsplit_once(':').map_or((authority, None), |(h, p)| (h, Some(p)));
        if host.is_empty() || host.contains(':') || host.contains('[') || host.contains(']') {
            return Err(AssetManifestError::InvalidBaseUrl("base_url host is empty or malformed".into()));
        }
        if let Some(port_str) = port_opt {
            validate_port(port_str)?;
        }
    }
    Ok(())
}

fn validate_port(port_str: &str) -> Result<(), AssetManifestError> {
    if port_str.is_empty()
        || !port_str.bytes().all(|b| b.is_ascii_digit())
        || port_str.parse::<u16>().ok().is_none_or(|p| p == 0)
    {
        return Err(AssetManifestError::InvalidBaseUrl(format!("invalid port '{port_str}' in base_url")));
    }
    Ok(())
}

fn strip_scheme_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let b = s.as_bytes();
    let p = prefix.as_bytes();
    if b.len() >= p.len() && b[..p.len()].eq_ignore_ascii_case(p) {
        Some(&s[p.len()..])
    } else {
        None
    }
}

#[inline]
const fn align_up_8(n: usize) -> Option<usize> {
    match n.checked_add(7) {
        Some(v) => Some(v & !7),
        None => None,
    }
}

/// One entry in a binary [`AssetManifest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetManifestEntry {
    /// `const fn xxh64` hash of [`Self::path`].
    pub path_hash: u64,
    /// SHA-256 digest of the asset's raw bytes.
    pub sha256: [u8; 32],
    /// Uncompressed asset size in bytes.
    pub size: u64,
    /// Bitflags ([`ASSET_FLAG_BUNDLED`], [`ASSET_FLAG_REMOTE`]).
    pub flags: u32,
    /// Normalized relative path without leading `/` (e.g. `"icons/logo.png"`).
    pub path: String,
}

impl AssetManifestEntry {
    /// Constructs a validated entry, computing `path_hash` via [`asset_path_hash`].
    pub fn new(
        path: impl Into<String>,
        sha256: [u8; 32],
        size: u64,
        flags: u32,
    ) -> Result<Self, AssetManifestError> {
        let path = path.into();
        validate_manifest_rel_path(&path)?;
        if flags == 0 || (flags & !KNOWN_ASSET_FLAGS) != 0 {
            return Err(AssetManifestError::InvalidFlags(flags));
        }
        let path_hash = asset_path_hash(&path);
        Ok(Self { path_hash, sha256, size, flags, path })
    }

    /// Returns `true` if the asset is packaged inside the local app bundle.
    #[must_use]
    #[inline]
    pub const fn is_bundled(&self) -> bool {
        (self.flags & ASSET_FLAG_BUNDLED) != 0
    }

    /// Returns `true` if the asset is served from the remote `base_url`.
    #[must_use]
    #[inline]
    pub const fn is_remote(&self) -> bool {
        (self.flags & ASSET_FLAG_REMOTE) != 0
    }

    /// Returns the lowercase 64-character hexadecimal SHA-256 string for content-addressed URLs.
    #[must_use]
    pub fn sha256_hex(&self) -> String {
        format_sha256_hex(&self.sha256)
    }
}

/// Deterministic binary manifest (`assets.nvmanifest`) mapping relative asset paths to their
/// SHA-256 digest, byte size, delivery flags, and content-addressed remote URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetManifest {
    base_url: String,
    entries: Vec<AssetManifestEntry>,
}

impl AssetManifest {
    /// Builds a validated, canonically sorted [`AssetManifest`].
    ///
    /// Trailing `/` characters are trimmed from `base_url` so URL derivation is always
    /// `<base_url>/<sha256_hex>/<rel_path>`.
    pub fn new(
        base_url: impl Into<String>,
        mut entries: Vec<AssetManifestEntry>,
    ) -> Result<Self, AssetManifestError> {
        if entries.len() > MAX_MANIFEST_ENTRIES {
            return Err(AssetManifestError::LimitExceeded("entry_count"));
        }
        let mut has_remote = false;
        for entry in &entries {
            validate_manifest_rel_path(&entry.path)?;
            if entry.flags == 0 || (entry.flags & !KNOWN_ASSET_FLAGS) != 0 {
                return Err(AssetManifestError::InvalidFlags(entry.flags));
            }
            if entry.is_remote() {
                has_remote = true;
            }
            let expected = asset_path_hash(&entry.path);
            if entry.path_hash != expected {
                return Err(AssetManifestError::HashMismatch {
                    path: entry.path.clone(),
                    stored: entry.path_hash,
                    expected,
                });
            }
        }
        let base_url = base_url.into().trim_end_matches('/').to_owned();
        validate_base_url(&base_url, has_remote, true)?;

        entries.sort_by(|a, b| a.path_hash.cmp(&b.path_hash).then_with(|| a.path.cmp(&b.path)));
        for pair in entries.windows(2) {
            if pair[0].path == pair[1].path {
                return Err(AssetManifestError::DuplicatePath(pair[1].path.clone()));
            }
        }
        Ok(Self { base_url, entries })
    }

    /// Base URL without trailing `/` used to construct remote asset URLs.
    #[must_use]
    #[inline]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Sorted manifest entries.
    #[must_use]
    #[inline]
    pub fn entries(&self) -> &[AssetManifestEntry] {
        &self.entries
    }

    /// Number of asset entries in this manifest.
    #[must_use]
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when the manifest contains zero entries.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Encodes the manifest into its deterministic, 8-byte-aligned little-endian `NVAM0001`
    /// binary representation (32-byte header + padded `base_url` + 64-byte fixed-stride entries +
    /// trailing UTF-8 string pool).
    pub fn encode(&self) -> Result<Vec<u8>, AssetManifestError> {
        let entry_count = u32::try_from(self.entries.len()).map_err(|_| AssetManifestError::LimitExceeded("entry_count"))?;
        let base_url_len = u32::try_from(self.base_url.len()).map_err(|_| AssetManifestError::LimitExceeded("base_url"))?;
        let entries_off = ASSET_MANIFEST_HEADER_LEN
            .checked_add(self.base_url.len())
            .and_then(align_up_8)
            .ok_or(AssetManifestError::LimitExceeded("entries_offset"))?;
        let entries_offset = u32::try_from(entries_off).map_err(|_| AssetManifestError::LimitExceeded("entries_offset"))?;
        let pool_off = self
            .entries
            .len()
            .checked_mul(ASSET_MANIFEST_ENTRY_STRIDE)
            .and_then(|n| entries_off.checked_add(n))
            .ok_or(AssetManifestError::LimitExceeded("string_pool_offset"))?;
        let string_pool_offset = u32::try_from(pool_off).map_err(|_| AssetManifestError::LimitExceeded("string_pool_offset"))?;
        let pool_len = self
            .entries
            .iter()
            .try_fold(0usize, |acc, e| acc.checked_add(e.path.len()))
            .ok_or(AssetManifestError::LimitExceeded("string_pool_len"))?;
        let string_pool_len = u32::try_from(pool_len).map_err(|_| AssetManifestError::LimitExceeded("string_pool_len"))?;
        let total_len = pool_off.checked_add(pool_len).ok_or(AssetManifestError::LimitExceeded("manifest_size"))?;

        let mut out = Vec::with_capacity(total_len);
        out.extend_from_slice(ASSET_MANIFEST_MAGIC);
        for word in [entry_count, base_url_len, entries_offset, string_pool_offset, string_pool_len, 0u32] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out.extend_from_slice(self.base_url.as_bytes());
        out.resize(entries_off, 0u8);

        let mut cur_path_offset = 0u32;
        for entry in &self.entries {
            let path_len = u32::try_from(entry.path.len()).map_err(|_| AssetManifestError::LimitExceeded("path_len"))?;
            out.extend_from_slice(&entry.path_hash.to_le_bytes());
            out.extend_from_slice(&entry.sha256);
            out.extend_from_slice(&entry.size.to_le_bytes());
            for word in [entry.flags, cur_path_offset, path_len, 0u32] {
                out.extend_from_slice(&word.to_le_bytes());
            }
            cur_path_offset = cur_path_offset
                .checked_add(path_len)
                .ok_or(AssetManifestError::LimitExceeded("string_pool_len"))?;
        }
        for entry in &self.entries {
            out.extend_from_slice(entry.path.as_bytes());
        }
        debug_assert_eq!(out.len(), total_len);
        Ok(out)
    }

    /// Decodes and validates a binary `NVAM0001` manifest buffer.
    pub fn decode(bytes: &[u8]) -> Result<Self, AssetManifestError> {
        if bytes.len() < ASSET_MANIFEST_HEADER_LEN {
            return Err(AssetManifestError::Truncated);
        }
        if &bytes[0..8] != ASSET_MANIFEST_MAGIC {
            return Err(AssetManifestError::InvalidMagic);
        }
        let entry_count = read_u32_le(bytes, 8)? as usize;
        if entry_count > MAX_MANIFEST_ENTRIES {
            return Err(AssetManifestError::LimitExceeded("entry_count"));
        }
        let base_url_len = read_u32_le(bytes, 12)? as usize;
        if base_url_len > MAX_BASE_URL_BYTES {
            return Err(AssetManifestError::LimitExceeded("base_url"));
        }
        let entries_offset = read_u32_le(bytes, 16)? as usize;
        let string_pool_offset = read_u32_le(bytes, 20)? as usize;
        let string_pool_len = read_u32_le(bytes, 24)? as usize;
        let reserved = read_u32_le(bytes, 28)?;
        if reserved != 0 {
            return Err(AssetManifestError::InvalidLayout("non-zero header reserved field"));
        }

        let base_url_end = ASSET_MANIFEST_HEADER_LEN
            .checked_add(base_url_len)
            .ok_or(AssetManifestError::InvalidLayout("base_url_len overflow"))?;
        let expected_entries_offset = align_up_8(base_url_end)
            .ok_or(AssetManifestError::InvalidLayout("entries_offset overflow"))?;
        if entries_offset % 8 != 0 || entries_offset != expected_entries_offset {
            return Err(AssetManifestError::InvalidLayout("entries_offset != align_up_8(32 + base_url_len)"));
        }
        let entries_byte_len = entry_count
            .checked_mul(ASSET_MANIFEST_ENTRY_STRIDE)
            .ok_or(AssetManifestError::InvalidLayout("entry table size overflow"))?;
        let expected_string_pool_offset = entries_offset
            .checked_add(entries_byte_len)
            .ok_or(AssetManifestError::InvalidLayout("string_pool_offset overflow"))?;
        if string_pool_offset % 8 != 0 || string_pool_offset != expected_string_pool_offset {
            return Err(AssetManifestError::InvalidLayout("string_pool_offset != entries_offset + entry_count * 64"));
        }
        let expected_total_len = string_pool_offset
            .checked_add(string_pool_len)
            .ok_or(AssetManifestError::InvalidLayout("total manifest size overflow"))?;
        if bytes.len() < expected_total_len {
            return Err(AssetManifestError::Truncated);
        }
        if bytes.len() > expected_total_len {
            return Err(AssetManifestError::TrailingBytes(bytes.len() - expected_total_len));
        }
        let base_url = std::str::from_utf8(&bytes[ASSET_MANIFEST_HEADER_LEN..base_url_end])
            .map_err(|_| AssetManifestError::InvalidUtf8)?
            .to_owned();
        if bytes[base_url_end..entries_offset].iter().any(|&b| b != 0) {
            return Err(AssetManifestError::InvalidLayout("non-zero base_url alignment padding"));
        }

        let string_pool = &bytes[string_pool_offset..expected_total_len];
        let mut entries: Vec<AssetManifestEntry> = Vec::with_capacity(entry_count.min(1024));
        let mut has_remote = false;

        for i in 0..entry_count {
            let off = entries_offset + i * ASSET_MANIFEST_ENTRY_STRIDE;
            let path_hash = read_u64_le(bytes, off)?;
            let mut sha256 = [0u8; 32];
            sha256.copy_from_slice(&bytes[off + 8..off + 40]);
            let size = read_u64_le(bytes, off + 40)?;
            let flags = read_u32_le(bytes, off + 48)?;
            let path_offset = read_u32_le(bytes, off + 52)? as usize;
            let path_len = read_u32_le(bytes, off + 56)? as usize;
            let pad = read_u32_le(bytes, off + 60)?;
            if pad != 0 {
                return Err(AssetManifestError::InvalidLayout("non-zero entry pad field"));
            }
            if path_len > MAX_PATH_BYTES {
                return Err(AssetManifestError::LimitExceeded("path_len"));
            }
            let path_end = path_offset
                .checked_add(path_len)
                .ok_or(AssetManifestError::InvalidLayout("entry path range overflow"))?;
            let path_bytes = string_pool
                .get(path_offset..path_end)
                .ok_or(AssetManifestError::InvalidLayout("entry path slice out of string pool bounds"))?;
            let path = std::str::from_utf8(path_bytes)
                .map_err(|_| AssetManifestError::InvalidUtf8)?
                .to_owned();
            validate_manifest_rel_path(&path)?;
            if flags == 0 || (flags & !KNOWN_ASSET_FLAGS) != 0 {
                return Err(AssetManifestError::InvalidFlags(flags));
            }
            if (flags & ASSET_FLAG_REMOTE) != 0 {
                has_remote = true;
            }
            let expected = asset_path_hash(&path);
            if path_hash != expected {
                return Err(AssetManifestError::HashMismatch {
                    path,
                    stored: path_hash,
                    expected,
                });
            }
            if let Some(prev) = entries.last() {
                match prev.path_hash.cmp(&path_hash).then_with(|| prev.path.cmp(&path)) {
                    std::cmp::Ordering::Less => {}
                    std::cmp::Ordering::Equal => {
                        return Err(AssetManifestError::DuplicatePath(path));
                    }
                    std::cmp::Ordering::Greater => {
                        return Err(AssetManifestError::UnsortedEntries);
                    }
                }
            }
            entries.push(AssetManifestEntry { path_hash, sha256, size, flags, path });
        }

        validate_base_url(&base_url, has_remote, true)?;
        Ok(Self { base_url, entries })
    }

    /// Looks up a normalized relative path in O(log N) via `xxh64` binary search, scanning all
    /// entries matching `path_hash` with exact path comparison to handle hash collisions cleanly.
    ///
    /// Rejects unsafe paths (`..`, leading `/`, `\`, etc.) with [`AssetManifestError::InvalidPath`].
    pub fn lookup(&self, rel_path: &str) -> Result<Option<&AssetManifestEntry>, AssetManifestError> {
        validate_manifest_rel_path(rel_path)?;
        let target_hash = asset_path_hash(rel_path);
        let idx = self.entries.partition_point(|e| e.path_hash < target_hash);
        for entry in self.entries.get(idx..).unwrap_or(&[]) {
            if entry.path_hash != target_hash {
                break;
            }
            if entry.path == rel_path {
                return Ok(Some(entry));
            }
        }
        Ok(None)
    }

    /// Derives the content-addressed remote URL `<base_url>/<sha256_hex>/<rel_path>` for `entry`.
    #[must_use]
    pub fn remote_url(&self, entry: &AssetManifestEntry) -> String {
        let hex = entry.sha256_hex();
        let mut out = String::with_capacity(self.base_url.len() + 1 + 64 + 1 + entry.path.len());
        out.push_str(&self.base_url);
        out.push('/');
        out.push_str(&hex);
        out.push('/');
        encode_url_rel_path(&mut out, &entry.path);
        out
    }

    /// Looks up `rel_path` and returns its remote URL when present and marked [`ASSET_FLAG_REMOTE`].
    pub fn remote_url_for(&self, rel_path: &str) -> Result<Option<String>, AssetManifestError> {
        Ok(self
            .lookup(rel_path)?
            .filter(|entry| entry.is_remote())
            .map(|entry| self.remote_url(entry)))
    }
}

/// Percent-encodes non-unreserved bytes in a validated relative asset path while keeping `/` literal.
fn encode_url_rel_path(out: &mut String, rel_path: &str) {
    for byte in rel_path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32, AssetManifestError> {
    let s = bytes.get(offset..offset + 4).ok_or(AssetManifestError::Truncated)?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64_le(bytes: &[u8], offset: usize) -> Result<u64, AssetManifestError> {
    let s = bytes.get(offset..offset + 8).ok_or(AssetManifestError::Truncated)?;
    Ok(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}

impl From<AssetManifestError> for AssetError {
    fn from(err: AssetManifestError) -> Self {
        match err {
            AssetManifestError::InvalidPath(_) => Self::PathTraversal,
            other => Self::Io(other.to_string()),
        }
    }
}
