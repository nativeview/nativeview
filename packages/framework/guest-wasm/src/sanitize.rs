//! `NV02` `ImageSrc` and font URI sanitizer.
//!
//! Inspects every `NV02` commit emitted by a WASM guest before publication into `SurfaceRuntime`:
//! - Rejects `file://`, `nv-path://`, `content://`, `javascript:`, path traversal (`..` raw or
//!   percent-encoded), oversized `data:` URIs, and non-`https://`/`asset://` schemes (except
//!   loopback `http://` when `allow_local_dev` is explicitly enabled).
//! - Rewrites `asset://<rel>` against `manifest.asset_base` without ever touching process-wide
//!   `AssetSourceChain::global()` or `FontSourceChain::global()`.
//! - Fast path: frames without rewritten URIs return `Cow::Borrowed(frame)` with zero allocations.

use std::borrow::Cow;

use nativeview_abi::table::MAX_TABLE_SLOTS;
use nativeview_abi::Key64;
use nativeview_http::parse_url;
use nativeview_store::wire::{WireDecoder, WireError, HEADER_WORDS, Op};

use crate::error::SanitizeError;

/// Default maximum byte length of an inline `data:` URI (256 KiB).
pub const DEFAULT_MAX_DATA_URI_BYTES: usize = 256 * 1024;

/// Default maximum byte length of an inline `ImageSrc::EncodedBytes` blob (32 MiB).
pub const DEFAULT_MAX_INLINE_IMAGE_BYTES: usize = 32 * 1024 * 1024;

/// Maximum URL length accepted in `ImageSrc` / font URIs (8 KiB).
pub const MAX_SANITIZED_URI_BYTES: usize = 8 * 1024;

const IMAGE_SRC_KIND: Key64 = Key64::of("nv.res.image_src");
const FONT_SRC_KIND: Key64 = Key64::of("nv.res.font_src");
const FONT_KIND: Key64 = Key64::of("nv.res.font");
const TYPOGRAPHY_TABLE_KEY: Key64 = Key64::of("nv.typography");

const ALLOWED_DATA_MEDIA_PREFIXES: &[&str] = &[
    "data:image/png",
    "data:image/jpeg",
    "data:image/webp",
    "data:image/gif",
    "data:image/svg+xml",
    "data:font/woff2",
    "data:font/woff",
    "data:font/ttf",
    "data:font/otf",
    "data:application/font-woff",
];

/// Policy parameters for [`Nv02Sanitizer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nv02SanitizerConfig {
    /// Canonical base URL used to rewrite `asset://<rel>` URIs (from `manifest.asset_base`).
    pub asset_base: Option<String>,
    /// Permits loopback `http://` URIs only when explicit local dev mode is active.
    pub allow_local_dev: bool,
    /// Maximum accepted byte length for `data:` URIs.
    pub max_data_uri_bytes: usize,
    /// Maximum accepted byte length for `ImageSrc::EncodedBytes` inline blobs.
    pub max_inline_image_bytes: usize,
}

impl Default for Nv02SanitizerConfig {
    fn default() -> Self {
        Self {
            asset_base: None,
            allow_local_dev: false,
            max_data_uri_bytes: DEFAULT_MAX_DATA_URI_BYTES,
            max_inline_image_bytes: DEFAULT_MAX_INLINE_IMAGE_BYTES,
        }
    }
}

/// Stateful per-session `NV02` frame sanitizer tracking declared wire table slots across frames.
#[derive(Debug, Clone)]
pub struct Nv02Sanitizer {
    config: Nv02SanitizerConfig,
    /// Normalized `asset_base` guaranteed to end with `'/'` when present.
    normalized_asset_base: Option<String>,
    /// Wire slot -> declared table `Key64` (`0` = undeclared).
    wire_tables: [Key64; MAX_TABLE_SLOTS],
}

