//! EXIF orientation (`1..=8`) parser (JPEG `APP1`, WebP `EXIF`, PNG `eXIf`) and exact lossless
//! RGBA8888 pixel orientation transforms.

use crate::cache::{checked_rgba_len, DecodedImage};
use crate::raster::ImageRasterError;

/// Standard EXIF TIFF Orientation tag (`0x0112`) values `1..=8`.
#[repr(u16)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum ExifOrientation {
    /// `1`: Normal (top-left origin, no transform).
    #[default]
    Normal = 1,
    /// `2`: Mirror horizontally (flip left-to-right).
    FlipHorizontal = 2,
    /// `3`: Rotate 180°.
    Rotate180 = 3,
    /// `4`: Mirror vertically (flip top-to-bottom).
    FlipVertical = 4,
    /// `5`: Transpose (mirror horizontally then rotate 270° CW / swap X and Y).
    Transpose = 5,
    /// `6`: Rotate 90° clockwise.
    Rotate90 = 6,
    /// `7`: Transverse (mirror horizontally then rotate 90° CW).
    Transverse = 7,
    /// `8`: Rotate 270° clockwise (90° counter-clockwise).
    Rotate270 = 8,
}

impl ExifOrientation {
    /// Returns `true` when applying this orientation swaps image width and height (`5..=8`).
    #[inline]
    #[must_use]
    pub const fn swaps_axes(self) -> bool {
        matches!(
            self,
            Self::Transpose | Self::Rotate90 | Self::Transverse | Self::Rotate270
        )
    }

    /// Returns the numeric EXIF orientation code (`1..=8`).
    #[inline]
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }
}

/// Extracts [`ExifOrientation`] from encoded JPEG (`APP1` Exif), WebP (`EXIF` RIFF chunk), or
/// PNG (`eXIf` chunk) bytes with zero heap allocations.
#[must_use]
pub fn parse_exif_orientation(bytes: &[u8]) -> Option<ExifOrientation> {
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        return parse_jpeg_exif(bytes);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return parse_webp_exif(bytes);
    }
    if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        return parse_png_exif(bytes);
    }
    None
}

fn parse_jpeg_exif(bytes: &[u8]) -> Option<ExifOrientation> {
    let mut i = 2usize;
    while i + 4 <= bytes.len() {
        // Every JPEG marker starts with `0xFF`; anything else is entropy data or corruption.
        if bytes[i] != 0xFF {
            break;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let marker = bytes[i];
        i += 1;
        // Standalone markers without length: SOI, EOI, TEM, RST0..7.
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if marker == 0x00 || marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        if i + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > bytes.len() {
            break;
        }
        let payload = &bytes[i + 2..i + seg_len];
        if marker == 0xE1
            && payload.starts_with(b"Exif\0\0")
            && let Some(ori) = parse_tiff_orientation(&payload[6..])
        {
            return Some(ori);
        }
        i += seg_len;
    }
    None
}

fn parse_webp_exif(bytes: &[u8]) -> Option<ExifOrientation> {
    let mut i = 12usize;
    while i + 8 <= bytes.len() {
        let fourcc = &bytes[i..i + 4];
        let chunk_len =
            u32::from_le_bytes([bytes[i + 4], bytes[i + 5], bytes[i + 6], bytes[i + 7]]) as usize;
        let payload_start = i + 8;
        let payload_end = payload_start.checked_add(chunk_len)?;
        if payload_end > bytes.len() {
            break;
        }
        if fourcc == b"EXIF" {
            let chunk = &bytes[payload_start..payload_end];
            let tiff = chunk.strip_prefix(b"Exif\0\0").unwrap_or(chunk);
            if let Some(ori) = parse_tiff_orientation(tiff) {
                return Some(ori);
            }
        }
        i = payload_end + (chunk_len & 1);
    }
    None
}

fn parse_png_exif(bytes: &[u8]) -> Option<ExifOrientation> {
    let mut i = 8usize;
    while i + 12 <= bytes.len() {
        let chunk_len =
            u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]) as usize;
        let tag = &bytes[i + 4..i + 8];
        let payload_start = i + 8;
        let payload_end = payload_start.checked_add(chunk_len)?;
        let next = payload_end.checked_add(4)?;
        if next > bytes.len() {
            break;
        }
        if tag == b"eXIf"
            && let Some(ori) = parse_tiff_orientation(&bytes[payload_start..payload_end])
        {
            return Some(ori);
        }
        if tag == b"IEND" {
            break;
        }
        i = next;
    }
    None
}

