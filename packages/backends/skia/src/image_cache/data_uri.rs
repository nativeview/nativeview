//! Zero-dependency `data:` URI, `file://` URI, multi-format header dimension peek, base64
//! decoder, and streaming-downscale image dispatch (pure-Rust streaming PNG + optional Skia
//! `Codec` IDCT downscaling for JPEG/WebP/GIF under `--features skia`).

use std::path::PathBuf;

use nve_codec::ByteReader;
use nve_tables::tables::ImageFit;

use super::placement::compute_decode_bucket;
#[cfg(feature = "skia")]
use super::placement::compute_scaled_dimensions;
use super::png::{decode_png_scaled, peek_png_dimensions};
use super::{
    DecodedImage, ImageDecodeError, MAX_IMAGE_DIMENSION, SYNC_INLINE_DECODE_MAX_BYTES,
};

const PNG_SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

/// Returns `true` when `src` / `inline_bytes` is a small inline asset (`<= 4 KiB` encoded AND
/// `<= 256 px` natural max edge) eligible for synchronous first-hit decoding without paint-thread
/// file I/O or large decode latency. A tiny compressed payload declaring huge dimensions (e.g. a
/// `< 4 KiB` solid `4000×3000` PNG) is never decoded on the paint thread.
pub(crate) fn is_tiny_inline_source(src: &str, inline_bytes: Option<&[u8]>) -> bool {
    if let Some(bytes) = inline_bytes {
        return is_tiny_encoded(bytes);
    }
    let trimmed = src.trim();
    let Some(rest) = strip_prefix_ascii_ci(trimmed, "data:") else {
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
struct DataUriMeta<'a> {
    mime: &'a str,
    raw_w: Option<u32>,
    raw_h: Option<u32>,
}

/// Splits `rest` (the text after `data:`) into its parsed header and base64 payload.
fn parse_data_uri(rest: &str) -> Result<(DataUriMeta<'_>, &str), ImageDecodeError> {
    let (meta, payload) = rest.split_once(',').ok_or(ImageDecodeError::InvalidDataUri)?;
    let mut parts = meta.split(';');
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
    if !is_base64 {
        return Err(ImageDecodeError::UnsupportedFormat(
            "data URI must be base64-encoded".to_string(),
        ));
    }
    Ok((DataUriMeta { mime, raw_w, raw_h }, payload))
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
            let w = 1 + (u32::from(bytes[24]) | (u32::from(bytes[25]) << 8) | (u32::from(bytes[26]) << 16));
            let h = 1 + (u32::from(bytes[27]) | (u32::from(bytes[28]) << 8) | (u32::from(bytes[29]) << 16));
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

/// Decodes encoded image bytes downscaled to `max_edge` (`None` / `Some(0)` = full natural size).
///
/// PNG always routes through our zero-copy streaming `png.rs` decoder; under `--features skia`,
/// non-PNG formats (JPEG, WebP, GIF) use `skia_safe::Codec::from_data` with native IDCT
/// `get_scaled_dimensions`.
pub fn decode_encoded_bytes_scaled(
    bytes: &[u8],
    max_edge: Option<u32>,
) -> Result<DecodedImage, ImageDecodeError> {
    if bytes.starts_with(&PNG_SIG) {
        return decode_png_scaled(bytes, max_edge);
    }
    #[cfg(feature = "skia")]
    {
        if let Some(res) = decode_via_skia_codec(bytes, max_edge) {
            return res;
        }
    }
    decode_png_scaled(bytes, max_edge)
}

#[cfg(feature = "skia")]
fn decode_via_skia_codec(
    bytes: &[u8],
    max_edge: Option<u32>,
) -> Option<Result<DecodedImage, ImageDecodeError>> {
    use skia_safe::{codec, AlphaType, Codec, ColorType, Data, ImageInfo};

    let data = Data::new_copy(bytes);
    let mut codec = Codec::from_data(data)?;
    let nat = codec.dimensions();
    if nat.width <= 0 || nat.height <= 0 {
        return Some(Err(ImageDecodeError::DimensionsOutOfBounds {
            width: nat.width.max(0) as u32,
            height: nat.height.max(0) as u32,
        }));
    }
    let nat_w = nat.width as u32;
    let nat_h = nat.height as u32;
    let max_dim = max_edge.unwrap_or(0);
    let (target_w, target_h) = if max_dim > 0 && nat_w.max(nat_h) > max_dim {
        let desired_scale = (max_dim as f32 / nat_w.max(nat_h) as f32).clamp(0.01, 1.0);
        let scaled = codec.get_scaled_dimensions(desired_scale);
        if scaled.width > 0 && scaled.height > 0 {
            (scaled.width as u32, scaled.height as u32)
        } else {
            compute_scaled_dimensions(nat_w, nat_h, max_dim)
        }
    } else {
        (nat_w, nat_h)
    };
    let out_len = match super::checked_rgba_len(target_w, target_h) {
        Ok(len) => len,
        Err(e) => return Some(Err(e)),
    };
    let info = ImageInfo::new(
        (target_w as i32, target_h as i32),
        ColorType::RGBA8888,
        AlphaType::Unpremul,
        None,
    );
    let row_bytes = (target_w as usize) * 4;
    let mut rgba = vec![0u8; out_len];
    match codec.get_pixels_with_options(&info, &mut rgba, row_bytes, None) {
        codec::Result::Success | codec::Result::IncompleteInput => {
            Some(DecodedImage::from_scaled_rgba(target_w, target_h, nat_w, nat_h, rgba))
        }
        other => Some(Err(ImageDecodeError::UnsupportedFormat(format!(
            "skia codec decode failed: {other:?}"
        )))),
    }
}

/// Decodes a `data:image/...;base64,...`, `data:image/rgba;width=W;height=H;base64,...`,
/// or `file://...` image URI at full natural resolution.
pub fn decode_image_uri(src: &str) -> Result<DecodedImage, ImageDecodeError> {
    decode_image_uri_scaled(src, None)
}

/// Decodes a `data:` or `file://` image URI downscaled directly to `max_edge` (`None` = full-res).
pub fn decode_image_uri_scaled(
    src: &str,
    max_edge: Option<u32>,
) -> Result<DecodedImage, ImageDecodeError> {
    decode_image_uri_with_fit(src, 0.0, 0.0, ImageFit::Contain, max_edge).map(|(img, _)| img)
}

/// Decodes `src` (either `data:` or `file://`) computing exact `fit`-adjusted quantized bucket
/// from header dimensions when `dst_w_px > 0 && dst_h_px > 0` and `explicit_max_edge` is `None`.
pub(crate) fn decode_image_uri_with_fit(
    src: &str,
    dst_w_px: f32,
    dst_h_px: f32,
    fit: ImageFit,
    explicit_max_edge: Option<u32>,
) -> Result<(DecodedImage, u16), ImageDecodeError> {
    let trimmed = src.trim();
    if let Some(rest) = strip_prefix_ascii_ci(trimmed, "data:") {
        let (DataUriMeta { mime, raw_w, raw_h }, payload) = parse_data_uri(rest)?;
        let decoded_bytes = decode_base64(payload)?;
        if mime.eq_ignore_ascii_case("image/rgba") {
            let (Some(w), Some(h)) = (raw_w, raw_h) else {
                return Err(ImageDecodeError::InvalidDataUri);
            };
            let img = DecodedImage::from_rgba(w, h, decoded_bytes)?;
            return Ok((img, 0));
        }
        if mime.eq_ignore_ascii_case("image/png")
            || (cfg!(feature = "skia") && strip_prefix_ascii_ci(mime, "image/").is_some())
        {
            return decode_bytes_with_fit(&decoded_bytes, dst_w_px, dst_h_px, fit, explicit_max_edge);
        }
        return Err(ImageDecodeError::UnsupportedFormat(mime.to_string()));
    }

    if let Some(path_part) = strip_prefix_ascii_ci(trimmed, "file://") {
        let path_str = path_part.strip_prefix("localhost").unwrap_or(path_part);
        let decoded_path = percent_decode(path_str);
        let path = PathBuf::from(decoded_path);
        let bytes = std::fs::read(&path)
            .map_err(|e| ImageDecodeError::Io(format!("{}: {e}", path.display())))?;
        return decode_bytes_with_fit(&bytes, dst_w_px, dst_h_px, fit, explicit_max_edge);
    }

    Err(ImageDecodeError::UnsupportedFormat(trimmed.to_string()))
}

pub(crate) fn decode_bytes_with_fit(
    bytes: &[u8],
    dst_w_px: f32,
    dst_h_px: f32,
    fit: ImageFit,
    explicit_max_edge: Option<u32>,
) -> Result<(DecodedImage, u16), ImageDecodeError> {
    let target_bucket = if let Some(max_edge) = explicit_max_edge {
        if max_edge == 0 {
            0
        } else {
            super::placement::quantize_decode_bucket(max_edge)
        }
    } else if dst_w_px > 0.0 && dst_h_px > 0.0 {
        if let Some((nat_w, nat_h)) = peek_image_dimensions(bytes) {
            compute_decode_bucket(nat_w, nat_h, dst_w_px, dst_h_px, fit)
        } else {
            0
        }
    } else {
        0
    };
    let max_edge = (target_bucket > 0).then_some(u32::from(target_bucket));
    let img = decode_encoded_bytes_scaled(bytes, max_edge)?;
    let effective_bucket = if img.is_natural_size() { 0 } else { target_bucket };
    Ok((img, effective_bucket))
}

fn strip_prefix_ascii_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() < prefix.len() {
        return None;
    }
    let head = s.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[inline]
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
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
