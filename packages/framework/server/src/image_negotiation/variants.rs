//! Pre-built `AssetManifest` responsive image variant indexing, width snapping with nearby-width
//! fallback, `Accept` format negotiation (`AVIF > WebP > original`), and immutable + `304 Not Modified`
//! HTTP serving.

use std::collections::BTreeMap;

use bytes::Bytes;
use http::header::{CACHE_CONTROL, ETAG, VARY};
use http::{HeaderMap, HeaderValue, Response, StatusCode};

use crate::manifest::header_if_none_match_matches;

use super::transform::validate_relative_image_path;
use super::{
    NegotiatedImageFormat, build_negotiated_image_response, negotiate_image_accept,
};

/// Maximum JSON manifest size accepted by [`ImageManifestIndex::from_asset_manifest_json`] (`8 MiB`).
pub const MAX_MANIFEST_JSON_BYTES: usize = 8 * 1024 * 1024;

/// Single pre-built hashed responsive image variant from `assets.manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageVariantEntry {
    /// Relative asset path (e.g. `"assets/hero-640w.a1b2c3d4e5f6.avif"`).
    pub path: String,
    /// Strong HTTP `ETag` (e.g. `"a1b2c3d4e5f6"`).
    pub etag: String,
    /// Intrinsic pixel width of this variant.
    pub width: u32,
    /// Intrinsic pixel height of this variant.
    pub height: u32,
    /// Negotiated image format.
    pub format: NegotiatedImageFormat,
}

/// Complete pre-built responsive image set for one logical source path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponsiveImageEntry {
    /// Original source intrinsic pixel width.
    pub intrinsic_width: u32,
    /// Original source intrinsic pixel height.
    pub intrinsic_height: u32,
    /// Pre-built variants for this image.
    pub variants: Vec<ImageVariantEntry>,
}

impl ResponsiveImageEntry {
    /// Returns deduplicated available variant widths sorted ascending.
    #[must_use]
    pub fn available_widths(&self) -> Vec<u32> {
        let mut widths: Vec<u32> = self.variants.iter().map(|v| v.width).filter(|&w| w > 0).collect();
        widths.sort_unstable();
        widths.dedup();
        widths
    }
}

/// Index mapping validated logical source image paths (e.g. `"images/hero.png"`) to pre-built
/// [`ResponsiveImageEntry`] sets.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ImageManifestIndex {
    entries: BTreeMap<String, ResponsiveImageEntry>,
}

