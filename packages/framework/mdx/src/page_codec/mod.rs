//! Compact little-endian binary codecs for pre-compiled [`CompiledPage`] (`*.nv-page`) and site
//! navigation manifests ([`NavManifest`], `pages/manifest.nv-nav`) with trailing XXH64 checksums.
//!
//! Designed for SSG-native web delivery: pages are compiled and syntax-highlighted once at build
//! time on the host, serialized into content-hashed `pages/<slug>.<h>.nv-page` blobs, and decoded
//! directly in the browser with zero runtime Markdown parser or syntax-highlighter grammars.

mod blocks;
mod inlines;
mod nav_manifest;
mod page;
mod site_remote;
#[cfg(test)]
mod tests;

use std::fmt;

use nativeview_codec::{ByteReader, ByteWriter, CodecError, DEFAULT_MAX_BYTES};
use nativeview_hash::xxh64;

use crate::ast::{CompiledPage, normalize_route};

pub use self::nav_manifest::{NavManifest, NavPageMeta};
pub use self::site_remote::PageLoader;
#[cfg(all(feature = "compile", not(target_arch = "wasm32")))]
pub(crate) use self::blocks::write_blocks;
pub(crate) use self::blocks::read_blocks;
#[cfg(all(feature = "compile", not(target_arch = "wasm32")))]
pub(crate) use self::blocks::write_highlighted;
pub(crate) use self::blocks::read_highlighted;
#[cfg(all(feature = "compile", not(target_arch = "wasm32")))]
pub(crate) use self::page::write_toc;
pub(crate) use self::page::read_toc;
pub(crate) use self::site_remote::RemotePageSlot;

/// 16-byte ASCII magic header identifying a binary [`CompiledPage`] (`*.nv-page`) artifact.
pub const PAGE_MAGIC: &[u8; 16] = b"NV_MDX_PAGE\0\0\0\0\0";
/// Current binary [`CompiledPage`] wire format version.
pub const PAGE_VERSION: u16 = 3;

/// 16-byte ASCII magic header identifying a binary [`NavManifest`] (`pages/manifest.nv-nav`) artifact.
pub const NAV_MANIFEST_MAGIC: &[u8; 16] = b"NV_MDX_NAVM\0\0\0\0\0";
/// Current binary [`NavManifest`] wire format version.
pub const NAV_MANIFEST_VERSION: u16 = 1;
/// Canonical static-site relative path for the compiled navigation manifest.
pub const NAV_MANIFEST_FILE_NAME: &str = "pages/manifest.nv-nav";

pub(crate) const HEADER_BYTES: usize = 16 + 2 + 2;
pub(crate) const CHECKSUM_BYTES: usize = 8;
pub(crate) const MAX_AST_DEPTH: usize = 64;

/// Typed encoding/decoding error for binary `*.nv-page` and `pages/manifest.nv-nav` buffers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageCodecError {
    /// Buffer is shorter than the fixed header and trailing XXH64 checksum.
    TooShort,
    /// Leading 16 bytes did not match the expected magic header.
    InvalidMagic([u8; 16]),
    /// Wire format version is not supported by this decoder.
    UnsupportedVersion(u16),
    /// Reserved header bytes were non-zero.
    NonZeroReserved(u16),
    /// Trailing XXH64 checksum did not match the payload bytes.
    ChecksumMismatch {
        /// Checksum recorded in the 8-byte trailer.
        expected: u64,
        /// Checksum computed over the payload.
        actual: u64,
    },
    /// Buffer ended before all declared fields were read.
    UnexpectedEof,
    /// Embedded string field was not valid UTF-8.
    InvalidUtf8,
    /// Enum discriminant or boolean byte was out of range.
    InvalidTag {
        /// Logical type name whose tag failed validation.
        kind: &'static str,
        /// Raw byte read from the wire.
        raw: u8,
    },
    /// Nested AST or navigation tree exceeded [`MAX_AST_DEPTH`].
    DepthExceeded(usize),
    /// Sequence length exceeded codec bounds.
    LenOverflow,
    /// A highlight span overlapped its predecessor, left its code block, or split a UTF-8 character.
    InvalidSpan,
    /// Unexpected bytes remained after the decoded payload.
    TrailingBytes(usize),
}

