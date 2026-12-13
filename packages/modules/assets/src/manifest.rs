//! Binary `assets.nvmanifest` (`NVAM0001`) encoder, parser, and O(log N) lookup table.
//!
//! Shared between `nv build` asset staging and runtime [`RemoteAssetSource`] / [`HybridAssetSource`]
//! resolution. Zero `serde_json`, deterministic little-endian wire encoding, and `const fn xxh64`
//! path hashing.

use std::fmt::{self, Write as _};

use nativeview_resources::{validate_relative_asset_path, AssetError};
use sha2::{Digest, Sha256};

/// 8-byte magic header identifying an `assets.nvmanifest` binary table (`NVAM0001`).
pub const ASSET_MANIFEST_MAGIC: &[u8; 8] = b"NVAM0001";

/// Current binary format version of `assets.nvmanifest`.
pub const ASSET_MANIFEST_VERSION: u32 = 1;

/// Canonical filename emitted into app bundles alongside `assets/`.
pub const ASSET_MANIFEST_FILENAME: &str = "assets.nvmanifest";

/// Entry flag indicating the asset is packaged locally inside the app bundle.
pub const ASSET_FLAG_BUNDLED: u32 = 1 << 0;

/// Entry flag indicating the asset is available from the configured remote `base_url`.
pub const ASSET_FLAG_REMOTE: u32 = 1 << 1;

const KNOWN_ASSET_FLAGS: u32 = ASSET_FLAG_BUNDLED | ASSET_FLAG_REMOTE;
const HEADER_FIXED_LEN: usize = 8 + 4 + 4 + 4;
const ENTRY_FIXED_LEN: usize = 8 + 32 + 8 + 4 + 4;
const MAX_BASE_URL_BYTES: usize = 4096;
const MAX_PATH_BYTES: usize = 4096;
const MAX_MANIFEST_ENTRIES: usize = 1_000_000;