/// Parses TIFF IFD0 orientation tag `0x0112` from raw TIFF bytes (`II` or `MM` byte order).
pub fn parse_tiff_orientation(tiff: &[u8]) -> Option<ExifOrientation> {
    if tiff.len() < 8 {
        return None;
    }
    let little = match &tiff[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let read_u16 = |off: usize| -> Option<u16> {
        let end = off.checked_add(2)?;
        let b = tiff.get(off..end)?;
        Some(if little {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        })
    };
    let read_u32 = |off: usize| -> Option<u32> {
        let end = off.checked_add(4)?;
        let b = tiff.get(off..end)?;
        Some(if little {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        })
    };
    if read_u16(2)? != 42 {
        return None;
    }
    let ifd0 = usize::try_from(read_u32(4)?).ok()?;
    let count = usize::from(read_u16(ifd0)?);
    let mut entry = ifd0.checked_add(2)?;
    for _ in 0..count.min(256) {
        let end = entry.checked_add(12)?;
        if end > tiff.len() {
            break;
        }
        let tag = read_u16(entry)?;
        let ty = read_u16(entry.checked_add(2)?)?;
        let cnt = read_u32(entry.checked_add(4)?)?;
        if tag == 0x0112 && ty == 3 && cnt == 1 {
            return ExifOrientation::try_from_u16(read_u16(entry.checked_add(8)?)?);
        }
        entry = end;
    }
    None
}

/// Applies `orientation` (`1..=8`) to `img`, returning a newly oriented straight-alpha RGBA8888
/// [`DecodedImage`].
pub fn apply_exif_orientation(
    img: &DecodedImage,
    orientation: ExifOrientation,
) -> Result<DecodedImage, ImageRasterError> {
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return Err(ImageRasterError::EmptyImage);
    }
    if orientation == ExifOrientation::Normal {
        return Ok(img.clone());
    }
    let (dst_w, dst_h) = if orientation.swaps_axes() { (h, w) } else { (w, h) };
    let out_len = checked_rgba_len(dst_w, dst_h).map_err(ImageRasterError::Decode)?;
    let mut out = vec![0u8; out_len];
    let src = img.rgba();
    let wu = w as usize;
    let hu = h as usize;
    let dwu = dst_w as usize;

    for sy in 0..hu {
        for sx in 0..wu {
            let (dx, dy) = match orientation {
                ExifOrientation::Normal => (sx, sy),
                ExifOrientation::FlipHorizontal => (wu - 1 - sx, sy),
                ExifOrientation::Rotate180 => (wu - 1 - sx, hu - 1 - sy),
                ExifOrientation::FlipVertical => (sx, hu - 1 - sy),
                ExifOrientation::Transpose => (sy, sx),
                ExifOrientation::Rotate90 => (hu - 1 - sy, sx),
                ExifOrientation::Transverse => (hu - 1 - sy, wu - 1 - sx),
                ExifOrientation::Rotate270 => (sy, wu - 1 - sx),
            };
            let s_off = (sy * wu + sx) * 4;
            let d_off = (dy * dwu + dx) * 4;
            out[d_off..d_off + 4].copy_from_slice(&src[s_off..s_off + 4]);
        }
    }

    DecodedImage::from_rgba(dst_w, dst_h, out).map_err(ImageRasterError::Decode)
}