impl From<CodecError> for PageCodecError {
    #[inline]
    fn from(err: CodecError) -> Self {
        match err {
            CodecError::InvalidUtf8 => Self::InvalidUtf8,
            CodecError::NonZeroReserved(v) => Self::NonZeroReserved(v as u16),
            CodecError::TrailingBytes(n) => Self::TrailingBytes(n),
            CodecError::BadBool(raw) => Self::InvalidTag { kind: "bool", raw },
            CodecError::BadEnum { ty, raw } => Self::InvalidTag {
                kind: ty,
                raw: raw as u8,
            },
            CodecError::DepthExceeded { max } => Self::DepthExceeded(max),
            CodecError::LenOverflow { .. } => Self::LenOverflow,
            CodecError::Truncated { .. } | CodecError::BadMagic | CodecError::BadVersion(_) => {
                Self::UnexpectedEof
            }
        }
    }
}

impl fmt::Display for PageCodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => f.write_str("mdx binary buffer too short"),
            Self::InvalidMagic(m) => write!(f, "invalid mdx binary magic: {m:?}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported mdx binary version: {v}"),
            Self::NonZeroReserved(r) => write!(f, "non-zero reserved header field: {r}"),
            Self::ChecksumMismatch { expected, actual } => write!(
                f,
                "mdx binary checksum mismatch: expected {expected:#018x}, got {actual:#018x}"
            ),
            Self::UnexpectedEof => f.write_str("unexpected end of mdx binary buffer"),
            Self::InvalidUtf8 => f.write_str("invalid UTF-8 string in mdx binary buffer"),
            Self::InvalidTag { kind, raw } => write!(f, "invalid {kind} tag: {raw}"),
            Self::DepthExceeded(max) => write!(f, "nested mdx structure exceeded max depth {max}"),
            Self::LenOverflow => f.write_str("mdx binary length overflow"),
            Self::InvalidSpan => f.write_str("mdx highlight span out of range"),
            Self::TrailingBytes(n) => write!(f, "mdx binary buffer has {n} trailing bytes"),
        }
    }
}

impl std::error::Error for PageCodecError {}

/// Encoder and bounds-checked decoder for pre-compiled [`CompiledPage`] (`*.nv-page`) blobs.
pub struct PageCodec;

impl PageCodec {
    /// Encodes `page` (including pre-tokenized code-block `HighlightLine`s) into a checksummed
    /// little-endian binary buffer.
    pub fn encode(page: &CompiledPage) -> Result<Vec<u8>, PageCodecError> {
        page::encode_page(page)
    }

    /// Decodes a checksummed `*.nv-page` buffer without panicking on malformed or hostile input.
    pub fn decode(bytes: &[u8]) -> Result<CompiledPage, PageCodecError> {
        page::decode_page(bytes)
    }
}

/// Encoder and bounds-checked decoder for [`NavManifest`] (`pages/manifest.nv-nav`) blobs.
pub struct NavManifestCodec;

impl NavManifestCodec {
    /// Encodes `manifest` into a checksummed little-endian binary buffer.
    pub fn encode(manifest: &NavManifest) -> Result<Vec<u8>, PageCodecError> {
        nav_manifest::encode_manifest(manifest)
    }

    /// Decodes a checksummed `pages/manifest.nv-nav` buffer without panicking on malformed input.
    pub fn decode(bytes: &[u8]) -> Result<NavManifest, PageCodecError> {
        nav_manifest::decode_manifest(bytes)
    }
}

/// Converts a normalized content route (e.g. `"/modules/camera"`) into a filesystem-safe flat
/// filename slug (`"modules__camera"`, with `"/"` mapping to `"index"`).
#[must_use]
pub fn page_asset_slug(route: &str) -> String {
    let norm = normalize_route(route);
    let trimmed = norm.trim_start_matches('/');
    if trimmed.is_empty() {
        return "index".to_owned();
    }
    let mut out = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        match ch {
            '/' => out.push_str("__"),
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' => out.push(ch),
            _ => out.push('_'),
        }
    }
    if out.is_empty() {
        "index".to_owned()
    } else {
        out
    }
}

pub(crate) fn begin_envelope(magic: &[u8; 16], version: u16, capacity: usize) -> ByteWriter {
    let mut w = ByteWriter::with_capacity(HEADER_BYTES + capacity + CHECKSUM_BYTES);
    w.write_raw(magic);
    w.write_u16(version);
    w.write_u16(0);
    w
}