impl Nv02Sanitizer {
    /// Creates a new sanitizer from `config`, validating `asset_base` if supplied.
    pub fn new(config: Nv02SanitizerConfig) -> Result<Self, SanitizeError> {
        let normalized_asset_base = match config.asset_base.as_deref() {
            None => None,
            Some(raw) => Some(normalize_asset_base(raw, config.allow_local_dev)?),
        };
        Ok(Self {
            config,
            normalized_asset_base,
            wire_tables: [Key64(0); MAX_TABLE_SLOTS],
        })
    }

    /// Resets per-session declared table mappings (e.g. after a keyframe reset).
    pub fn reset(&mut self) {
        self.wire_tables = [Key64(0); MAX_TABLE_SLOTS];
    }

    /// Validates and optionally rewrites one `ImageSrc` or font URI string.
    pub fn sanitize_uri<'a>(
        &self,
        context: &'static str,
        raw: &'a str,
    ) -> Result<Cow<'a, str>, SanitizeError> {
        if raw.is_empty() {
            return Ok(Cow::Borrowed(""));
        }
        if raw.len() > self.config.max_data_uri_bytes.max(MAX_SANITIZED_URI_BYTES) {
            return Err(SanitizeError::ForbiddenUri {
                context,
                reason: "URI exceeds maximum byte length".into(),
            });
        }
        if raw.bytes().any(|b| b < 0x20 || b == 0x7F) {
            return Err(SanitizeError::ForbiddenUri {
                context,
                reason: "URI contains ASCII control characters".into(),
            });
        }
        let trimmed = raw.trim();
        if trimmed.len() != raw.len() {
            return Err(SanitizeError::ForbiddenUri {
                context,
                reason: "URI must not contain leading or trailing whitespace".into(),
            });
        }

        let lower_prefix: String = trimmed
            .bytes()
            .take(16)
            .map(|b| (b as char).to_ascii_lowercase())
            .collect();

        if lower_prefix.starts_with("asset://") {
            let rel = &trimmed[8..];
            let clean_rel = validate_asset_rel(context, rel)?;
            let base = self.normalized_asset_base.as_deref().ok_or_else(|| {
                SanitizeError::InvalidAssetBase(
                    "asset:// URI used without manifest.asset_base".into(),
                )
            })?;
            let rewritten = format!("{base}{clean_rel}");
            validate_http_or_https(context, &rewritten, self.config.allow_local_dev)?;
            return Ok(Cow::Owned(rewritten));
        }

        if lower_prefix.starts_with("data:") {
            if trimmed.len() > self.config.max_data_uri_bytes {
                return Err(SanitizeError::OversizedDataUri {
                    len: trimmed.len(),
                    max: self.config.max_data_uri_bytes,
                });
            }
            let head_lower: String = trimmed
                .bytes()
                .take(40)
                .map(|b| (b as char).to_ascii_lowercase())
                .collect();
            let allowed_mime = ALLOWED_DATA_MEDIA_PREFIXES.iter().any(|p| {
                head_lower.starts_with(p)
                    && matches!(
                        head_lower.as_bytes().get(p.len()),
                        Some(b';' | b',')
                    )
            });
            if !allowed_mime {
                return Err(SanitizeError::ForbiddenUri {
                    context,
                    reason: "disallowed data: MIME type".into(),
                });
            }
            return Ok(Cow::Borrowed(trimmed));
        }

        if lower_prefix.starts_with("https://") || lower_prefix.starts_with("http://") {
            if trimmed.len() > MAX_SANITIZED_URI_BYTES {
                return Err(SanitizeError::ForbiddenUri {
                    context,
                    reason: "URL exceeds maximum length".into(),
                });
            }
            validate_http_or_https(context, trimmed, self.config.allow_local_dev)?;
            return Ok(Cow::Borrowed(trimmed));
        }

        Err(SanitizeError::ForbiddenUri {
            context,
            reason: format!(
                "disallowed URI scheme or relative path `{}`",
                trimmed.chars().take(24).collect::<String>()
            ),
        })
    }

    /// Sanitizes an `nv.typography.font_family` string: plain family names pass through;
    /// URI-like values or paths are validated through [`Self::sanitize_uri`].
    pub fn sanitize_font_family<'a>(&self, val: &'a str) -> Result<Cow<'a, str>, SanitizeError> {
        if val.is_empty() {
            return Ok(Cow::Borrowed(""));
        }
        if val.bytes().any(|b| b < 0x20 || b == 0x7F) {
            return Err(SanitizeError::ForbiddenUri {
                context: "nv.typography.font_family",
                reason: "font family contains ASCII control characters".into(),
            });
        }
        let looks_like_uri_or_path = val.contains(':')
            || val.contains("..")
            || val.starts_with('/')
            || val.starts_with('\\');
        if !looks_like_uri_or_path {
            return Ok(Cow::Borrowed(val));
        }
        self.sanitize_uri("nv.typography.font_family", val)
    }

    /// Inspects and sanitizes one `NV02` wire frame before it enters `SurfaceRuntime`.
    ///
    /// Returns `Cow::Borrowed(frame)` with zero allocations whenever no URI rewrite is needed.
    pub fn sanitize_frame<'a>(&mut self, frame: &'a [u8]) -> Result<Cow<'a, [u8]>, SanitizeError> {
        if frame.is_empty() {
            return Ok(Cow::Borrowed(frame));
        }
        let (_frame_id, op_count) = WireDecoder::validate_header(frame)?;
        let mut cursor = HEADER_WORDS * 4;
        let mut rewritten: Option<Vec<u8>> = None;

        for _ in 0..op_count {
            let op_start = cursor;
            let head = read_u32(frame, &mut cursor)?;
            let payload_words = read_u32(frame, &mut cursor)? as usize;
            let payload_bytes = payload_words.checked_mul(4).ok_or(WireError::Truncated)?;
            let payload_end = cursor.checked_add(payload_bytes).ok_or(WireError::Truncated)?;
            let body = frame.get(cursor..payload_end).ok_or(WireError::Truncated)?;
            cursor = payload_end;

            let op = Op::try_from_u8(head as u8).ok_or(WireError::UnknownOp(head as u8))?;
            let table_slot = (head >> 8) as u8;
            let inline_count = head >> 16;

            let mut body_pos = 0usize;
            let count = if inline_count != 0xFFFF {
                inline_count
            } else {
                read_u32(body, &mut body_pos)?
            };

            let maybe_new_body = match op {
                Op::DeclareTables => {
                    self.scan_declare_tables(count, body, body_pos)?;
                    None
                }
                Op::DefineResources => self.sanitize_define_resources(count, body, body_pos)?,
                Op::SetStrings if self.wire_tables.get(table_slot as usize) == Some(&TYPOGRAPHY_TABLE_KEY) => {
                    self.sanitize_typography_strings(count, body, body_pos)?
                }
                _ => None,
            };

            if let Some(new_body) = maybe_new_body {
                let out = rewritten.get_or_insert_with(|| {
                    let mut v = Vec::with_capacity(frame.len() + 64);
                    v.extend_from_slice(&frame[..op_start]);
                    v
                });
                let new_words = (new_body.len() / 4) as u32;
                out.extend_from_slice(&head.to_le_bytes());
                out.extend_from_slice(&new_words.to_le_bytes());
                out.extend_from_slice(&new_body);
            } else if let Some(ref mut out) = rewritten {
                out.extend_from_slice(&frame[op_start..payload_end]);
            }
        }

        if cursor != frame.len() {
            return Err(WireError::TrailingBytes.into());
        }

        match rewritten {
            None => Ok(Cow::Borrowed(frame)),
            Some(mut buf) => {
                if !buf.len().is_multiple_of(4) {
                    return Err(WireError::Misaligned.into());
                }
                let total_words = (buf.len() / 4) as u32;
                buf[20..24].copy_from_slice(&total_words.to_le_bytes());
                Ok(Cow::Owned(buf))
            }
        }
    }

    fn scan_declare_tables(
        &mut self,
        count: u32,
        body: &[u8],
        mut pos: usize,
    ) -> Result<(), SanitizeError> {
        for _ in 0..count {
            let key = Key64::from_halves(read_u32(body, &mut pos)?, read_u32(body, &mut pos)?);
            let _schema_lo = read_u32(body, &mut pos)?;
            let _schema_hi = read_u32(body, &mut pos)?;
            let packed = read_u32(body, &mut pos)?;
            let wire_slot = packed as u8;
            let words = (packed >> 24) as usize;
            let _str_words = read_u32(body, &mut pos)?;
            let _res_words = read_u32(body, &mut pos)?;
            let _prio_flags = read_u32(body, &mut pos)?;
            // Skip defaults (`words` u32s) + effects (`pad4(words)` bytes) + name (`u32 + pad4(len)`).
            let defaults_bytes = words.checked_mul(4).ok_or(WireError::Truncated)?;
            skip_bytes(body, &mut pos, defaults_bytes)?;
            skip_padded(body, &mut pos, words)?;
            let name_len = read_u32(body, &mut pos)? as usize;
            skip_padded(body, &mut pos, name_len)?;
            if let Some(slot_ref) = self.wire_tables.get_mut(wire_slot as usize) {
                *slot_ref = key;
            }
        }
        if pos != body.len() {
            return Err(WireError::TrailingBytes.into());
        }
        Ok(())
    }

    fn sanitize_define_resources(
        &self,
        count: u32,
        body: &[u8],
        mut pos: usize,
    ) -> Result<Option<Vec<u8>>, SanitizeError> {
        let mut rewritten: Option<Vec<u8>> = None;

        for _ in 0..count {
            let entry_start = pos;
            let id = read_u32(body, &mut pos)?;
            let kind = Key64::from_halves(read_u32(body, &mut pos)?, read_u32(body, &mut pos)?);
            let flags = read_u32(body, &mut pos)?;
            let child_count = read_u32(body, &mut pos)? as usize;
            let child_bytes = child_count.checked_mul(4).ok_or(WireError::Truncated)?;
            let children_start = pos;
            skip_bytes(body, &mut pos, child_bytes)?;
            let children_slice = &body[children_start..pos];

            let blob_len = read_u32(body, &mut pos)? as usize;
            if !blob_len.is_multiple_of(4) {
                return Err(WireError::Resource { id, kind: kind.0 }.into());
            }
            let blob_start = pos;
            skip_bytes(body, &mut pos, blob_len)?;
            let blob = &body[blob_start..pos];

            let is_uri_resource =
                kind == IMAGE_SRC_KIND || kind == FONT_SRC_KIND || kind == FONT_KIND;
            let maybe_new_blob = if is_uri_resource {
                let ctx = if kind == IMAGE_SRC_KIND {
                    "nv.res.image_src"
                } else {
                    "nv.res.font"
                };
                self.sanitize_uri_resource_blob(kind, ctx, blob)?
            } else {
                None
            };

            if let Some(new_blob) = maybe_new_blob {
                let out = rewritten.get_or_insert_with(|| {
                    let mut v = Vec::with_capacity(body.len() + 64);
                    v.extend_from_slice(&body[..entry_start]);
                    v
                });
                out.extend_from_slice(&id.to_le_bytes());
                out.extend_from_slice(&(kind.0 as u32).to_le_bytes());
                out.extend_from_slice(&((kind.0 >> 32) as u32).to_le_bytes());
                out.extend_from_slice(&flags.to_le_bytes());
                out.extend_from_slice(&(child_count as u32).to_le_bytes());
                out.extend_from_slice(children_slice);
                out.extend_from_slice(&(new_blob.len() as u32).to_le_bytes());
                out.extend_from_slice(&new_blob);
            } else if let Some(ref mut out) = rewritten {
                out.extend_from_slice(&body[entry_start..pos]);
            }
        }

        if pos != body.len() {
            return Err(WireError::TrailingBytes.into());
        }
        Ok(rewritten)
    }

    fn sanitize_uri_resource_blob(
        &self,
        kind: Key64,
        ctx: &'static str,
        blob: &[u8],
    ) -> Result<Option<Vec<u8>>, SanitizeError> {
        if blob.len() < 8 {
            return Err(SanitizeError::MalformedResource {
                kind: kind.0,
                reason: "URI resource blob shorter than 2 words",
            });
        }
        let tag = u32::from_le_bytes([blob[0], blob[1], blob[2], blob[3]]);
        let payload_len = u32::from_le_bytes([blob[4], blob[5], blob[6], blob[7]]) as usize;
        let padded = pad4_checked(payload_len).ok_or(SanitizeError::MalformedResource {
            kind: kind.0,
            reason: "URI resource byte length overflow",
        })?;
        if 8usize.checked_add(padded) != Some(blob.len()) {
            return Err(SanitizeError::MalformedResource {
                kind: kind.0,
                reason: "URI resource length mismatch",
            });
        }
        let payload = &blob[8..8 + payload_len];
        match tag {
            0 => {
                let uri = core::str::from_utf8(payload).map_err(|_| {
                    SanitizeError::MalformedResource {
                        kind: kind.0,
                        reason: "non-UTF-8 URI resource",
                    }
                })?;
                match self.sanitize_uri(ctx, uri)? {
                    Cow::Borrowed(_) => Ok(None),
                    Cow::Owned(new_uri) => Ok(Some(encode_url_resource_blob(&new_uri))),
                }
            }
            1 => {
                if payload_len > self.config.max_inline_image_bytes {
                    return Err(SanitizeError::MalformedResource {
                        kind: kind.0,
                        reason: "inline EncodedBytes exceeds maximum size",
                    });
                }
                Ok(None)
            }
            _ => Err(SanitizeError::MalformedResource {
                kind: kind.0,
                reason: "unknown ImageSrc/font resource tag",
            }),
        }
    }

    fn sanitize_typography_strings(
        &self,
        count: u32,
        body: &[u8],
        mut pos: usize,
    ) -> Result<Option<Vec<u8>>, SanitizeError> {
        let mut rewritten: Option<Vec<u8>> = None;
        for _ in 0..count {
            let entry_start = pos;
            let node = read_u32(body, &mut pos)?;
            let word_len = read_u32(body, &mut pos)?;
            let word = word_len & 0xFF;
            let len = (word_len >> 8) as usize;
            let text_start = pos;
            skip_padded(body, &mut pos, len)?;
            let text = core::str::from_utf8(&body[text_start..text_start + len])
                .map_err(|_| WireError::InvalidUtf8)?;

            match self.sanitize_font_family(text)? {
                Cow::Borrowed(_) => {
                    if let Some(ref mut out) = rewritten {
                        out.extend_from_slice(&body[entry_start..pos]);
                    }
                }
                Cow::Owned(new_str) => {
                    let out = rewritten.get_or_insert_with(|| {
                        let mut v = Vec::with_capacity(body.len() + 64);
                        v.extend_from_slice(&body[..entry_start]);
                        v
                    });
                    let new_len = u32::try_from(new_str.len()).map_err(|_| WireError::Budget)?;
                    let new_word_len = word | (new_len << 8);
                    out.extend_from_slice(&node.to_le_bytes());
                    out.extend_from_slice(&new_word_len.to_le_bytes());
                    out.extend_from_slice(new_str.as_bytes());
                    let pad = pad4(new_str.len()) - new_str.len();
                    out.extend_from_slice(&[0u8; 4][..pad]);
                }
            }
        }
        if pos != body.len() {
            return Err(WireError::TrailingBytes.into());
        }
        Ok(rewritten)
    }
}