fn is_valid_manifest_hash(hash: &str) -> bool {
    !hash.is_empty()
        && hash.len() <= 128
        && hash
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn validate_manifest_rel_path(path: &str) -> Option<String> {
    if path.starts_with('/') {
        return None;
    }
    validate_relative_image_path(path)
}

impl ImageManifestIndex {
    /// Creates an empty responsive image manifest index.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a pre-built [`ResponsiveImageEntry`] under `logical_path`.
    pub fn insert(&mut self, logical_path: impl Into<String>, entry: ResponsiveImageEntry) {
        self.entries.insert(logical_path.into(), entry);
    }

    /// Looks up a logical source image path.
    #[must_use]
    pub fn get(&self, logical_path: &str) -> Option<&ResponsiveImageEntry> {
        self.entries.get(logical_path)
    }

    /// Returns the number of indexed logical images.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no logical images are indexed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Parses the `"images"` section of a `nativeview-web-pack` `assets.manifest.json` document
    /// without external JSON dependencies, enforcing input size limits, strict RFC 8259 string/
    /// surrogate/integer parsing, trailing-garbage rejection, and strict path/hash validation.
    pub fn from_asset_manifest_json(raw: &str) -> Result<Self, &'static str> {
        if raw.len() > MAX_MANIFEST_JSON_BYTES {
            return Err("manifest JSON exceeds maximum size");
        }
        let mut parser = JsonCursor::new(raw);
        let root = parser.parse_value()?;
        parser.skip_ws();
        if parser.pos != parser.bytes.len() {
            return Err("trailing characters after root JSON value");
        }
        let mut index = Self::new();
        let Some(images_obj) = root
            .as_object()
            .and_then(|o| o.get("images"))
            .and_then(JsonVal::as_object)
        else {
            return Ok(index);
        };
        for (logical, entry_val) in images_obj {
            let clean_logical =
                validate_manifest_rel_path(logical).ok_or("invalid logical image path")?;
            let Some(obj) = entry_val.as_object() else {
                return Err("manifest images entry must be an object");
            };
            let intrinsic_width = obj
                .get("intrinsic_width")
                .and_then(JsonVal::as_u32)
                .ok_or("missing or invalid intrinsic_width")?;
            let intrinsic_height = obj
                .get("intrinsic_height")
                .and_then(JsonVal::as_u32)
                .ok_or("missing or invalid intrinsic_height")?;
            let mut variants = Vec::new();
            if let Some(arr) = obj.get("variants").and_then(JsonVal::as_array) {
                for v in arr {
                    let Some(vobj) = v.as_object() else {
                        return Err("variant must be an object");
                    };
                    let raw_path = vobj
                        .get("path")
                        .and_then(JsonVal::as_str)
                        .ok_or("variant missing path")?;
                    let clean_path =
                        validate_manifest_rel_path(raw_path).ok_or("invalid variant path")?;
                    let hash = vobj
                        .get("hash")
                        .and_then(JsonVal::as_str)
                        .ok_or("variant missing hash")?;
                    if !is_valid_manifest_hash(hash) {
                        return Err("invalid variant hash");
                    }
                    let width = vobj
                        .get("width")
                        .and_then(JsonVal::as_u32)
                        .ok_or("variant missing or invalid width")?;
                    let height = vobj
                        .get("height")
                        .and_then(JsonVal::as_u32)
                        .ok_or("variant missing or invalid height")?;
                    let mime = vobj
                        .get("mime")
                        .and_then(JsonVal::as_str)
                        .ok_or("variant missing mime")?;
                    let Some(format) = NegotiatedImageFormat::from_mime(mime) else {
                        continue;
                    };
                    variants.push(ImageVariantEntry {
                        path: clean_path,
                        etag: format!("\"{hash}\""),
                        width,
                        height,
                        format,
                    });
                }
            }
            index.insert(
                clean_logical,
                ResponsiveImageEntry {
                    intrinsic_width,
                    intrinsic_height,
                    variants,
                },
            );
        }
        Ok(index)
    }
}

/// Selects the best pre-built [`ImageVariantEntry`] for `headers`, optional `requested_width`, and
/// optional `allowed_widths` filter:
/// 1. Restricts candidate widths to `allowed_widths` when non-empty (falling back to available
///    widths if none intersect) and `<= intrinsic_width` (never upscaling).
/// 2. Snaps `requested_width` to the smallest candidate width `>= requested_width`, or clamps to
///    the largest available width `<= intrinsic_width`.
/// 3. Negotiates the best format via [`negotiate_image_accept`] (`AVIF > WebP > JPEG > PNG > GIF`),
///    falling back across nearby widths (larger widths ascending first, then smaller widths
///    descending) when the exact snapped width lacks an acceptable format instead of spuriously
///    returning `None` (`406`).
#[must_use]
pub fn select_manifest_variant<'a>(
    entry: &'a ResponsiveImageEntry,
    headers: &HeaderMap,
    requested_width: Option<u32>,
    allowed_widths: Option<&[u32]>,
) -> Option<&'a ImageVariantEntry> {
    let mut candidate_widths: Vec<u32> = entry
        .variants
        .iter()
        .map(|v| v.width)
        .filter(|&w| {
            w > 0
                && (entry.intrinsic_width == 0 || w <= entry.intrinsic_width)
                && allowed_widths.is_none_or(|allow| allow.is_empty() || allow.contains(&w))
        })
        .collect();
    if candidate_widths.is_empty() {
        candidate_widths = entry.available_widths();
    }
    candidate_widths.sort_unstable();
    candidate_widths.dedup();
    if candidate_widths.is_empty() {
        return None;
    }

    let primary_idx = match requested_width {
        Some(req) if req > 0 => candidate_widths
            .iter()
            .position(|&w| w >= req)
            .unwrap_or(candidate_widths.len() - 1),
        _ => candidate_widths.len() - 1,
    };

    // Search order: primary snapped width, then larger widths ascending, then smaller widths descending.
    let mut probe_widths = Vec::with_capacity(candidate_widths.len());
    probe_widths.extend_from_slice(&candidate_widths[primary_idx..]);
    for &w in candidate_widths[..primary_idx].iter().rev() {
        probe_widths.push(w);
    }

    let mut available_formats = Vec::with_capacity(5);
    for chosen_width in probe_widths {
        available_formats.clear();
        for v in &entry.variants {
            if v.width == chosen_width && !available_formats.contains(&v.format) {
                available_formats.push(v.format);
            }
        }
        if let Some(chosen_format) = negotiate_image_accept(headers, &available_formats)
            && let Some(found) = entry
                .variants
                .iter()
                .find(|v| v.width == chosen_width && v.format == chosen_format)
        {
            return Some(found);
        }
    }
    None
}