pub(crate) fn finish_envelope(mut w: ByteWriter) -> Vec<u8> {
    let checksum = xxh64(w.as_slice(), 0);
    w.write_u64(checksum);
    w.into_bytes()
}

pub(crate) fn open_envelope<'a>(
    bytes: &'a [u8],
    expected_magic: &[u8; 16],
    expected_version: u16,
) -> Result<ByteReader<'a>, PageCodecError> {
    if bytes.len() < HEADER_BYTES + CHECKSUM_BYTES {
        return Err(PageCodecError::TooShort);
    }
    let payload_len = bytes.len() - CHECKSUM_BYTES;
    let payload = &bytes[..payload_len];
    let mut r = ByteReader::new(payload);

    let magic = r.read_array::<16>()?;
    if &magic != expected_magic {
        return Err(PageCodecError::InvalidMagic(magic));
    }
    let version = r.read_u16()?;
    if version != expected_version {
        return Err(PageCodecError::UnsupportedVersion(version));
    }
    r.expect_zero(2)?;

    let expected_ck = ByteReader::new(&bytes[payload_len..]).read_u64()?;
    let actual_ck = xxh64(payload, 0);
    if expected_ck != actual_ck {
        return Err(PageCodecError::ChecksumMismatch {
            expected: expected_ck,
            actual: actual_ck,
        });
    }
    Ok(r)
}

#[inline]
pub(crate) fn write_count(w: &mut ByteWriter, len: usize) -> Result<(), PageCodecError> {
    let v = u32::try_from(len).map_err(|_| PageCodecError::LenOverflow)?;
    w.write_var_u32(v);
    Ok(())
}

#[inline]
pub(crate) fn read_count(
    r: &mut ByteReader<'_>,
    min_elem_bytes: usize,
) -> Result<usize, PageCodecError> {
    let count = r.read_var_u32()? as usize;
    if count > DEFAULT_MAX_BYTES {
        return Err(PageCodecError::LenOverflow);
    }
    if min_elem_bytes > 0 && count > r.remaining() / min_elem_bytes {
        return Err(PageCodecError::UnexpectedEof);
    }
    Ok(count)
}

#[inline]
pub(crate) fn write_compact_str(w: &mut ByteWriter, s: &str) -> Result<(), PageCodecError> {
    if s.len() > DEFAULT_MAX_BYTES {
        return Err(PageCodecError::LenOverflow);
    }
    write_count(w, s.len())?;
    w.write_raw(s.as_bytes());
    Ok(())
}

#[inline]
pub(crate) fn read_compact_string(r: &mut ByteReader<'_>) -> Result<String, PageCodecError> {
    let len = r.read_var_u32()? as usize;
    if len > DEFAULT_MAX_BYTES {
        return Err(PageCodecError::LenOverflow);
    }
    let raw = r.read_exact(len)?;
    let s = core::str::from_utf8(raw).map_err(|_| PageCodecError::InvalidUtf8)?;
    Ok(s.to_owned())
}

#[inline]
pub(crate) fn write_opt_compact_str(
    w: &mut ByteWriter,
    s: Option<&str>,
) -> Result<(), PageCodecError> {
    match s {
        Some(val) => {
            w.write_bool(true);
            write_compact_str(w, val)
        }
        None => {
            w.write_bool(false);
            Ok(())
        }
    }
}

#[inline]
pub(crate) fn read_opt_compact_string(
    r: &mut ByteReader<'_>,
) -> Result<Option<String>, PageCodecError> {
    if r.read_bool()? {
        Ok(Some(read_compact_string(r)?))
    } else {
        Ok(None)
    }
}

#[inline]
pub(crate) fn write_usize(w: &mut ByteWriter, v: usize) -> Result<(), PageCodecError> {
    let n = u64::try_from(v).map_err(|_| PageCodecError::LenOverflow)?;
    w.write_var_u64(n);
    Ok(())
}

#[inline]
pub(crate) fn read_usize(r: &mut ByteReader<'_>) -> Result<usize, PageCodecError> {
    let n = r.read_var_u64()?;
    usize::try_from(n).map_err(|_| PageCodecError::LenOverflow)
}

pub(crate) fn check_depth(depth: usize) -> Result<(), PageCodecError> {
    if depth > MAX_AST_DEPTH {
        Err(PageCodecError::DepthExceeded(MAX_AST_DEPTH))
    } else {
        Ok(())
    }
}