fn encode_url_resource_blob(url: &str) -> Vec<u8> {
    let bytes = url.as_bytes();
    let padded = pad4(bytes.len());
    let mut out = Vec::with_capacity(8 + padded);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
    let pad = padded - bytes.len();
    out.extend_from_slice(&[0u8; 4][..pad]);
    out
}

fn normalize_asset_base(raw: &str, allow_local_dev: bool) -> Result<String, SanitizeError> {
    let parsed = parse_url(raw, MAX_SANITIZED_URI_BYTES)
        .map_err(|e| SanitizeError::InvalidAssetBase(e.to_string()))?;
    if !parsed.is_https && (!allow_local_dev || !is_loopback_host(&parsed.host)) {
        return Err(SanitizeError::InvalidAssetBase(
            "asset_base must use https:// (or loopback http:// in local dev mode)".into(),
        ));
    }
    let mut out = parsed.to_url_string();
    if !out.ends_with('/') {
        out.push('/');
    }
    Ok(out)
}

fn validate_http_or_https(
    context: &'static str,
    url: &str,
    allow_local_dev: bool,
) -> Result<(), SanitizeError> {
    let parsed = parse_url(url, MAX_SANITIZED_URI_BYTES).map_err(|e| {
        SanitizeError::ForbiddenUri {
            context,
            reason: e.to_string(),
        }
    })?;
    if !parsed.is_https && (!allow_local_dev || !is_loopback_host(&parsed.host)) {
        return Err(SanitizeError::ForbiddenUri {
            context,
            reason: "plain http:// is forbidden outside local dev loopback".into(),
        });
    }
    Ok(())
}