/// Serves a pre-built manifest responsive image variant:
/// - Negotiates best `Accept` format (`AVIF > WebP > original`) and nearest allowed width.
/// - Returns `406 Not Acceptable` (with `Vary: Accept`) when all variants are rejected (`q=0`).
/// - Returns `304 Not Modified` (with `ETag`, `Vary: Accept`, `Cache-Control: public, max-age=31536000, immutable`)
///   when `If-None-Match` matches — without invoking `load_bytes`.
/// - Otherwise loads bytes via `load_bytes(&variant.path)` and returns `200 OK` with immutable
///   cache headers and `Vary: Accept`.
pub fn serve_manifest_image(
    headers: &HeaderMap,
    entry: &ResponsiveImageEntry,
    requested_width: Option<u32>,
    allowed_widths: Option<&[u32]>,
    load_bytes: impl FnOnce(&str) -> Option<Bytes>,
) -> Response<Bytes> {
    let Some(variant) = select_manifest_variant(entry, headers, requested_width, allowed_widths)
    else {
        let mut resp = Response::new(Bytes::new());
        *resp.status_mut() = StatusCode::NOT_ACCEPTABLE;
        resp.headers_mut()
            .insert(VARY, HeaderValue::from_static("Accept"));
        return resp;
    };

    if header_if_none_match_matches(headers, &variant.etag) {
        let mut resp = Response::new(Bytes::new());
        *resp.status_mut() = StatusCode::NOT_MODIFIED;
        let hdrs = resp.headers_mut();
        hdrs.insert(VARY, HeaderValue::from_static("Accept"));
        hdrs.insert(
            CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
        if let Ok(val) = HeaderValue::from_str(&variant.etag) {
            hdrs.insert(ETAG, val);
        }
        return resp;
    }

    let Some(body) = load_bytes(&variant.path) else {
        let mut resp = Response::new(Bytes::new());
        *resp.status_mut() = StatusCode::NOT_FOUND;
        resp.headers_mut()
            .insert(VARY, HeaderValue::from_static("Accept"));
        return resp;
    };
    build_negotiated_image_response(variant.format, body, Some(&variant.etag), true)
}

// ---------------------------------------------------------------------------
// Minimal hardened zero-dependency RFC 8259 JSON parser for `AssetManifest` `"images"`
// ---------------------------------------------------------------------------

enum JsonVal {
    Null,
    Bool,
    Number(f64),
    Str(String),
    Array(Vec<JsonVal>),
    Object(BTreeMap<String, JsonVal>),
}

impl JsonVal {
    fn as_object(&self) -> Option<&BTreeMap<String, JsonVal>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }
    fn as_array(&self) -> Option<&[JsonVal]> {
        match self {
            Self::Array(v) => Some(v),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }
    fn as_u32(&self) -> Option<u32> {
        match self {
            Self::Number(n)
                if n.is_finite()
                    && *n >= 0.0
                    && *n <= f64::from(u32::MAX)
                    && n.fract() == 0.0 =>
            {
                Some(*n as u32)
            }
            _ => None,
        }
    }
}

struct JsonCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
}

