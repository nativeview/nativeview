//! Zero-dependency `data:` URI, `file://` URI, multi-format header dimension peek, base64
//! decoder, and streaming-downscale image dispatch built on [`nativeview_resources::AssetSourceChain`]
//! and [`nativeview_resources::DecoderChain`].

use nativeview_codec::ByteReader;
use nativeview_media_fit::ImageFit;
use nativeview_resources::AssetPayload;
use nativeview_abi::strip_prefix_ignore_ascii_case;

use crate::loader::ImagePipeline;
use crate::policy::{compute_decode_bucket, quantize_decode_bucket};
use super::png::peek_png_dimensions;
use super::{
    DecodedImage, ImageDecodeError, MAX_IMAGE_DIMENSION, SYNC_INLINE_DECODE_MAX_BYTES,
};

/// Returns `true` when `src` / `inline_bytes` is a small inline asset (`<= 4 KiB` encoded AND
/// `<= 256 px` natural max edge) eligible for synchronous first-hit decoding without paint-thread
/// file I/O or large decode latency. A tiny compressed payload declaring huge dimensions (e.g. a
/// `< 4 KiB` solid `4000×3000` PNG) is never decoded on the paint thread.
pub(crate) fn is_tiny_inline_source(src: &str, inline_bytes: Option<&[u8]>) -> bool {
    if let Some(bytes) = inline_bytes {
        return is_tiny_encoded(bytes);
    }
    let trimmed = nativeview_resources::trim_uri_ascii(src);
    let Some(rest) = strip_prefix_ignore_ascii_case(trimmed, "data:") else {
        return false;
    };
    // Base64 expands 3 bytes -> 4 chars plus short header (~40 bytes).
    if trimmed.len() > (SYNC_INLINE_DECODE_MAX_BYTES * 4) / 3 + 64 {
        return false;
    }
    // Malformed or raw-RGBA (`<= 4 KiB` memcpy) payloads are cheap to resolve synchronously.
    let Ok((meta, payload)) = parse_data_uri(rest) else {
        return true;
    };
    if meta.mime.eq_ignore_ascii_case("image/rgba") {
        return true;
    }
    decode_base64(payload).map_or(true, |bytes| is_tiny_encoded(&bytes))
}

#[inline]
fn is_tiny_encoded(bytes: &[u8]) -> bool {
    bytes.len() <= SYNC_INLINE_DECODE_MAX_BYTES
        && peek_image_dimensions(bytes)
            .is_none_or(|(w, h)| w.max(h) <= super::SMALL_ICON_NATURAL_THRESHOLD_PX)
}

/// Parsed `data:` URI header (`<mime>[;width=W][;height=H][;base64]`).
pub(crate) struct DataUriMeta<'a> {
    pub(crate) mime: &'a str,
    pub(crate) raw_w: Option<u32>,
    pub(crate) raw_h: Option<u32>,
}

impl DataUriMeta<'_> {
    /// `(width, height)` when both raw-RGBA dimension parameters parsed.
    #[inline]
    pub(crate) fn raw_dims(&self) -> Option<(u32, u32)> {
        self.raw_w.zip(self.raw_h)
    }
}

/// Zero-allocation syntax split of `rest` (the text after `data:`) requiring a comma and `;base64`.
#[inline]
pub(crate) fn parse_base64_data_uri_syntax(rest: &str) -> Option<(DataUriMeta<'_>, &str)> {
    let (header, payload) = rest.split_once(',')?;
    match parse_media_type(header) {
        (meta, true) => Some((meta, payload)),
        (_, false) => None,
    }
}

/// Splits `rest` (the text after `data:`) into its parsed header and base64 payload.
pub(crate) fn parse_data_uri(rest: &str) -> Result<(DataUriMeta<'_>, &str), ImageDecodeError> {
    let (header, payload) = rest.split_once(',').ok_or(ImageDecodeError::InvalidDataUri)?;
    match parse_media_type(header) {
        (meta, true) => Ok((meta, payload)),
        (_, false) => Err(ImageDecodeError::UnsupportedFormat("data URI must be base64-encoded".to_string())),
    }
}

/// The single parser of a `data:` header / payload media type (`<mime>[;width=W][;height=H]
/// [;base64]`): the parsed metadata and whether the `base64` flag is present.
pub(crate) fn parse_media_type(header: &str) -> (DataUriMeta<'_>, bool) {
    let mut parts = header.split(';');
    let mime = parts.next().unwrap_or("").trim();
    let mut is_base64 = false;
    let mut raw_w = None;
    let mut raw_h = None;
    for param in parts {
        let p = param.trim();
        if p.eq_ignore_ascii_case("base64") {
            is_base64 = true;
        } else if let Some((k, v)) = p.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            if key.eq_ignore_ascii_case("width") || key.eq_ignore_ascii_case("w") {
                raw_w = val.parse::<u32>().ok();
            } else if key.eq_ignore_ascii_case("height") || key.eq_ignore_ascii_case("h") {
                raw_h = val.parse::<u32>().ok();
            }
        }
    }
    (DataUriMeta { mime, raw_w, raw_h }, is_base64)
}