/// Errors produced when building, encoding, decoding, or querying an [`AssetManifest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetManifestError {
    /// Header magic bytes do not match [`ASSET_MANIFEST_MAGIC`].
    InvalidMagic,
    /// Unsupported binary format version.
    UnsupportedVersion(u32),
    /// Buffer ended before the expected field or entry completed.
    Truncated,
    /// Unexpected trailing bytes after the final entry.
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
            Self::UnsupportedVersion(v) => write!(f, "unsupported assets.nvmanifest version {v}"),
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
        let base_url = base_url.into().trim_end_matches('/').to_owned();
        if base_url.len() > MAX_BASE_URL_BYTES {
            return Err(AssetManifestError::LimitExceeded("base_url"));
        }
        if entries.len() > MAX_MANIFEST_ENTRIES {
            return Err(AssetManifestError::LimitExceeded("entry_count"));
        }
        for entry in &entries {
            validate_manifest_rel_path(&entry.path)?;
            if entry.flags == 0 || (entry.flags & !KNOWN_ASSET_FLAGS) != 0 {
                return Err(AssetManifestError::InvalidFlags(entry.flags));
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

    /// Encodes the manifest into its deterministic little-endian `NVAM0001` binary representation.
    pub fn encode(&self) -> Result<Vec<u8>, AssetManifestError> {
        let entry_count = u32::try_from(self.entries.len())
            .map_err(|_| AssetManifestError::LimitExceeded("entry_count"))?;
        let base_url_len = u32::try_from(self.base_url.len())
            .map_err(|_| AssetManifestError::LimitExceeded("base_url"))?;
        let paths_total: usize = self.entries.iter().map(|e| e.path.len()).sum();
        let total = HEADER_FIXED_LEN
            + self.base_url.len()
            + self.entries.len().saturating_mul(ENTRY_FIXED_LEN)
            + paths_total;
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(ASSET_MANIFEST_MAGIC);
        out.extend_from_slice(&ASSET_MANIFEST_VERSION.to_le_bytes());
        out.extend_from_slice(&entry_count.to_le_bytes());
        out.extend_from_slice(&base_url_len.to_le_bytes());
        out.extend_from_slice(self.base_url.as_bytes());
        for entry in &self.entries {
            let path_len = u32::try_from(entry.path.len())
                .map_err(|_| AssetManifestError::LimitExceeded("path_len"))?;
            out.extend_from_slice(&entry.path_hash.to_le_bytes());
            out.extend_from_slice(&entry.sha256);
            out.extend_from_slice(&entry.size.to_le_bytes());
            out.extend_from_slice(&entry.flags.to_le_bytes());
            out.extend_from_slice(&path_len.to_le_bytes());
            out.extend_from_slice(entry.path.as_bytes());
        }
        Ok(out)
    }

    /// Decodes and validates a binary `NVAM0001` manifest buffer.
    pub fn decode(bytes: &[u8]) -> Result<Self, AssetManifestError> {
        if bytes.len() < HEADER_FIXED_LEN {
            return Err(AssetManifestError::Truncated);
        }
        if &bytes[0..8] != ASSET_MANIFEST_MAGIC {
            return Err(AssetManifestError::InvalidMagic);
        }
        let version = read_u32_le(bytes, 8)?;
        if version != ASSET_MANIFEST_VERSION {
            return Err(AssetManifestError::UnsupportedVersion(version));
        }
        let entry_count = read_u32_le(bytes, 12)? as usize;
        if entry_count > MAX_MANIFEST_ENTRIES {
            return Err(AssetManifestError::LimitExceeded("entry_count"));
        }
        let base_url_len = read_u32_le(bytes, 16)? as usize;
        if base_url_len > MAX_BASE_URL_BYTES {
            return Err(AssetManifestError::LimitExceeded("base_url"));
        }
        let mut pos = HEADER_FIXED_LEN;
        let base_url_bytes = take_slice(bytes, &mut pos, base_url_len)?;
        let base_url = std::str::from_utf8(base_url_bytes)
            .map_err(|_| AssetManifestError::InvalidUtf8)?
            .trim_end_matches('/')
            .to_owned();

        let mut entries: Vec<AssetManifestEntry> = Vec::with_capacity(entry_count.min(1024));
        for _ in 0..entry_count {
            let path_hash = read_u64_le(bytes, pos)?;
            pos += 8;
            let sha_slice = take_slice(bytes, &mut pos, 32)?;
            let mut sha256 = [0u8; 32];
            sha256.copy_from_slice(sha_slice);
            let size = read_u64_le(bytes, pos)?;
            pos += 8;
            let flags = read_u32_le(bytes, pos)?;
            pos += 4;
            let path_len = read_u32_le(bytes, pos)? as usize;
            pos += 4;
            if path_len > MAX_PATH_BYTES {
                return Err(AssetManifestError::LimitExceeded("path_len"));
            }
            let path_bytes = take_slice(bytes, &mut pos, path_len)?;
            let path = std::str::from_utf8(path_bytes)
                .map_err(|_| AssetManifestError::InvalidUtf8)?
                .to_owned();
            validate_manifest_rel_path(&path)?;
            if flags == 0 || (flags & !KNOWN_ASSET_FLAGS) != 0 {
                return Err(AssetManifestError::InvalidFlags(flags));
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
        if pos != bytes.len() {
            return Err(AssetManifestError::TrailingBytes(bytes.len() - pos));
        }
        Ok(Self { base_url, entries })
    }

    /// Looks up a normalized relative path in O(log N) via `xxh64` binary search with exact
    /// path comparison to eliminate hash-collision ambiguity.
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
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or(AssetManifestError::Truncated)?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64_le(bytes: &[u8], offset: usize) -> Result<u64, AssetManifestError> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or(AssetManifestError::Truncated)?;
    Ok(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

fn take_slice<'a>(bytes: &'a [u8], pos: &mut usize, len: usize) -> Result<&'a [u8], AssetManifestError> {
    let end = pos.checked_add(len).ok_or(AssetManifestError::Truncated)?;
    let slice = bytes.get(*pos..end).ok_or(AssetManifestError::Truncated)?;
    *pos = end;
    Ok(slice)
}

impl From<AssetManifestError> for AssetError {
    fn from(err: AssetManifestError) -> Self {
        match err {
            AssetManifestError::InvalidPath(_) => Self::PathTraversal,
            other => Self::Io(other.to_string()),
        }
    }
}