impl<'a> JsonCursor<'a> {
    fn new(s: &'a str) -> Self {
        Self { bytes: s.as_bytes(), pos: 0, depth: 0 }
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\n' | b'\r' | b'\t') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self) -> Result<JsonVal, &'static str> {
        self.skip_ws();
        let &b = self.bytes.get(self.pos).ok_or("unexpected EOF in JSON")?;
        match b {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => self.parse_string().map(JsonVal::Str),
            b't' => self.expect_lit(b"true", JsonVal::Bool),
            b'f' => self.expect_lit(b"false", JsonVal::Bool),
            b'n' => self.expect_lit(b"null", JsonVal::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err("unexpected token in JSON"),
        }
    }

    fn expect_lit(&mut self, lit: &[u8], val: JsonVal) -> Result<JsonVal, &'static str> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(val)
        } else {
            Err("invalid JSON literal")
        }
    }

    fn parse_object(&mut self) -> Result<JsonVal, &'static str> {
        self.depth += 1;
        if self.depth > 32 {
            return Err("JSON nesting too deep");
        }
        self.pos += 1;
        let mut map = BTreeMap::new();
        loop {
            self.skip_ws();
            if self.bytes.get(self.pos) == Some(&b'}') {
                self.pos += 1;
                self.depth -= 1;
                return Ok(JsonVal::Object(map));
            }
            if !map.is_empty() {
                if self.bytes.get(self.pos) != Some(&b',') {
                    return Err("expected ',' in JSON object");
                }
                self.pos += 1;
                self.skip_ws();
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b':') {
                return Err("expected ':' in JSON object");
            }
            self.pos += 1;
            let val = self.parse_value()?;
            map.insert(key, val);
        }
    }

    fn parse_array(&mut self) -> Result<JsonVal, &'static str> {
        self.depth += 1;
        if self.depth > 32 {
            return Err("JSON nesting too deep");
        }
        self.pos += 1;
        let mut arr = Vec::new();
        loop {
            self.skip_ws();
            if self.bytes.get(self.pos) == Some(&b']') {
                self.pos += 1;
                self.depth -= 1;
                return Ok(JsonVal::Array(arr));
            }
            if !arr.is_empty() {
                if self.bytes.get(self.pos) != Some(&b',') {
                    return Err("expected ',' in JSON array");
                }
                self.pos += 1;
            }
            arr.push(self.parse_value()?);
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, &'static str> {
        let hex = self
            .bytes
            .get(self.pos..self.pos + 4)
            .and_then(|s| std::str::from_utf8(s).ok())
            .ok_or("truncated unicode escape")?;
        self.pos += 4;
        u16::from_str_radix(hex, 16).map_err(|_| "bad unicode escape")
    }

    fn parse_string(&mut self) -> Result<String, &'static str> {
        if self.bytes.get(self.pos) != Some(&b'"') {
            return Err("expected JSON string");
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            if b == b'"' {
                return Ok(out);
            }
            if b < 0x20 {
                return Err("unescaped control character in JSON string");
            }
            if b == b'\\' {
                let esc = *self.bytes.get(self.pos).ok_or("truncated escape")?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0C'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                return Err("unpaired UTF-16 high surrogate in JSON string");
                            }
                            self.pos += 2;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("invalid UTF-16 low surrogate in JSON string");
                            }
                            let cp = 0x10000
                                + ((u32::from(code) - 0xD800) << 10)
                                + (u32::from(low) - 0xDC00);
                            let ch = char::from_u32(cp).ok_or("invalid surrogate scalar")?;
                            out.push(ch);
                        } else if (0xDC00..=0xDFFF).contains(&code) {
                            return Err("unpaired UTF-16 low surrogate in JSON string");
                        } else {
                            let ch = char::from_u32(u32::from(code)).ok_or("bad unicode scalar")?;
                            out.push(ch);
                        }
                    }
                    _ => return Err("unknown JSON escape"),
                }
            } else if b < 0x80 {
                out.push(b as char);
            } else {
                let start = self.pos - 1;
                let rest = std::str::from_utf8(&self.bytes[start..]).map_err(|_| "invalid UTF-8")?;
                let ch = rest.chars().next().ok_or("invalid UTF-8")?;
                out.push(ch);
                self.pos = start + ch.len_utf8();
            }
        }
        Err("unterminated JSON string")
    }

    fn parse_number(&mut self) -> Result<JsonVal, &'static str> {
        let start = self.pos;
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| "bad number")?;
        let n = s.parse::<f64>().map_err(|_| "bad number")?;
        Ok(JsonVal::Number(n))
    }
}