/// Sniffs a safe raster MIME type from encoded image header bytes with zero allocations.
///
/// Recognizes PNG, JPEG, WebP, AVIF, GIF, BMP, and ICO. Returns `None` for unrecognized, empty,
/// or non-raster payloads (including SVG/HTML) so callers never mislabel untrusted bytes.
#[must_use]
#[inline]
pub fn sniff_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        return Some("image/png");
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some("image/jpeg");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if is_avif_header(bytes) {
        return Some("image/avif");
    }
    if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 2 && &bytes[..2] == b"BM" {
        return Some("image/bmp");
    }
    if bytes.len() >= 4 && bytes[0] == 0x00 && bytes[1] == 0x00 && bytes[2] == 0x01 && bytes[3] == 0x00 {
        return Some("image/x-icon");
    }
    None
}

#[inline]
fn is_avif_header(bytes: &[u8]) -> bool {
    if bytes.len() < 12 || &bytes[4..8] != b"ftyp" {
        return false;
    }
    let major = &bytes[8..12];
    if major == b"avif" || major == b"avis" {
        return true;
    }
    if major != b"mif1" && major != b"msf1" {
        return false;
    }
    let box_len = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let end = if box_len >= 16 {
        box_len.min(bytes.len()).min(64)
    } else {
        bytes.len().min(64)
    };
    let mut i = 16usize;
    while i + 4 <= end {
        let brand = &bytes[i..i + 4];
        if brand == b"avif" || brand == b"avis" {
            return true;
        }
        i += 4;
    }
    false
}

/// Peeks natural `(width, height)` from PNG (`IHDR`), JPEG (`SOF`), WebP (`VP8`/`VP8L`/`VP8X`),
/// or GIF (`GIF87a`/`GIF89a`) headers in O(header) with zero pixel decoding and zero allocations.
pub fn peek_image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if let Some(dims) = peek_png_dimensions(bytes) {
        return Some(dims);
    }
    if let Some(dims) = peek_gif_dimensions(bytes) {
        return Some(dims);
    }
    if let Some(dims) = peek_webp_dimensions(bytes) {
        return Some(dims);
    }
    peek_jpeg_dimensions(bytes)
}

fn peek_gif_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 10 || (&bytes[..6] != b"GIF87a" && &bytes[..6] != b"GIF89a") {
        return None;
    }
    let mut r = ByteReader::new(&bytes[6..10]);
    let w = u32::from(r.read_u16().ok()?);
    let h = u32::from(r.read_u16().ok()?);
    validate_peek_dims(w, h)
}

fn peek_webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 30 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    match &bytes[12..16] {
        b"VP8X" => {
            let mut r = ByteReader::new(&bytes[24..30]);
            let w = 1 + r.read_u24().ok()?;
            let h = 1 + r.read_u24().ok()?;
            validate_peek_dims(w, h)
        }
        b"VP8L" if bytes.len() >= 25 && bytes[20] == 0x2F => {
            let bits = ByteReader::new(&bytes[21..25]).read_u32().ok()?;
            let w = (bits & 0x3FFF) + 1;
            let h = ((bits >> 14) & 0x3FFF) + 1;
            validate_peek_dims(w, h)
        }
        b"VP8 " if bytes.len() >= 30 && bytes[23] == 0x9D && bytes[24] == 0x01 && bytes[25] == 0x2A => {
            let mut r = ByteReader::new(&bytes[26..30]);
            let w = u32::from(r.read_u16().ok()? & 0x3FFF);
            let h = u32::from(r.read_u16().ok()? & 0x3FFF);
            validate_peek_dims(w, h)
        }
        _ => None,
    }
}

fn peek_jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 3 < bytes.len() {
        while i < bytes.len() && bytes[i] != 0xFF {
            i += 1;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let marker = bytes[i];
        i += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if matches!(marker, 0x01 | 0xD0..=0xD8) {
            continue;
        }
        if i + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > bytes.len() {
            break;
        }
        let is_sof = matches!(
            marker,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
        );
        if is_sof && seg_len >= 7 {
            let h = u32::from(u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]));
            let w = u32::from(u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]));
            return validate_peek_dims(w, h);
        }
        i += seg_len;
    }
    None
}

#[inline]
fn validate_peek_dims(w: u32, h: u32) -> Option<(u32, u32)> {
    if w > 0 && h > 0 && w <= MAX_IMAGE_DIMENSION && h <= MAX_IMAGE_DIMENSION {
        Some((w, h))
    } else {
        None
    }
}

/// Decodes encoded image bytes downscaled to `max_edge` (`None` / `Some(0)` = full natural size)
/// through the process-wide [`crate::image_decoders`] chain.
pub fn decode_encoded_bytes_scaled(bytes: &[u8], max_edge: Option<u32>) -> Result<DecodedImage, ImageDecodeError> {
    ImagePipeline::standalone().decode(bytes, max_edge)
}

