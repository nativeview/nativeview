//! Validate PDF-specific PNG framing before handing the pixels to the shared raster decoder.
use nativeview_codec::raster::{RgbaFrame, decode_png};

use super::image::LIMITS;

/// The generic decoder tolerates unknown critical chunks and misplaced optional chunks.
/// A PDF resource must not silently change its palette or transparency in those cases.
pub(super) fn decode(data: &[u8]) -> Option<(RgbaFrame, bool)> {
    if data.len() > LIMITS.max_source_bytes || !data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return None;
    }
    let depth = *data.get(24)?;
    let color = *data.get(25)?;
    let mut rest = data.get(33..)?;
    let mut palette = 0usize;
    let mut alpha = false;
    let mut pixels = false;
    let mut pixels_done = false;
    let end = loop {
        let (size, tail) = rest.split_first_chunk::<4>()?;
        let (tag, tail) = tail.split_first_chunk::<4>()?;
        let len = u32::from_be_bytes(*size) as usize;
        rest = tail.get(len.checked_add(4)?..)?;
        if pixels && tag != b"IDAT" {
            pixels_done = true;
        }
        match tag {
            b"PLTE" if !pixels && !alpha && palette == 0 && !matches!(color, 0 | 4) => {
                if !len.is_multiple_of(3) || !(3..=768).contains(&len) {
                    return None;
                }
                palette = len / 3;
                if color == 3 && palette > 1usize.checked_shl(u32::from(depth))? {
                    return None;
                }
            }
            b"tRNS" if !pixels && !alpha => {
                alpha = match color {
                    0 => len == 2,
                    2 => len == 6,
                    3 => len > 0 && len <= palette,
                    _ => false,
                };
                if !alpha {
                    return None;
                }
            }
            b"IDAT" if !pixels_done => pixels = true,
            // Whatever follows the end chunk is not part of the image.
            b"IEND" if len == 0 && pixels => break data.len() - rest.len(),
            b"tRNS" => return None,
            _ if tag[0].is_ascii_lowercase() => {}
            _ => return None,
        }
    };
    let frame = decode_png(&data[..end], LIMITS).ok()?;
    Some((frame, matches!(color, 0 | 4)))
}