/// Validates `<rel>` from `asset://<rel>` against raw and percent-encoded path traversal.
pub(crate) fn validate_asset_rel<'a>(
    context: &'static str,
    rel: &'a str,
) -> Result<&'a str, SanitizeError> {
    if rel.is_empty() || rel.starts_with('/') || rel.contains('\\') || rel.contains('?') || rel.contains('#') {
        return Err(SanitizeError::ForbiddenUri {
            context,
            reason: "asset:// path must be a non-empty relative path without query/fragment".into(),
        });
    }
    let decoded = percent_decode_strict(rel).ok_or_else(|| SanitizeError::ForbiddenUri {
        context,
        reason: "malformed percent-encoding in asset:// path".into(),
    })?;
    if decoded.bytes().any(|b| b < 0x20 || b == 0x7F || b == b'\\') {
        return Err(SanitizeError::ForbiddenUri {
            context,
            reason: "forbidden control or backslash byte in asset:// path".into(),
        });
    }
    for seg in decoded.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(SanitizeError::ForbiddenUri {
                context,
                reason: "path traversal or empty segment in asset:// path".into(),
            });
        }
    }
    Ok(rel)
}

fn percent_decode_strict(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_nibble(bytes[i + 1])?;
            let lo = hex_nibble(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[inline]
fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub(crate) fn is_loopback_host(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    h.eq_ignore_ascii_case("localhost") || h == "127.0.0.1" || h == "::1"
}

#[inline]
fn pad4(n: usize) -> usize {
    (n + 3) & !3
}

#[inline]
fn pad4_checked(n: usize) -> Option<usize> {
    n.checked_add(3).map(|v| v & !3)
}

#[inline]
fn read_u32(bytes: &[u8], pos: &mut usize) -> Result<u32, WireError> {
    let end = pos.checked_add(4).ok_or(WireError::Truncated)?;
    let s = bytes.get(*pos..end).ok_or(WireError::Truncated)?;
    *pos = end;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn skip_bytes(bytes: &[u8], pos: &mut usize, len: usize) -> Result<(), WireError> {
    let end = pos.checked_add(len).ok_or(WireError::Truncated)?;
    if end > bytes.len() {
        return Err(WireError::Truncated);
    }
    *pos = end;
    Ok(())
}

#[inline]
fn skip_padded(bytes: &[u8], pos: &mut usize, len: usize) -> Result<(), WireError> {
    let end = pos.checked_add(len).ok_or(WireError::Truncated)?;
    let next = pad4_checked(end).ok_or(WireError::Truncated)?;
    if next > bytes.len() {
        return Err(WireError::Truncated);
    }
    *pos = next;
    Ok(())
}