/// Decodes a `data:image/...;base64,...`, `data:image/rgba;width=W;height=H;base64,...`,
/// `file://...`, or globally registered asset URI at full natural resolution.
pub fn decode_image_uri(src: &str) -> Result<DecodedImage, ImageDecodeError> {
    decode_image_uri_scaled(src, None)
}

/// Decodes an image URI downscaled directly to `max_edge` (`None` = full-res).
pub fn decode_image_uri_scaled(src: &str, max_edge: Option<u32>) -> Result<DecodedImage, ImageDecodeError> {
    decode_uri_with_fit(ImagePipeline::standalone(), src, 0.0, 0.0, ImageFit::Contain, max_edge).map(|(img, _)| img)
}

/// Loads `src` through `pipeline` and decodes it for `dst_w_px x dst_h_px` under `fit`; returns
/// the image and its effective decode bucket (`0` = natural size).
pub(crate) fn decode_uri_with_fit(
    pipeline: &ImagePipeline,
    src: &str,
    dst_w_px: f32,
    dst_h_px: f32,
    fit: ImageFit,
    explicit_max_edge: Option<u32>,
) -> Result<(DecodedImage, u16), ImageDecodeError> {
    let payload = pipeline.load(src)?;
    if let Some((w, h)) = raw_rgba_dims(&payload)? {
        return Ok((DecodedImage::from_rgba(w, h, payload.bytes.into_vec())?, 0));
    }
    decode_bytes_with_fit(pipeline, &payload.bytes, dst_w_px, dst_h_px, fit, explicit_max_edge)
}

/// Dimensions of a raw RGBA payload (`image/rgba;width=W;height=H` media type), parsed by the
/// same [`parse_media_type`] that validated the `data:` URI. A bare `image/rgba` from any source
/// cannot be decoded (its size is unknown).
fn raw_rgba_dims(payload: &AssetPayload) -> Result<Option<(u32, u32)>, ImageDecodeError> {
    let Some(media_type) = payload.media_type.as_deref() else {
        return Ok(None);
    };
    let (meta, _) = parse_media_type(media_type);
    if !meta.mime.eq_ignore_ascii_case("image/rgba") {
        return Ok(None);
    }
    meta.raw_dims()
        .map(Some)
        .ok_or_else(|| ImageDecodeError::UnsupportedFormat("image/rgba payload without width/height".into()))
}

pub(crate) fn decode_bytes_with_fit(
    pipeline: &ImagePipeline,
    bytes: &[u8],
    dst_w_px: f32,
    dst_h_px: f32,
    fit: ImageFit,
    explicit_max_edge: Option<u32>,
) -> Result<(DecodedImage, u16), ImageDecodeError> {
    let target_bucket = match explicit_max_edge {
        Some(0) => 0,
        Some(max_edge) => quantize_decode_bucket(max_edge),
        None if dst_w_px > 0.0 && dst_h_px > 0.0 => peek_image_dimensions(bytes)
            .map_or(0, |(nat_w, nat_h)| compute_decode_bucket(nat_w, nat_h, dst_w_px, dst_h_px, fit)),
        None => 0,
    };
    let max_edge = (target_bucket > 0).then_some(u32::from(target_bucket));
    let img = pipeline.decode(bytes, max_edge)?;
    let effective_bucket = if img.is_natural_size() { 0 } else { target_bucket };
    Ok((img, effective_bucket))
}

/// Decodes standard or URL-safe base64 ignoring ASCII whitespace.
pub fn decode_base64(input: &str) -> Result<Vec<u8>, ImageDecodeError> {
    use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
    use base64::{alphabet, Engine as _};

    const LENIENT_STANDARD: GeneralPurpose = GeneralPurpose::new(
        &alphabet::STANDARD,
        GeneralPurposeConfig::new()
            .with_decode_padding_mode(DecodePaddingMode::Indifferent)
            .with_decode_allow_trailing_bits(true),
    );

    let mut cleaned = Vec::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        cleaned.push(match b {
            b'-' => b'+',
            b'_' => b'/',
            other => other,
        });
    }
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    LENIENT_STANDARD
        .decode(&cleaned)
        .map_err(|_| ImageDecodeError::InvalidBase64)
}

/// Zero-allocation syntax check verifying that `input` is a non-empty valid standard/URL-safe
/// base64 payload (matching [`decode_base64`] alphabet & padding rules without allocating).
#[must_use]
pub fn is_valid_base64_syntax(input: &str) -> bool {
    let mut data_chars = 0usize;
    let mut pad_chars = 0usize;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            pad_chars += 1;
            if pad_chars > 2 {
                return false;
            }
            continue;
        }
        if pad_chars > 0 {
            return false;
        }
        let ok = b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'-' | b'_');
        if !ok {
            return false;
        }
        data_chars += 1;
    }
    // Need >= 2 base64 digits to decode >= 1 byte, and `data_chars % 4 != 1`.
    if data_chars < 2 || (data_chars % 4) == 1 {
        return false;
    }
    pad_chars == 0 || ((data_chars + pad_chars) % 4) == 0
}
